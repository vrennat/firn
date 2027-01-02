//! Open a fresh HTTP/2 connection with server authentication and no client certificate.
use std::{sync::Arc, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::{TcpStream, lookup_host},
    time::timeout,
};
use tokio_rustls::{
    TlsConnector,
    rustls::{ClientConfig, RootCertStore, crypto::aws_lc_rs, pki_types::ServerName},
};

pub(crate) async fn connect(
    host: &'static str,
) -> Option<impl AsyncRead + AsyncWrite + Unpin + Send + 'static> {
    let addresses = lookup_host((host, 443)).await.ok()?;
    let mut tcp = None;
    for address in addresses {
        if let Ok(Ok(stream)) =
            timeout(Duration::from_millis(1200), TcpStream::connect(address)).await
        {
            tcp = Some(stream);
            break;
        }
    }
    let tcp = tcp?;
    let roots = RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let mut config = ClientConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()
        .ok()?
        .with_root_certificates(roots)
        .with_no_client_auth();
    config.alpn_protocols = vec![b"h2".to_vec()];
    let name = ServerName::try_from(host).ok()?;
    let tls = TlsConnector::from(Arc::new(config))
        .connect(name, tcp)
        .await
        .ok()?;
    (tls.get_ref().1.alpn_protocol() == Some(b"h2".as_slice())).then_some(tls)
}
