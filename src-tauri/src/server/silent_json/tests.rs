use super::*;
use axum::{
    body::Body,
    extract::DefaultBodyLimit,
    http::{Request as HttpRequest, StatusCode},
    response::IntoResponse,
    routing::post,
    Router,
};
use http_body_util::BodyExt;
use serde_json::json;
use tower::ServiceExt;

/// What the extractor made of the body, as JSON the test can compare.
async fn seen(body: SilentJson) -> axum::response::Response {
    let empty = body.is_empty();
    let value = body.value().cloned();
    let object = body.into_object().is_some();
    axum::Json(json!({"empty": empty, "value": value, "object": object})).into_response()
}

async fn required(body: SilentJson) -> axum::response::Response {
    match body.required_object() {
        Ok(m) => axum::Json(Value::Object(m)).into_response(),
        Err(sentence) => (StatusCode::BAD_REQUEST, sentence).into_response(),
    }
}

async fn raw(_body: Bytes) -> &'static str {
    "read"
}

fn app(limit: usize) -> Router {
    Router::new()
        .route("/seen", post(seen))
        .route("/required", post(required))
        .route("/raw", post(raw))
        .layer(DefaultBodyLimit::max(limit))
}

async fn call(app: Router, path: &str, body: &'static [u8]) -> (StatusCode, Vec<u8>) {
    let req = HttpRequest::post(path).body(Body::from(body)).unwrap();
    let resp = app.oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    (status, bytes.to_vec())
}

async fn seen_as(body: &'static [u8]) -> Value {
    let (status, bytes) = call(app(1024), "/seen", body).await;
    assert_eq!(status, StatusCode::OK);
    serde_json::from_slice(&bytes).unwrap()
}

#[tokio::test]
async fn a_body_reads_as_flask_get_json_silent() {
    assert_eq!(
        seen_as(br#"{"a": 1}"#).await,
        json!({"empty": false, "value": {"a": 1}, "object": true})
    );
    assert_eq!(
        seen_as(b"[1, 2]").await,
        json!({"empty": false, "value": [1, 2], "object": false})
    );
    assert_eq!(
        seen_as(b"null").await,
        json!({"empty": false, "value": null, "object": false})
    );
    assert_eq!(
        seen_as(b"not json").await,
        json!({"empty": false, "value": null, "object": false})
    );
    assert_eq!(
        seen_as(b"").await,
        json!({"empty": true, "value": null, "object": false})
    );
}

#[tokio::test]
async fn a_required_body_is_refused_in_the_webs_words() {
    let (status, bytes) = call(app(1024), "/required", b"").await;
    assert_eq!(
        (status, bytes.as_slice()),
        (StatusCode::BAD_REQUEST, BODY_REQUIRED.as_bytes())
    );
    let (status, bytes) = call(app(1024), "/required", b"{oops").await;
    assert_eq!(
        (status, bytes.as_slice()),
        (StatusCode::BAD_REQUEST, BODY_REQUIRED.as_bytes())
    );
    let (status, bytes) = call(app(1024), "/required", b"[]").await;
    assert_eq!(
        (status, bytes.as_slice()),
        (StatusCode::BAD_REQUEST, BODY_NOT_AN_OBJECT.as_bytes())
    );
    let (status, bytes) = call(app(1024), "/required", br#"{"k": "v"}"#).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        serde_json::from_slice::<Value>(&bytes).unwrap(),
        json!({"k": "v"})
    );
}

/// The size check comes before any parsing, and a body over the route's
/// limit gets the same refusal as a route that reads raw `Bytes`.
#[tokio::test]
async fn a_body_over_the_limit_is_refused_before_it_is_parsed() {
    let big: &'static [u8] = br#"{"padding": "0123456789012345678901234567890123456789"}"#;
    let (parsed_status, parsed_body) = call(app(16), "/seen", big).await;
    let (raw_status, raw_body) = call(app(16), "/raw", big).await;
    assert_eq!(parsed_status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!((parsed_status, parsed_body), (raw_status, raw_body));
}
