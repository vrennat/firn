use super::*;

// Over a pair of memory buffers, never DNS.
#[test]
fn only_an_answer_with_the_same_receipt_counts_as_stored() {
    let receipt = "0123456789abcdef0123456789abcdef";
    let other = "f".repeat(32);
    let metrics = "0 fault 1 2\n".repeat(5000);
    let body = packet::pack("fab12345", receipt, &metrics, None).unwrap();
    let runtime = Builder::new_current_thread().enable_all().build().unwrap();
    runtime.block_on(async {
        for (status, named, expected) in [
            (204, Some(receipt), Reply::Stored),
            (204, Some(other.as_str()), Reply::Later),
            (204, None, Reply::Later),
            (200, Some(receipt), Reply::Later),
            (302, Some(receipt), Reply::Later),
            (400, None, Reply::Refused),
            (403, Some(receipt), Reply::Refused),
            (409, None, Reply::Refused),
            (429, None, Reply::Later),
            (503, None, Reply::Later),
        ] {
            let (client, server) = tokio::io::duplex(4096);
            let named = named.map(str::to_owned);
            let sent = body.clone();
            let driver = tokio::spawn(async move {
                let mut server = h2::server::handshake(server).await.unwrap();
                let (post, mut reply) = server.accept().await.unwrap().unwrap();
                assert_eq!(post.method(), http::Method::POST);
                assert_eq!(
                    post.uri().to_string(),
                    "https://reports.example.test/v1/reports"
                );
                // Nothing beyond what the receiver asks for.
                let mut names: Vec<_> = post.headers().keys().map(|k| k.as_str()).collect();
                names.sort_unstable();
                assert_eq!(names, ["content-length", "content-type"]);
                let mut stream = post.into_body();
                let read = tokio::spawn(async move {
                    let mut got = Vec::new();
                    while let Some(Ok(chunk)) = stream.data().await {
                        got.extend_from_slice(&chunk);
                        let _ = stream.flow_control().release_capacity(chunk.len());
                    }
                    assert_eq!(got, sent);
                    let mut response = http::Response::builder().status(status);
                    if let Some(named) = named {
                        response = response.header("Firn-Receipt", named);
                    }
                    let _ = reply.send_response(response.body(()).unwrap(), true);
                });
                let _ = server.accept().await;
                read.await.unwrap();
            });
            let send = deliver(client, "reports.example.test", body.clone());
            let reply = timeout(Duration::from_secs(5), send).await.unwrap();
            assert_eq!(reply, Some(expected), "{status}");
            driver.await.unwrap();
        }
    });
}

#[test]
fn each_report_gets_a_receipt_of_its_own() {
    let [a, b] = [random().unwrap(), random().unwrap()];
    assert_ne!(a, b);
    let body = packet::pack("fab12345", &a, "", None).unwrap();
    assert_eq!(packet::receipt(&body), Some(a.as_str()));
}

#[test]
fn a_build_without_an_address_cannot_send() {
    assert_eq!(HOST, None);
}
