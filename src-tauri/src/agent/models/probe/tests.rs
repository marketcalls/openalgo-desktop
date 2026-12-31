//! The key a test was sent with, in the words of the provider that refused it.

use super::*;
use crate::agent::models::service;
use crate::security::Unlocked;
use crate::services::tunnel::fake::capture_logs;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// Whether a request is here whole: its head, and as much body as it names.
fn arrived(request: &[u8]) -> bool {
    let text = String::from_utf8_lossy(request);
    let Some((head, body)) = text.split_once("\r\n\r\n") else {
        return false;
    };
    let length = head
        .lines()
        .filter_map(|l| l.split_once(':'))
        .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, n)| n.trim().parse::<usize>().ok())
        .unwrap_or(0);
    body.len() >= length
}

/// Test a model whose server quotes the key it was sent in its refusal,
/// after `meanwhile` has run with the request in flight. The answer's text,
/// the stored message and the log.
async fn refused_quoting(key: &str, meanwhile: Value) -> (String, String, String) {
    let t = crate::state::testing::build(crate::brokers::BrokerRegistry::new(), chrono::Utc::now());
    t.ctx.security.install(&Unlocked::random().unwrap());
    let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}/v1", server.local_addr().unwrap());
    let made = service::create(
        &t.ctx,
        json!({"provider_kind": "openai_compatible", "model_name": "qwen", "base_url": address,
               "api_key": key, "api_key_scope": "model"})
        .as_object()
        .unwrap(),
    )
    .unwrap();
    let id = made["data"]["id"].as_i64().unwrap();
    let log = capture_logs();
    let serve = async {
        let (mut socket, _) = server.accept().await.unwrap();
        let mut request = Vec::new();
        let mut part = [0u8; 4096];
        while !arrived(&request) {
            let n = socket.read(&mut part).await.unwrap();
            assert!(n > 0, "the request ended early");
            request.extend_from_slice(&part[..n]);
        }
        assert!(
            String::from_utf8_lossy(&request).contains(key),
            "the request carried the key"
        );
        if let Some(edit) = meanwhile.as_object() {
            service::update(&t.ctx, id, edit).unwrap();
        }
        let body = json!({"error": {"message": format!("No account for {key} here")}}).to_string();
        let answer = format!(
            "HTTP/1.1 401 Unauthorized\r\ncontent-type: application/json\r\n\
             content-length: {}\r\nconnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        socket.write_all(answer.as_bytes()).await.unwrap();
        socket.shutdown().await.unwrap();
    };
    let (answer, ()) = tokio::join!(test(&t.ctx, id), serve);
    let answer = answer.unwrap();
    assert_eq!(answer["ok"], json!(false));
    let stored = {
        let conn = t.ctx.sqlite.conn().unwrap();
        let row = store::get(&conn, id).unwrap().unwrap();
        row.last_test_error.unwrap()
    };
    (answer.to_string(), stored, log.text())
}

fn nowhere(key: &str, seen: &(String, String, String)) {
    for (place, text) in [
        ("answer", &seen.0),
        ("stored message", &seen.1),
        ("log", &seen.2),
    ] {
        assert!(!text.contains(key), "the key is in the {place}: {text}");
    }
}

/// No pattern knows this key, so only the key itself can be looked for.
#[tokio::test]
async fn the_key_a_test_was_sent_with_is_hidden_after_the_model_moved() {
    let key = "plum-cart-77";
    let seen = refused_quoting(key, Value::Null).await;
    assert_eq!(seen.1, "No account for [redacted] here");
    nowhere(key, &seen);
    let moved = json!({"base_url": "https://two.example/v1", "api_key": "sk-second-server-2",
                       "api_key_scope": "model"});
    let seen = refused_quoting(key, moved).await;
    assert_eq!(seen.1, "No account for [redacted] here");
    nowhere(key, &seen);
}

#[tokio::test]
async fn a_message_that_quotes_a_short_key_is_not_shown() {
    let seen = refused_quoting("plum7", Value::Null).await;
    assert_eq!(seen.1, QUOTES_KEY);
    nowhere("plum7", &seen);
}

#[test]
fn a_key_is_hidden_as_it_is_and_as_json_writes_it() {
    let key = Secret::new("plum\"cart\\77");
    let text = r#"refused: plum"cart\77 {"key":"plum\"cart\\77"}"#;
    assert_eq!(
        clean(Some(&key), text.into()),
        r#"refused: [redacted] {"key":"[redacted]"}"#
    );
    assert_eq!(
        clean(None, "connection refused".into()),
        "connection refused"
    );
    let short = Secret::new("none");
    assert_eq!(
        clean(Some(&short), "connection refused".into()),
        "connection refused"
    );
}
