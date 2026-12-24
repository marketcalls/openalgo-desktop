use super::*;
use crate::device_auth::NotReady;

async fn body(resp: Response) -> serde_json::Value {
    let bytes = axum::body::to_bytes(resp.into_body(), 1 << 16)
        .await
        .unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

/// Web test/test_device_oauth_endpoints.py::test_error_bodies_are_rfc_6749_shaped
/// and ::test_too_many_pending_requests_is_429_with_retry_after: the error
/// shape, `Retry-After` on 429, and no caching (web `_no_store`).
#[tokio::test]
async fn an_oauth_refusal_has_the_rfc_shape_and_is_never_cached() {
    let resp = oauth_refusal(
        StatusCode::TOO_MANY_REQUESTS,
        "temporarily_unavailable",
        TOO_MANY_REQUESTS,
    );
    assert_eq!(resp.status(), 429);
    assert_eq!(resp.headers()[header::RETRY_AFTER], "60");
    assert_eq!(resp.headers()[header::CACHE_CONTROL], "no-store");
    assert_eq!(resp.headers()[header::PRAGMA], "no-cache");
    assert_eq!(
        body(resp).await,
        json!({"error": "temporarily_unavailable", "error_description": TOO_MANY_REQUESTS})
    );
}

/// Web test/test_device_oauth_endpoints.py::test_polling_too_soon_is_slow_down_with_the_new_interval;
/// design revision R2.6: a machine endpoint's 404 is never a ban signal.
#[tokio::test]
async fn a_service_refusal_keeps_its_status_interval_and_404_marker() {
    let mut slow = DeviceFlowError::new(
        "slow_down",
        "Polling too often; wait longer between checks.",
    );
    slow.interval = Some(10);
    let resp = flow_refusal(&slow);
    assert_eq!(resp.status(), 400);
    assert!(resp
        .extensions()
        .get::<crate::services::monitor::HandledNotFound>()
        .is_none());
    assert_eq!(body(resp).await["interval"], 10);

    let resp = flow_refusal(&DeviceFlowError::not_ready(NotReady::Locked));
    assert_eq!(resp.status(), 404);
    assert!(resp
        .extensions()
        .get::<crate::services::monitor::HandledNotFound>()
        .is_some());
    assert_eq!(resp.headers()[header::CACHE_CONTROL], "no-store");
    let b = body(resp).await;
    assert_eq!(b["error"], "server_not_ready");
    assert!(b.get("interval").is_none());
}

/// Design revision m6: the outer layers answer a machine endpoint in the
/// OAuth shape, and every other path as before.
#[tokio::test]
async fn outer_refusals_take_the_oauth_shape_on_machine_paths_only() {
    let resp = machine_refusal("/oauth/device/token", StatusCode::BAD_REQUEST).unwrap();
    assert_eq!(
        body(resp).await,
        json!({"error": "invalid_request", "error_description": BAD_HOST})
    );
    let resp = machine_refusal("/oauth/device/code", StatusCode::TOO_MANY_REQUESTS).unwrap();
    assert_eq!(resp.headers()[header::RETRY_AFTER], "60");
    let resp = machine_refusal("/oauth/device/token", StatusCode::INTERNAL_SERVER_ERROR).unwrap();
    assert_eq!(resp.status(), 500);
    assert_eq!(body(resp).await["error"], "server_error");
    assert!(machine_refusal("/api/v1/funds", StatusCode::BAD_REQUEST).is_none());
    assert!(machine_refusal("/oauth/device/code", StatusCode::FORBIDDEN).is_none());
    let resp = banned("/oauth/device/revoke", "Access Denied").unwrap();
    assert_eq!(resp.status(), 403);
    assert_eq!(body(resp).await["error"], "access_denied");
    assert!(banned("/dashboard", "Access Denied").is_none());
}
