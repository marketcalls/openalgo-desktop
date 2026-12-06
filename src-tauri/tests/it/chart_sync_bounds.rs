//! Chart sync counts a save before it builds it (CLAUDE.md "Count before
//! allocating", chart sync design review m5): the body is counted while it
//! is parsed and refused past 250,000 values, so a 1 MiB body of half a
//! million small values never builds the rest. The route runs under a cap
//! on its largest single allocation (`alloc_support::capped`); the control
//! shows the bound tells a counted parse from one that reads the whole body
//! first, so the test fails if the count ever moves after the parse.

use crate::alloc_support::{capped, capped_sync};
use crate::webui_support::{signed_in, with};
use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use serde_json::Value;

/// No request here needs a single allocation anywhere near this.
const CAP: usize = 64 << 20;
/// The largest single allocation a refused save may make. Counted, the list
/// stops at 250,000 values, inside 262,144 slots (8 MiB at 32 bytes a
/// value); read whole, its 520,000 values grow it to 524,288 (16 MiB).
const BOUND: usize = 12 << 20;

/// A save of 520,000 values, just under the 1 MiB request limit.
fn crowded_save() -> String {
    let zeros = vec!["0"; 520_000].join(",");
    format!(
        r#"{{"mode":"replace","writer":"q2Jx0bE1n9wYxk3a","library":"2.7.5","workspace":[{zeros}]}}"#
    )
}

#[tokio::test]
async fn a_save_past_the_value_count_is_refused_before_it_is_built() {
    let body = crowded_save();
    assert!(body.len() < 1_048_576, "{} bytes", body.len());
    let (_, read_whole) = capped_sync(CAP, || {
        serde_json::from_slice::<Value>(body.as_bytes()).is_ok()
    });
    assert!(
        read_whole > BOUND,
        "the control read the whole body with {read_whole} bytes at most in one allocation"
    );

    let (h, cookie, csrf) = signed_in();
    let req = with(
        Request::builder()
            .method(Method::PUT)
            .uri("/chart-sync/api/state")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body))
            .unwrap(),
        &cookie,
        Some(&csrf),
    );
    let ((status, _, reply), largest) = capped(CAP, h.send(req)).await;
    let reply: Value = serde_json::from_slice(&reply).unwrap_or(Value::Null);
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE, "{reply}");
    assert_eq!(reply["reason"], "request_too_large", "{reply}");
    assert!(largest < BOUND, "{largest} bytes in one allocation");
}
