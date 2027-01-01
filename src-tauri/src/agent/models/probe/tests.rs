//! The key a test was sent with, in the words of the provider that refused
//! it, and what a test's outcome is kept for.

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

/// What a test left: its answer, the model as it is afterwards, and the log.
struct Seen {
    answer: Value,
    row: ModelRow,
    log: String,
}

/// Test a model at a server that gives `reply` (a status and a body), after
/// `meanwhile` has run with the request in flight. `key` is the model's own.
async fn tested(
    key: Option<&str>,
    reply: (u16, String),
    meanwhile: impl FnOnce(&AppState, i64),
) -> Seen {
    let t = crate::state::testing::build(crate::brokers::BrokerRegistry::new(), chrono::Utc::now());
    t.ctx.security.install(&Unlocked::random().unwrap());
    let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}/v1", server.local_addr().unwrap());
    let id = add(&t.ctx, &address, key);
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
            String::from_utf8_lossy(&request).contains(key.unwrap_or_default()),
            "the request carried the key"
        );
        meanwhile(&t.ctx, id);
        let (status, body) = reply;
        let kind = if status == 200 {
            "text/event-stream"
        } else {
            "application/json"
        };
        let answer = format!(
            "HTTP/1.1 {} X\r\ncontent-type: {}\r\n\
             content-length: {}\r\nconnection: close\r\n\r\n{}",
            status,
            kind,
            body.len(),
            body
        );
        socket.write_all(answer.as_bytes()).await.unwrap();
        socket.shutdown().await.unwrap();
    };
    let (answer, ()) = tokio::join!(test(&t.ctx, id), serve);
    let conn = t.ctx.sqlite.conn().unwrap();
    Seen {
        answer: answer.unwrap(),
        row: store::get(&conn, id).unwrap().unwrap(),
        log: log.text(),
    }
}

/// An OpenAI-compatible model at `address`, with a key of its own or none.
fn add(app: &AppState, address: &str, key: Option<&str>) -> i64 {
    let made = service::create(
        app,
        json!({"provider_kind": "openai_compatible", "model_name": "qwen", "base_url": address,
               "api_key": key, "api_key_scope": "model"})
        .as_object()
        .unwrap(),
    )
    .unwrap();
    made["data"]["id"].as_i64().unwrap()
}

fn edit(app: &AppState, id: i64, changes: Value) {
    service::update(app, id, changes.as_object().unwrap()).unwrap();
}

/// A provider's answer to a key it accepts.
fn accepts() -> (u16, String) {
    let part = json!({"id": "c", "object": "chat.completion.chunk", "created": 1, "model": "qwen",
        "choices": [{"index": 0, "delta": {"content": "p"}, "finish_reason": "stop"}]});
    (200, format!("data: {part}\n\ndata: [DONE]\n\n"))
}

/// A refusal in which the provider quotes the key it was sent.
fn refuses(key: &str) -> (u16, String) {
    let message = format!("No account for {key} here");
    (401, json!({"error": {"message": message}}).to_string())
}

fn nowhere(key: &str, seen: &Seen) {
    for (place, text) in [
        ("answer", seen.answer.to_string()),
        (
            "stored message",
            seen.row.last_test_error.clone().unwrap_or_default(),
        ),
        ("log", seen.log.clone()),
    ] {
        assert!(!text.contains(key), "the key is in the {place}: {text}");
    }
}

/// No pattern knows this key, so only the key itself can be looked for.
#[tokio::test]
async fn the_key_a_test_was_sent_with_is_hidden_after_the_model_moved() {
    let key = "plum-cart-77";
    let hidden = "No account for [redacted] here";
    let seen = tested(Some(key), refuses(key), |_, _| {}).await;
    assert_eq!(seen.row.last_test_error.as_deref(), Some(hidden));
    assert_eq!(seen.answer["message"], json!(hidden));
    nowhere(key, &seen);
    let seen = tested(Some(key), refuses(key), |app, id| {
        edit(
            app,
            id,
            json!({"base_url": "https://two.example/v1", "api_key": "sk-second-server-2",
                   "api_key_scope": "model"}),
        );
    })
    .await;
    assert!(
        seen.log.contains(hidden),
        "the refusal is logged: {}",
        seen.log
    );
    nowhere(key, &seen);
}

#[tokio::test]
async fn a_message_that_quotes_a_short_key_is_not_shown() {
    let seen = tested(Some("plum7"), refuses("plum7"), |_, _| {}).await;
    assert_eq!(seen.row.last_test_error.as_deref(), Some(QUOTES_KEY));
    nowhere("plum7", &seen);
}

/// A pass belongs to the address and the key that were tested.
#[tokio::test]
async fn a_pass_is_not_kept_for_an_address_or_a_key_that_was_not_tested() {
    let first = "sk-first-server-01";
    for (key, changes, kept) in [
        (Some(first), json!({"display_name": "Mine"}), true),
        (
            Some(first),
            json!({"api_key": first, "api_key_scope": "model"}),
            true,
        ),
        (
            Some(first),
            json!({"base_url": "https://two.example/v1", "api_key": "sk-second-server-2",
                   "api_key_scope": "model"}),
            false,
        ),
        (
            Some(first),
            json!({"api_key": "sk-second-key-0002", "api_key_scope": "model"}),
            false,
        ),
        (None, json!({"display_name": "Mine"}), true),
        (None, json!({"base_url": "https://two.example/v1"}), false),
        (
            None,
            json!({"api_key": first, "api_key_scope": "model"}),
            false,
        ),
    ] {
        let seen = tested(key, accepts(), |app, id| edit(app, id, changes.clone())).await;
        let (said, result) = if kept {
            (PASSED, Some(true))
        } else {
            (CHANGED, None)
        };
        assert_eq!(seen.answer["ok"], json!(kept), "{changes}");
        assert_eq!(seen.answer["message"], json!(said), "{changes}");
        assert_eq!(seen.row.last_test_ok, result, "{changes}");
        assert_eq!(seen.row.is_default, kept, "{changes}");
        assert_eq!(seen.answer["data"]["last_test_ok"], json!(result));
    }
}

/// A deleted model's id is given to the next one that is added.
#[tokio::test]
async fn a_pass_is_not_given_to_the_model_that_took_a_deleted_ones_id() {
    let seen = tested(None, accepts(), |app, id| {
        service::delete(app, id).unwrap();
        assert_eq!(add(app, "https://two.example/v1", None), id);
    })
    .await;
    assert_eq!(seen.answer["message"], json!(CHANGED));
    assert_eq!(seen.row.last_test_ok, None);
    assert!(!seen.row.is_default);
}

/// The refusal of an old key says nothing about the one that replaced it.
#[tokio::test]
async fn a_replaced_keys_refusal_does_not_take_the_default_away() {
    let key = "sk-first-server-01";
    let seen = tested(Some(key), refuses(key), |app, id| {
        {
            let conn = app.sqlite.conn().unwrap();
            store::record_test(&conn, id, true, None, app.now()).unwrap();
        }
        edit(
            app,
            id,
            json!({"api_key": "sk-second-key-0002", "api_key_scope": "model"}),
        );
    })
    .await;
    assert_eq!(seen.answer["ok"], json!(false));
    assert_eq!(seen.answer["message"], json!(CHANGED));
    assert_eq!(seen.row.last_test_ok, Some(true));
    assert!(seen.row.is_default);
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
