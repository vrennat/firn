//! A fresh authenticated connection per recording. No redirects, cookies,
//! request payload or caller-provided URL. Runs on the music worker only.
use super::{Cancel, Recording};
use bytes::Bytes;
use http::{Request, Response, StatusCode, Version, header};
use std::{sync::Arc, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::{TcpStream, lookup_host},
    runtime::Builder,
    time::timeout,
};
use tokio_rustls::{
    TlsConnector,
    rustls::{ClientConfig, RootCertStore, crypto::aws_lc_rs, pki_types::ServerName},
};

const HOST: &str = "firn-music.vrennat.com";
const OPEN: Duration = Duration::from_secs(8);
const IDLE: Duration = Duration::from_secs(6);
const TOTAL: Duration = Duration::from_secs(45);

pub(super) fn download(entry: &Recording, cancel: &Cancel) -> Option<Vec<u8>> {
    let runtime = Builder::new_current_thread().enable_all().build().ok()?;
    let result = runtime.block_on(async {
        let get = async {
            let opening = async {
                let tls = connect().await?;
                cancel.check().ok()?;
                request(tls, entry).await
            };
            let body = timeout(OPEN, opening).await.ok()??;
            receive(body, entry, cancel).await
        };
        timeout(TOTAL, get).await.ok()?
    });
    // The system resolver may still be in a blocking lookup after timeout.
    runtime.shutdown_background();
    result
}

async fn connect() -> Option<impl AsyncRead + AsyncWrite + Unpin + Send + 'static> {
    let addresses = lookup_host((HOST, 443)).await.ok()?;
    let mut tcp = None;
    for address in addresses {
        if let Ok(Ok(stream)) =
            timeout(Duration::from_millis(1200), TcpStream::connect(address)).await
        {
            tcp = Some(stream);
            break;
        }
    }
    let roots = RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let mut config = ClientConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()
        .ok()?
        .with_root_certificates(roots)
        .with_no_client_auth();
    config.alpn_protocols = vec![b"h2".to_vec()];
    let name = ServerName::try_from(HOST).ok()?;
    let tls = TlsConnector::from(Arc::new(config))
        .connect(name, tcp?)
        .await
        .ok()?;
    (tls.get_ref().1.alpn_protocol() == Some(b"h2".as_slice())).then_some(tls)
}

async fn request(
    tls: impl AsyncRead + AsyncWrite + Unpin + Send + 'static,
    entry: &Recording,
) -> Option<h2::RecvStream> {
    let (client, connection) = h2::client::Builder::new()
        .enable_push(false)
        .max_header_list_size(16 * 1024)
        .initial_window_size(512 * 1024)
        .initial_connection_window_size(512 * 1024)
        .handshake::<_, Bytes>(tls)
        .await
        .ok()?;
    tokio::spawn(connection);
    let mut client = client.ready().await.ok()?;
    let get = Request::get(format!("https://{HOST}/tracks/{:02}.mp3", entry.number))
        .version(Version::HTTP_2)
        .header(header::ACCEPT, "audio/mpeg")
        .header(header::ACCEPT_ENCODING, "identity")
        .body(())
        .ok()?;
    let (response, _) = client.send_request(get, true).ok()?;
    let response = response.await.ok()?;
    accepted(&response, entry).then(|| response.into_body())
}

fn accepted<T>(response: &Response<T>, entry: &Recording) -> bool {
    let headers = response.headers();
    response.status() == StatusCode::OK
        && headers
            .get(header::CONTENT_TYPE)
            .is_some_and(|v| v == "audio/mpeg")
        && !headers.contains_key(header::CONTENT_ENCODING)
        && !headers.contains_key(header::CONTENT_RANGE)
        && headers
            .get(header::CONTENT_LENGTH)
            .is_none_or(|v| v == &entry.size.to_string())
}

async fn receive(mut body: h2::RecvStream, entry: &Recording, cancel: &Cancel) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(entry.size).ok()?;
    while let Some(chunk) = timeout(IDLE, body.data()).await.ok()? {
        let chunk = chunk.ok()?;
        if cancel.stopped() || chunk.len() > entry.size - bytes.len() {
            return None;
        }
        bytes.extend_from_slice(&chunk);
        body.flow_control().release_capacity(chunk.len()).ok()?;
    }
    (bytes.len() == entry.size).then_some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_full_identity_mpeg_responses_are_accepted() {
        let entry = &super::super::TRACKS[0];
        let response = || Response::builder().header(header::CONTENT_TYPE, "audio/mpeg");
        let ok = |builder: http::response::Builder| accepted(&builder.body(()).unwrap(), entry);
        assert!(ok(response().header(header::CONTENT_LENGTH, entry.size)));
        assert!(!ok(response().status(StatusCode::FOUND)));
        assert!(!ok(response().status(StatusCode::PARTIAL_CONTENT)));
        assert!(!ok(response().header(header::CONTENT_RANGE, "bytes 0-4/10")));
        assert!(!ok(
            response().header(header::CONTENT_LENGTH, entry.size + 1)
        ));
        assert!(!ok(response().header(header::CONTENT_ENCODING, "gzip")));
        assert!(!ok(
            Response::builder().header(header::CONTENT_TYPE, "text/html")
        ));
    }

    // Exercise HTTP/2 and body bounds on a pair of memory buffers, never DNS.
    #[test]
    fn get_has_no_payload_and_rejects_short_and_oversized_streams() {
        let runtime = Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async {
            let entry = Recording {
                size: 4,
                ..super::super::TRACKS[1]
            };
            for len in [4, 3, 5] {
                let (client, server) = tokio::io::duplex(4096);
                let driver = tokio::spawn(async move {
                    let mut server = h2::server::handshake(server).await.unwrap();
                    let (get, mut sender) = server.accept().await.unwrap().unwrap();
                    assert_eq!(get.method(), http::Method::GET);
                    assert_eq!(
                        get.uri().to_string(),
                        format!("https://{HOST}/tracks/02.mp3")
                    );
                    assert_eq!(get.headers()[header::ACCEPT_ENCODING], "identity");
                    assert!(get.into_body().is_end_stream());
                    let response = Response::builder()
                        .header(header::CONTENT_TYPE, "audio/mpeg")
                        .body(())
                        .unwrap();
                    let mut out = sender.send_response(response, false).unwrap();
                    out.send_data(Bytes::from(vec![1; len]), true).unwrap();
                    let _ = server.accept().await;
                });
                let transfer = async {
                    let stream = request(client, &entry).await.unwrap();
                    receive(stream, &entry, &Cancel::default()).await
                };
                let result = timeout(Duration::from_secs(2), transfer).await.unwrap();
                assert_eq!(result, (len == 4).then(|| vec![1; 4]));
                driver.abort();
                if let Err(error) = driver.await {
                    assert!(error.is_cancelled());
                }
            }
        });
    }
}
