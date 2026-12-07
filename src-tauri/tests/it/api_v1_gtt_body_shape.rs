//! web: test/test_gtt_api_body_shape.py
//!
//! The GTT cancel and modify endpoints refuse a body that is not a JSON
//! object with 400 before validation, in Live and in Analyze mode, so
//! neither reaches its service or publishes an event for it.

use crate::api_v1_support::H;
use axum::http::StatusCode;
use openalgo_desktop_lib::brokers::mock::MockCall;
use serde_json::{json, Value};

const ENDPOINTS: [&str; 2] = ["/api/v1/cancelgttorder", "/api/v1/modifygttorder"];

fn gtt_calls(h: &H) -> usize {
    h.mock
        .calls()
        .iter()
        .filter(|c| matches!(c, MockCall::CancelGtt(_) | MockCall::ModifyGtt(_)))
        .count()
}

/// Web test/test_gtt_api_body_shape.py::test_a_body_that_is_not_an_object_is_refused_with_400
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_body_that_is_not_an_object_is_refused_with_400() {
    let h = H::new().await;
    for analyze in [false, true] {
        h.analyze(analyze);
        h.recorder.clear();
        for url in ENDPOINTS {
            for body in [json!(["apikey", "x"]), json!("trigger"), json!(42)] {
                let (s, v) = h.post(url, body.clone()).await;
                assert_eq!(s, StatusCode::BAD_REQUEST, "{} {} {}", url, body, analyze);
                assert_eq!(
                    v,
                    json!({"status": "error", "message": "Send the request as a JSON object."}),
                    "{} {} {}",
                    url,
                    body,
                    analyze
                );
            }
        }
        // A validation failure would publish a GTT failure event; none came.
        assert!(h.recorder.wait_for(1).await.is_empty(), "{}", analyze);
    }
    assert_eq!(gtt_calls(&h), 0);
    h.shutdown().await;
}

/// Web test/test_gtt_api_body_shape.py::test_an_object_missing_its_fields_is_still_a_validation_error
///
/// Desktop also covers the bodies Python reads as false (`request.json or
/// {}`): they are an empty object to the schema, so a validation error too.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_object_missing_its_fields_is_still_a_validation_error() {
    let h = H::new().await;
    h.analyze(false);
    let falsy: [Value; 6] = [
        json!({"apikey": "x"}),
        json!([]),
        json!(""),
        json!(0),
        json!(false),
        Value::Null,
    ];
    for url in ENDPOINTS {
        for body in &falsy {
            h.recorder.clear();
            let (s, v) = h.post(url, body.clone()).await;
            assert_eq!(s, StatusCode::BAD_REQUEST, "{} {}", url, body);
            assert_eq!(v["status"], "error", "{} {}", url, body);
            assert_ne!(
                v["message"], "Send the request as a JSON object.",
                "{} {}",
                url, body
            );
            assert_eq!(h.recorder.wait_for(1).await.len(), 1, "{} {}", url, body);
        }
    }
    assert_eq!(gtt_calls(&h), 0);
    h.shutdown().await;
}
