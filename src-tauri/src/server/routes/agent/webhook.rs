//! `POST /agent/webhook/{token}`: the address a service calls to start an
//! automation (the web's `routine_webhook`).
//!
//! Public, and listed in the reviewed public-route list in
//! `server/tests.rs`: the token in the address is the credential, because
//! TradingView and most senders of alerts cannot set a header.
//!
//! An address that opens nothing gets one answer, whatever the reason, and
//! counts against its caller's failures; one that opens is counted for its
//! automation, whoever calls, and never refused because of other callers. A
//! body is read only then, and no more of it than one may be. The answer
//! never waits for the run.

use super::rate_limited;
use crate::agent::routines::calls::Admitted;
use crate::agent::routines::webhooks::{self, payload, Answered, Call};
use crate::server::envelope::{error, json_response};
use crate::server::middleware::{
    count_failure, failures_exhausted, keyed_limiter_key, ClientIp, Deferred,
};
use crate::server::ratelimit::Bucket;
use crate::server::routes::{Access, RouteSpec};
use crate::services::monitor::HandledNotFound;
use crate::state::AppState;
use axum::{
    body::Body,
    extract::{rejection::PathRejection, Path, State},
    http::{header, HeaderMap, Method, StatusCode},
    response::Response,
    routing::post,
};
use serde_json::json;
use std::sync::Arc;

pub fn table() -> Vec<RouteSpec> {
    vec![RouteSpec {
        path: "/agent/webhook/{token}",
        method: Method::POST,
        access: Access::Public,
        make: || post(call),
    }]
}

fn text_of(headers: &HeaderMap, name: &str) -> Option<String> {
    let value = headers.get(name)?.to_str().ok()?.trim();
    (!value.is_empty()).then(|| value.to_string())
}

fn declares_too_much(headers: &HeaderMap) -> bool {
    text_of(headers, header::CONTENT_LENGTH.as_str())
        .and_then(|length| length.parse::<u64>().ok())
        .is_some_and(|length| length > payload::MAX_BODY_BYTES as u64)
}

fn too_large() -> Response {
    error(StatusCode::PAYLOAD_TOO_LARGE, payload::TOO_LARGE)
}

/// What every address that opens nothing gets. None of them counts toward a
/// ban of the caller's address: TradingView calls a paused automation as
/// before, and a ban would shut out every alert it sends.
fn unknown(ctx: &AppState, ip: std::net::IpAddr, deferred: bool) -> Response {
    if deferred || failures_exhausted(ctx, ip, Bucket::WebhookFail) {
        return rate_limited(Bucket::WebhookFail.limit().1.as_secs());
    }
    count_failure(ctx, ip, Bucket::WebhookFail);
    let mut response = error(StatusCode::NOT_FOUND, webhooks::UNKNOWN);
    response.extensions_mut().insert(HandledNotFound);
    response
}

fn broken(e: crate::error::AppError) -> Response {
    tracing::error!("A call to an automation could not be taken in: {}", e);
    error(
        StatusCode::INTERNAL_SERVER_ERROR,
        "The call could not be taken in. Send it again.",
    )
}

/// `202` when its run waits for its turn, `200` for a call that came before,
/// `409` when it does not run, `429` past a limit.
pub async fn call(
    State(ctx): State<Arc<AppState>>,
    ClientIp(ip): ClientIp,
    Deferred(deferred): Deferred,
    token: Result<Path<String>, PathRejection>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    if declares_too_much(&headers) {
        return too_large();
    }
    let token = token.map(|Path(token)| token).unwrap_or_default();
    let automation = match webhooks::find(&ctx, &token).await {
        Ok(Some(automation)) => automation,
        Ok(None) => return unknown(&ctx, ip, deferred),
        Err(e) => return broken(e),
    };
    let key = keyed_limiter_key("automation-webhook", &automation.to_string());
    let (limiter, bucket) = (&ctx.limiter, Bucket::AutomationCall);
    if limiter.check(bucket, key, limiter.now()).is_err() {
        return rate_limited(bucket.limit().1.as_secs());
    }
    let Ok(sent) = axum::body::to_bytes(body, payload::MAX_BODY_BYTES).await else {
        return too_large();
    };
    let call = Call {
        body: sent.to_vec(),
        content_type: text_of(&headers, header::CONTENT_TYPE.as_str()).unwrap_or_default(),
        delivery: webhooks::DELIVERY_HEADERS
            .iter()
            .find_map(|name| text_of(&headers, name)),
    };
    match webhooks::receive(&ctx, &token, call).await {
        Ok(Answered::Taken(admitted)) => taken(automation, admitted),
        Ok(Answered::Unreadable(why)) => error(StatusCode::BAD_REQUEST, why),
        Ok(Answered::Unknown) => unknown(&ctx, ip, deferred),
        Err(e) => broken(e),
    }
}

fn taken(automation: i64, admitted: Admitted) -> Response {
    let (status, body) = match admitted {
        Admitted::Accepted(run) => (
            StatusCode::ACCEPTED,
            json!({"status": "accepted", "run": run}),
        ),
        Admitted::Repeated(run) => (StatusCode::OK, json!({"status": "duplicate", "run": run})),
        Admitted::Skipped { why, limited } => (
            if limited {
                StatusCode::TOO_MANY_REQUESTS
            } else {
                StatusCode::CONFLICT
            },
            json!({"status": "skipped", "message": why}),
        ),
    };
    tracing::info!("A call to automation {} got {}", automation, status);
    json_response(status, body)
}
