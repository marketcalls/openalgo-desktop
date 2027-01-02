use super::*;

/// Whatever its surroundings say, it speaks to this computer alone.
#[test]
fn it_talks_to_this_computer_alone_and_only_with_a_key() {
    let host = |address: &str, key: &str| Host::new(address, Secret::new(key)).is_some();
    assert!(host("http://127.0.0.1:4100/mcp", "k"));
    for elsewhere in [
        "",
        "127.0.0.1:4100",
        "http://127.0.0.1/mcp",
        "https://127.0.0.1:4100/mcp",
        "http://localhost:4100/mcp",
        "http://192.0.2.7:4100/mcp",
        "http://127.0.0.1.example.com:4100/mcp",
        "http://127.0.0.1:4100@example.com/mcp",
    ] {
        assert!(!host(elsewhere, "k"), "{elsewhere}");
    }
    assert!(!host("http://127.0.0.1:4100/mcp", ""));
}

/// An app that closes the connection in the middle of a call may have done
/// what it was asked, and one that is not there has not.
#[tokio::test]
async fn a_lost_answer_is_not_a_call_that_did_not_run() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}/mcp", listener.local_addr().unwrap());
    let host = Host::new(&address, Secret::new("k")).unwrap();
    let app = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut head = [0; 512];
        let read = tokio::io::AsyncReadExt::read(&mut stream, &mut head).await;
        assert!(read.unwrap() > 0);
    });
    assert_eq!(host.ask(b"{}".to_vec()).await, Err(Lost::Answer));
    app.await.unwrap();
    assert_eq!(host.ask(b"{}".to_vec()).await, Err(Lost::Refused));
}
