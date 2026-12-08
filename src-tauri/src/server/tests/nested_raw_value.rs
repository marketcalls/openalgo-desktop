//! RUSTSEC-2026-0650: serde_json before 1.0.157 let a value nested inside
//! `"$serde_json::private::RawValue"` strings escape its nesting limit of
//! 128, so parsing a crafted body into a `serde_json::Value` overflowed the
//! stack and aborted the app. The `raw_value` feature is on in this build
//! (tauri and axum enable it). An `/api/v1` body is parsed into a `Value`
//! before its API key is checked, since the key travels in the body:
//! `envelope::read_json_object` for most endpoints, `SilentJson` for
//! `/api/v1/strategy/*`, and the device gate (`api_gate::substitute`) for a
//! Bearer call; `POST /mcp` reads its body (`SilentJson`) before its token.
//! Each is driven here without any credential, on a thread with a tokio
//! worker's 2 MiB stack: with an affected serde_json the test process
//! aborts instead of passing.

use super::device_api_gate::{bearer, post_raw};
use super::*;
use crate::server::envelope::BAD_REQUEST_MSG;

/// The advisory's payload: `layers` RawValue strings, each wrapping 120
/// nested arrays around the next.
fn nested_raw_value(layers: usize) -> String {
    let mut nested = "1".to_string();
    for _ in 0..layers {
        let text = format!("{}{nested}{}", "[".repeat(120), "]".repeat(120))
            .replace('\\', "\\u005c")
            .replace('"', "\\u0022");
        nested = format!(r#"{{"$serde_json::private::RawValue":"{text}"}}"#);
    }
    nested
}

#[test]
fn a_nested_raw_value_body_is_refused_before_any_key_is_checked() {
    std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(refused_on_each_parse_path())
        })
        .unwrap()
        .join()
        .unwrap();
}

async fn refused_on_each_parse_path() {
    // 36,000 levels deep, and still under the body limit every /api/v1
    // route reads within.
    let body = nested_raw_value(300);
    assert!(
        body.len() < crate::config::BODY_LIMIT_BYTES,
        "{} bytes",
        body.len()
    );
    let h = H::new();
    let json = Some("application/json");

    let (s, v) = h.json(post_raw("/api/v1/placeorder", &body, json)).await;
    assert_eq!(
        (s, v),
        (StatusCode::BAD_REQUEST, json!({"message": BAD_REQUEST_MSG}))
    );

    // Read as no body at all, which the schema then refuses field by field.
    let (s, v) = h.json(post_raw("/api/v1/strategy/list", &body, json)).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{}", v);

    let (s, v) = h
        .json(bearer(post_raw("/api/v1/placeorder", &body, json), "x"))
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "{}", v);

    let (s, v) = h.json(post_raw("/mcp", &body, json)).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "{}", v);
}
