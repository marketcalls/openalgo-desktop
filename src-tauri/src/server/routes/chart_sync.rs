//! Chart sync routes (web `blueprints/chart_sync.py`): /trading saves its
//! chart setup and reads it back.
//!
//! `PUT /chart-sync/api/state` is the page's save and `GET
//! /chart-sync/api/summary` its own bookkeeping; `GET /chart-sync/api/state`
//! (the document and the module manifest, with an ETag) and `GET
//! /chart-sync/api/modules/{sha256}` (one module's bytes by content hash)
//! are the reads. All four take the signed-in session; the save also takes
//! the global CSRF check, whose refusal here carries `reason: "csrf"`
//! (`middleware::session_layer`), the one the page resends on. None reads
//! the `Authorization` header: a header there is neither read nor refused.
//!
//! Each route counts the call against its own window before the body is
//! read ([`Caller`] runs before [`SetupBody`]), keyed by the browser
//! session. Errors are answered in the API's shape, `{"status": "error",
//! "message", "reason"}`, with a sentence a trader can read. A module 404
//! is marked handled, so it never counts toward the monitor's 404 ban
//! (design review M1): a reader asking for a stale hash is not a scanner.

use crate::server::envelope::{json_response, not_authenticated};
use crate::server::middleware::{keyed_limiter_key, AuthedUser};
use crate::server::ratelimit::{Admission, Bucket};
use crate::server::routes::RouteSpec;
use crate::services::monitor::HandledNotFound;
use crate::state::AppState;
use crate::trading::chart_sync::document::{self, SaveBody};
use crate::trading::chart_sync::service::{self, ReadQuery, Reply};
use crate::trading::chart_sync::{
    ChartSyncError, CHECK_UNAVAILABLE_MESSAGE, LOCKED_MESSAGE, SERVER_MESSAGE, UNAVAILABLE_MESSAGE,
};
use axum::body::{Body, Bytes};
use axum::extract::{FromRequest, FromRequestParts, Path, RawQuery, Request, State};
use axum::http::{header, request::Parts, HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::response::Response;
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;

type Ctx = State<Arc<AppState>>;

/// Every chart sync path starts with this.
pub const API_PREFIX: &str = "/chart-sync/api/";

pub const CSRF_MESSAGE: &str =
    "Your session's form token expired. The chart setup will be saved again in a moment.";
pub const RATE_LIMITED_MESSAGE: &str = "Too many chart setup requests. Try again in a minute.";
pub const METHOD_MESSAGE: &str = "This chart setup address does not take that kind of request.";

pub fn table() -> Vec<RouteSpec> {
    vec![
        r!(PUT, "/chart-sync/api/state", User, save),
        r!(GET, "/chart-sync/api/state", User, state),
        r!(GET, "/chart-sync/api/summary", User, summary),
        r!(GET, "/chart-sync/api/modules/{sha256}", User, module),
    ]
}

fn error(status: StatusCode, message: &str, reason: Option<&str>) -> Response {
    let mut body = json!({"status": "error", "message": message});
    if let Some(reason) = reason {
        body["reason"] = json!(reason);
    }
    json_response(status, body)
}

/// The CSRF refusal under the chart sync namespace: the page resends its
/// save once, with a fresh token, only on this reason (the desktop's global
/// refusal carries none).
pub fn csrf_refused() -> Response {
    error(StatusCode::BAD_REQUEST, CSRF_MESSAGE, Some("csrf"))
}

/// A method a chart sync path does not take: JSON with a reason (axum adds
/// `Allow`). The web answers Werkzeug's HTML 405 here; a recorded
/// deviation, so a client of this namespace always reads JSON.
pub fn method_not_allowed() -> Response {
    error(
        StatusCode::METHOD_NOT_ALLOWED,
        METHOD_MESSAGE,
        Some("method_not_allowed"),
    )
}

fn rate_limited() -> Response {
    let mut r = error(
        StatusCode::TOO_MANY_REQUESTS,
        RATE_LIMITED_MESSAGE,
        Some("rate_limited"),
    );
    r.headers_mut()
        .insert(header::RETRY_AFTER, HeaderValue::from_static("60"));
    r
}

/// A refusal of the service as the API's error shape.
fn refused(e: ChartSyncError, what: &str) -> Response {
    match e {
        ChartSyncError::Refused {
            status,
            reason,
            message,
        } => error(
            StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_REQUEST),
            message,
            Some(reason),
        ),
        ChartSyncError::CheckUnavailable => error(
            StatusCode::SERVICE_UNAVAILABLE,
            CHECK_UNAVAILABLE_MESSAGE,
            Some("check_unavailable"),
        ),
        ChartSyncError::Locked => error(StatusCode::SERVICE_UNAVAILABLE, LOCKED_MESSAGE, None),
        ChartSyncError::Unavailable => error(
            StatusCode::SERVICE_UNAVAILABLE,
            UNAVAILABLE_MESSAGE,
            Some("unavailable"),
        ),
        ChartSyncError::Failed(e) => {
            tracing::error!("{} failed: {}", what, e);
            error(StatusCode::INTERNAL_SERVER_ERROR, SERVER_MESSAGE, None)
        }
    }
}

/// A reply the service built byte for byte, as the response.
fn reply(r: Reply) -> Response {
    let mut response = Response::new(Body::from(r.body));
    *response.status_mut() = StatusCode::from_u16(r.status).unwrap_or(StatusCode::OK);
    for (name, value) in r.headers {
        if let (Ok(name), Ok(value)) = (HeaderName::try_from(name), HeaderValue::try_from(value)) {
            response.headers_mut().insert(name, value);
        }
    }
    if r.status == 404 {
        response.extensions_mut().insert(HandledNotFound);
    }
    response
}

/// The signed-in caller, counted against the route's window first (per
/// browser session, so another browser of the account cannot spend it).
pub struct Caller<const BUCKET: u8>(AuthedUser);

const SAVE: u8 = 0;
const SUMMARY: u8 = 1;
const STATE: u8 = 2;
const MODULE: u8 = 3;

impl<const BUCKET: u8> FromRequestParts<Arc<AppState>> for Caller<BUCKET> {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, ctx: &Arc<AppState>) -> Result<Self, Response> {
        let Some(user) = parts.extensions.get::<AuthedUser>().cloned() else {
            return Err(not_authenticated());
        };
        let bucket = match BUCKET {
            SAVE => Bucket::ChartSyncSave,
            SUMMARY => Bucket::ChartSyncSummary,
            STATE => Bucket::ChartSyncState,
            _ => Bucket::ChartSyncModule,
        };
        let key = keyed_limiter_key("chart-sync", &user.session_id);
        match ctx.limiter.admit(bucket, key, ctx.limiter.now()) {
            Admission::Allowed => Ok(Caller(user)),
            Admission::Over(_) | Admission::OverflowOver(_) => Err(rate_limited()),
        }
    }
}

/// A save's body: at most 1 MiB (a declared length over it is refused
/// before anything is read), read once and parsed here, in the extractor,
/// so no handler deserializes a body that skipped the size check.
pub struct SetupBody(SaveBody);

fn too_large() -> Response {
    refused(ChartSyncError::too_large(), "")
}

impl FromRequest<Arc<AppState>> for SetupBody {
    type Rejection = Response;

    async fn from_request(req: Request, ctx: &Arc<AppState>) -> Result<Self, Response> {
        let declared = req
            .headers()
            .get(header::CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<u64>().ok());
        if declared.is_some_and(|n| n > crate::trading::chart_sync::limits::REQUEST as u64) {
            return Err(too_large());
        }
        let bytes = Bytes::from_request(req, ctx).await.map_err(|e| {
            if e.status() == StatusCode::PAYLOAD_TOO_LARGE {
                too_large()
            } else {
                refused(ChartSyncError::malformed(), "")
            }
        })?;
        document::read_body(&bytes)
            .map(SetupBody)
            .map_err(|e| refused(e, "Reading a chart setup save"))
    }
}

/// PUT /chart-sync/api/state
pub async fn save(
    State(ctx): Ctx,
    Caller(u): Caller<SAVE>,
    SetupBody(body): SetupBody,
) -> Response {
    match service::save(&ctx, &u.username, body).await {
        Ok(data) => success(data),
        Err(e) => refused(e, "Saving the chart setup"),
    }
}

/// `{"status": "success", "data": ...}`, keys sorted as Flask's `jsonify`
/// writes them.
fn success(data: serde_json::Value) -> Response {
    json_response(StatusCode::OK, json!({"status": "success", "data": data}))
}

/// GET /chart-sync/api/summary
pub async fn summary(State(ctx): Ctx, Caller(u): Caller<SUMMARY>) -> Response {
    match service::summary(&ctx, &u.username).await {
        Ok(data) => success(data),
        Err(e) => refused(e, "Reading the chart setup summary"),
    }
}

/// `?v=` and `?budget=`; anything else in the query is ignored.
#[derive(Debug, Default, Deserialize)]
struct StateParams {
    v: Option<String>,
    budget: Option<String>,
}

fn header_text(headers: &HeaderMap, name: header::HeaderName) -> Option<String> {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(String::from)
}

/// GET /chart-sync/api/state?v=&budget=
pub async fn state(
    State(ctx): Ctx,
    Caller(u): Caller<STATE>,
    RawQuery(raw): RawQuery,
    headers: HeaderMap,
) -> Response {
    let Ok(params) = serde_urlencoded::from_str::<StateParams>(raw.as_deref().unwrap_or("")) else {
        return refused(ChartSyncError::bad_query(), "");
    };
    let query = ReadQuery {
        v: params.v,
        budget: params.budget,
        if_none_match: header_text(&headers, header::IF_NONE_MATCH),
        accept_encoding: header_text(&headers, header::ACCEPT_ENCODING),
    };
    match service::state(&ctx, &u.username, query).await {
        Ok(r) => reply(r),
        Err(e) => refused(e, "Reading the chart setup"),
    }
}

/// GET /chart-sync/api/modules/{sha256}
pub async fn module(
    State(ctx): Ctx,
    Caller(_): Caller<MODULE>,
    Path(sha256): Path<String>,
) -> Response {
    match service::module(&ctx, &sha256).await {
        Ok(r) => reply(r),
        Err(e) => refused(e, "Reading a chart module"),
    }
}
