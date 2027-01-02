//! One fixed, anonymous GET. Only tests substitute a local stream for TLS.
use super::Release;
use bytes::Bytes;
use http::{Request, StatusCode, Version, header};
use std::{future::poll_fn, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    runtime::Builder,
    sync::oneshot,
    time::timeout,
};

const HOST: &str = "firn.vrennat.com";
const LIMIT: usize = 128;

pub(super) fn check(mut reply: oneshot::Sender<Release>) {
    let Ok(runtime) = Builder::new_current_thread().enable_all().build() else {
        return;
    };
    let result = runtime.block_on(async {
        let get = async {
            let tls = crate::net::https::connect(HOST).await?;
            request(tls).await
        };
        bounded(&mut reply, Duration::from_secs(5), get).await
    });
    // A blocking system resolver can outlive the deadline.
    runtime.shutdown_background();
    if let Some(release) = result {
        let _ = reply.send(release);
    }
}

async fn bounded(
    reply: &mut oneshot::Sender<Release>,
    deadline: Duration,
    get: impl Future<Output = Option<Release>>,
) -> Option<Release> {
    let mut get = std::pin::pin!(get);
    let until_cancelled = poll_fn(|cx| {
        if reply.poll_closed(cx).is_ready() {
            std::task::Poll::Ready(None)
        } else {
            get.as_mut().poll(cx)
        }
    });
    timeout(deadline, until_cancelled).await.ok()?
}

async fn request(io: impl AsyncRead + AsyncWrite + Unpin + Send + 'static) -> Option<Release> {
    let (client, connection) = h2::client::Builder::new()
        .enable_push(false)
        .max_header_list_size(4096)
        .initial_window_size(LIMIT as u32 + 1)
        .handshake::<_, Bytes>(io)
        .await
        .ok()?;
    tokio::spawn(connection);
    let mut client = client.ready().await.ok()?;
    let get = Request::get(format!("https://{HOST}/updates/v1.txt"))
        .version(Version::HTTP_2)
        .header(header::ACCEPT, "text/plain")
        .header(header::ACCEPT_ENCODING, "identity")
        .body(())
        .ok()?;
    let (response, _) = client.send_request(get, true).ok()?;
    let response = response.await.ok()?;
    let (parts, mut body) = response.into_parts();
    let headers = parts.headers;
    let mime = headers.get(header::CONTENT_TYPE)?.as_bytes();
    if parts.status != StatusCode::OK
        || headers.get_all(header::CONTENT_TYPE).iter().count() != 1
        || !(mime.eq_ignore_ascii_case(b"text/plain")
            || mime.eq_ignore_ascii_case(b"text/plain; charset=utf-8"))
        || headers.contains_key(header::CONTENT_ENCODING)
        || headers.contains_key(header::CONTENT_RANGE)
        || headers.get_all(header::CONTENT_LENGTH).iter().count() > 1
    {
        return None;
    }
    let length = headers.get(header::CONTENT_LENGTH);
    if let Some(n) = length
        && n.to_str().ok()?.parse::<usize>().ok()? > LIMIT
    {
        return None;
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = body.data().await {
        let chunk = chunk.ok()?;
        // Empty DATA frames consume no flow-control credit.
        if (chunk.is_empty() && !body.is_end_stream()) || chunk.len() > LIMIT - bytes.len() {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    if body.trailers().await.ok()?.is_some()
        || length.is_some_and(|n| n != &bytes.len().to_string())
    {
        return None;
    }
    Release::parse(&bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use http::Response;
    use tokio::net::{TcpListener, TcpStream};

    // Bind only an ephemeral loopback port. The production URI still travels
    // in the HTTP/2 pseudo-headers, so a test can inspect the entire request.
    async fn exchange(response: Response<()>, data: Vec<u8>) -> Option<Release> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap())
            .await
            .unwrap();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut server = h2::server::handshake(stream).await.unwrap();
            let (get, mut sender) = server.accept().await.unwrap().unwrap();
            assert_eq!(get.method(), http::Method::GET);
            assert_eq!(get.uri(), "https://firn.vrennat.com/updates/v1.txt");
            assert_eq!(get.headers().len(), 2);
            assert_eq!(get.headers()[header::ACCEPT], "text/plain");
            assert_eq!(get.headers()[header::ACCEPT_ENCODING], "identity");
            assert!(get.body().is_end_stream());
            let mut out = sender.send_response(response, false).unwrap();
            let mid = data.len() / 2;
            out.send_data(Bytes::copy_from_slice(&data[..mid]), false)
                .unwrap();
            out.send_data(Bytes::copy_from_slice(&data[mid..]), true)
                .unwrap();
            let _ = server.accept().await;
        });
        let result = timeout(Duration::from_secs(2), request(client))
            .await
            .unwrap();
        server.abort();
        if let Err(e) = server.await {
            assert!(e.is_cancelled());
        }
        result
    }

    #[test]
    fn loopback_accepts_only_a_complete_small_plain_reply() {
        Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let data = b"12.3.4\nNew snow.\n";
                let plain = || Response::builder().header(header::CONTENT_TYPE, "text/plain");
                for response in [
                    plain(),
                    plain().header(header::CONTENT_LENGTH, data.len()),
                    Response::builder().header(header::CONTENT_TYPE, "text/plain; charset=UTF-8"),
                ] {
                    let result = exchange(response.body(()).unwrap(), data.to_vec()).await;
                    assert_eq!(result.unwrap().news, "New snow.");
                }
                for response in [
                    plain()
                        .status(302)
                        .header(header::LOCATION, "https://example.invalid"),
                    plain().status(206),
                    plain().header(header::CONTENT_ENCODING, "gzip"),
                    plain().header(header::CONTENT_RANGE, "bytes 0-16/20"),
                    plain().header(header::CONTENT_LENGTH, LIMIT + 1),
                    plain().header(header::CONTENT_LENGTH, data.len() + 1),
                    plain().header(header::CONTENT_TYPE, "text/html"),
                    Response::builder().header(header::CONTENT_TYPE, "text/html"),
                    Response::builder(),
                ] {
                    assert_eq!(
                        exchange(response.body(()).unwrap(), data.to_vec()).await,
                        None
                    );
                }
                for bad in [
                    vec![b'A'; LIMIT + 1],
                    vec![0xff],
                    b"12.3.4\nNo final LF".to_vec(),
                ] {
                    assert_eq!(exchange(plain().body(()).unwrap(), bad).await, None);
                }
            });
    }

    #[test]
    fn deadline_includes_connect_and_cancellation_stops_pending_work() {
        Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let (mut tx, rx) = oneshot::channel();
                let stalled = std::future::pending();
                assert_eq!(
                    bounded(&mut tx, Duration::from_millis(10), stalled).await,
                    None
                );
                drop(rx);
                let cancelled = async { panic!("opening a cancelled connection") };
                assert_eq!(
                    bounded(&mut tx, Duration::from_secs(5), cancelled).await,
                    None
                );
            });
    }
}
