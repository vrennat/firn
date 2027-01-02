//! Puts one report to the receiver over a fresh connection. No cookies, no
//! redirects, and nothing about the player or the computer in the headers.
use super::packet;
use bytes::Bytes;
use http::{Request, StatusCode, Version, header};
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

/// Only a build made with an address can send. Others keep every report.
pub(super) const HOST: Option<&str> = option_env!("FIRN_REPORTS_HOST");
const TOTAL: Duration = Duration::from_secs(45);
/// A slow line gets more time for a larger report, at this many bytes a second.
const SLOW: usize = 50_000;
const DIAL: Duration = Duration::from_millis(1200);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Reply {
    /// Stored. The receiver named the receipt of this report.
    Stored,
    /// Never going to be taken as it is.
    Refused,
    /// Worth another try later.
    Later,
}

/// Thirty-two random hex digits. They name one report and no player.
pub(super) fn random() -> Option<String> {
    let mut bytes = [0; 16];
    aws_lc_rs::default_provider()
        .secure_random
        .fill(&mut bytes)
        .ok()?;
    Some(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// Waits for the answer, and hangs up as soon as `stop` says so.
pub(super) fn post(host: &str, body: Vec<u8>, stop: &dyn Fn() -> bool) -> Reply {
    let Ok(runtime) = Builder::new_current_thread().enable_all().build() else {
        return Reply::Later;
    };
    let total = TOTAL + Duration::from_secs((body.len() / SLOW) as u64);
    let reply = runtime.block_on(async {
        let send = async { deliver(connect(host).await?, host, body).await };
        let mut send = std::pin::pin!(timeout(total, send));
        while !stop() {
            if let Ok(reply) = timeout(Duration::from_millis(50), send.as_mut()).await {
                return reply.ok().flatten();
            }
        }
        None
    });
    // The system resolver may still be in a blocking lookup after timeout.
    runtime.shutdown_background();
    reply.unwrap_or(Reply::Later)
}

async fn connect(host: &str) -> Option<impl AsyncRead + AsyncWrite + Unpin + Send + 'static> {
    let mut tcp = None;
    for address in lookup_host((host, 443)).await.ok()? {
        if let Ok(Ok(stream)) = timeout(DIAL, TcpStream::connect(address)).await {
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
    let name = ServerName::try_from(host.to_owned()).ok()?;
    let tls = TlsConnector::from(Arc::new(config))
        .connect(name, tcp?)
        .await
        .ok()?;
    (tls.get_ref().1.alpn_protocol() == Some(b"h2".as_slice())).then_some(tls)
}

async fn deliver(
    io: impl AsyncRead + AsyncWrite + Unpin + Send + 'static,
    host: &str,
    body: Vec<u8>,
) -> Option<Reply> {
    let Some(receipt) = packet::receipt(&body).map(str::to_owned) else {
        return Some(Reply::Refused);
    };
    let (client, connection) = h2::client::Builder::new()
        .enable_push(false)
        .max_header_list_size(16 * 1024)
        .handshake::<_, Bytes>(io)
        .await
        .ok()?;
    let driver = tokio::spawn(connection);
    let mut client = client.ready().await.ok()?;
    let post = Request::post(format!("https://{host}/v1/reports"))
        .version(Version::HTTP_2)
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .header(header::CONTENT_LENGTH, body.len())
        .body(())
        .ok()?;
    let (response, mut stream) = client.send_request(post, false).ok()?;
    // h2 keeps what the other side has no room for yet. A refusal can come
    // before all of it is sent.
    stream.send_data(Bytes::from(body), true).ok()?;
    let response = response.await.ok()?;
    let named = response
        .headers()
        .get("firn-receipt")
        .is_some_and(|v| v.as_bytes() == receipt.as_bytes());
    driver.abort();
    Some(match response.status() {
        StatusCode::NO_CONTENT if named => Reply::Stored,
        StatusCode::TOO_MANY_REQUESTS | StatusCode::REQUEST_TIMEOUT => Reply::Later,
        status if status.is_client_error() => Reply::Refused,
        _ => Reply::Later,
    })
}

/// Sends to a receiver on this computer, without encryption.
#[cfg(test)]
pub(super) fn post_here(port: u16, body: Vec<u8>) -> Reply {
    let runtime = Builder::new_current_thread().enable_all().build().unwrap();
    let send = async {
        let here = TcpStream::connect(("127.0.0.1", port)).await.ok()?;
        deliver(here, "localhost", body).await
    };
    let reply = runtime.block_on(async { timeout(Duration::from_secs(10), send).await });
    reply.ok().flatten().unwrap_or(Reply::Later)
}

#[cfg(test)]
#[path = "send_tests.rs"]
mod tests;
