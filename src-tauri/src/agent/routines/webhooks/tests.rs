//! What a call sent and what is made of it, without a server: the cases of
//! the web's `test/test_agent_routine_triggers.py` (`TestTriggers`). The
//! door itself is tested over HTTP (`server/tests/agent_webhook.rs`).

use super::address::{digest, is_token, new_token};
use super::payload::{read, MAX_BODY_BYTES};
use super::*;
use serde_json::json;

const JSON: &str = "application/json";

fn read_text(text: &str, content_type: &str) -> String {
    read(text.as_bytes(), content_type).unwrap()
}

#[test]
fn a_token_is_known_by_its_shape_before_any_lookup() {
    let token = new_token();
    assert!(is_token(&token) && is_token(&new_token()));
    assert_ne!(token, new_token());
    for other in [
        "oaar_short".to_string(),
        token.replace("oaar_", "oaws_"),
        token[5..].to_string(),
        format!("{}x", token),
        token.replacen(|c: char| c.is_ascii_digit(), "%", 1) + "%",
        String::new(),
    ] {
        assert!(!is_token(&other), "{}", other);
    }
    assert_eq!(digest(&token), digest(&token));
    assert!(!digest(&token).contains(&token[5..]));
}

#[test]
fn json_is_laid_out_without_keys_or_addresses() {
    let token = new_token();
    let sent = json!({
        "symbol": "NIFTY", "secret": "s3cret", "passphrase": "open sesame",
        "nested": {"apiKey": "abc", "note": format!("posted to /agent/webhook/{}", token)},
        "list": [{"X-Auth": "hidden"}, "ghp_0123456789abcdefghij0123"],
    });
    let text = read_text(&sent.to_string(), JSON);
    assert!(text.contains("\"symbol\": \"NIFTY\""), "{}", text);
    assert!(
        text.contains("posted to /agent/webhook/[redacted]"),
        "{}",
        text
    );
    for key in ["s3cret", "sesame", "\"abc\"", "hidden", "ghp_", &token] {
        assert!(!text.contains(key), "{} in {}", key, text);
    }
}

/// TradingView writes a value it does not have as `NaN`, which JSON has not
/// and Python reads: the body is still one with names, so its secret goes.
#[test]
fn json_as_tradingview_writes_it_is_laid_out_too() {
    let text = read_text(r#"{"secret": "s3cret", "qty": NaN}"#, "text/plain");
    assert!(text.contains("\"secret\": \"[redacted]\""), "{}", text);
    assert!(text.contains("\"qty\": \"nan\""), "{}", text);
}

#[test]
fn a_form_and_plain_text_are_read_too() {
    let form = "application/x-www-form-urlencoded; charset=utf-8";
    let text = read_text("symbol=SBIN&passwd=x1y2&note=up+1%25", form);
    assert!(text.contains("\"symbol\": \"SBIN\"") && text.contains("\"up 1%\""));
    assert!(!text.contains("x1y2"), "{}", text);
    let plain = "NIFTY crossed 24500, the author: nobody";
    assert_eq!(read_text(plain, "text/plain"), plain);
}

/// A body that is neither JSON nor a form still names its secrets.
#[test]
fn a_secret_named_in_plain_text_is_taken_out() {
    for (sent, shown) in [
        (
            "BUY SBIN secret=s3cret qty=1",
            "BUY SBIN secret=[redacted] qty=1",
        ),
        ("token: 'a b' end", "token: [redacted] end"),
        (
            "{\"api_key\": \"k\\\"1\", \"symbol\": \"SBIN\",}",
            "{\"api_key\": [redacted], \"symbol\": \"SBIN\",}",
        ),
        ("Authorization: Basic dXNlcg==", "Authorization: [redacted]"),
    ] {
        assert_eq!(read_text(sent, "text/plain"), shown);
    }
}

#[test]
fn a_body_that_cannot_be_read_says_why() {
    let large = vec![b'x'; MAX_BODY_BYTES + 1];
    assert!(read(&large, "").unwrap_err().contains("larger than"));
    assert!(read(&large[1..], "").is_ok());
    assert!(read(b"\xff\xfe", "").unwrap_err().contains("UTF-8"));
}

#[test]
fn a_long_body_is_cut_and_an_empty_one_says_so() {
    let long = read_text(&"y".repeat(9000), "text/plain");
    assert!(long.ends_with("y\n[cut at 8,000 characters]"));
    assert_eq!(long.matches('y').count(), 8000);
    assert_eq!(read_text("  ", ""), "(The call sent no body.)");
    let deep = format!("{}1{}", "[".repeat(40), "]".repeat(40));
    assert!(read_text(&deep, JSON).contains("[cut]"));
    let many = read_text(&json!(vec![7; 500]).to_string(), JSON);
    assert_eq!(many.matches('7').count(), 100);
}

#[test]
fn a_delivery_is_named_by_its_sender_or_by_what_it_says() {
    let call = |delivery: Option<&str>, body: &str| {
        delivery_of(&Call {
            body: body.into(),
            content_type: String::new(),
            delivery: delivery.map(String::from),
        })
    };
    assert_eq!(call(Some("d-1"), "a"), call(Some(" d-1 "), "b"));
    assert_ne!(call(Some("d-1"), "a"), call(Some("d-2"), "a"));
    assert_eq!(call(None, "a"), call(Some(" "), "a"));
    assert_ne!(call(None, "a"), call(None, "b"));
    assert_ne!(call(Some("a"), "a"), call(None, "a"));
}
