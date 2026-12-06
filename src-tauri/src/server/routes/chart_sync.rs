//! Chart sync routes (web `blueprints/chart_sync.py`): /trading saves its
//! chart setup, and the browser or a signed-in device reads it back.
//!
//! `PUT /chart-sync/api/state` is the page's save and `GET
//! /chart-sync/api/summary` its own bookkeeping: both take the signed-in
//! session alone, and the save the global CSRF check, whose refusal here
//! carries `reason: "csrf"` (`middleware::session_layer`), the one the page
//! resends on. Neither reads the `Authorization` header: a header there is
//! neither read nor refused.
//!
//! `GET /chart-sync/api/state` (the document and the module manifest, with
//! an ETag) and `GET /chart-sync/api/modules/{sha256}` (one module's bytes
//! by content hash) take the session or a device token with Charts
//! (`Access::SessionOrDevice`: a Bearer header is decided by the token
//! alone, the cookie beside it ignored). `GET /chart-sync/api/instrument`
//! (an OpenScript study's instrument facts) takes a device token alone
//! (`Access::DeviceOnly`); the session keeps `/openscript/instrument`. The
//! guard of device sign-in answers every device refusal
//! (`device_auth::guard`).
//!
//! Each route counts the call against its own window before anything else
//! is read ([`Counted`] runs before [`SetupBody`]): a browser session's
//! window, or a device's (its grant), under a keyed digest. Errors are
//! answered in the API's shape, `{"status": "error", "message",
//! "reason"}`, with a sentence a trader can read. A module 404 is marked
//! handled, so it never counts toward the monitor's 404 ban (design review
//! M1): a reader asking for a stale hash is not a scanner.

use crate::device_auth::guard::Caller;
use crate::server::envelope::json_response;
use crate::server::middleware::keyed_limiter_key;
use crate::server::ratelimit::{Admission, Bucket};
use crate::server::routes::RouteSpec;
use crate::services::monitor::HandledNotFound;
use crate::state::AppState;
use crate::trading::chart_sync::document::{self, SaveBody};
use crate::trading::chart_sync::service::{self, ReadQuery, Reader, Reply};
use crate::trading::chart_sync::{
    ChartSyncError, CHECK_UNAVAILABLE_MESSAGE, LOCKED_MESSAGE, SERVER_MESSAGE, UNAVAILABLE_MESSAGE,
};
use crate::trading::names::instrument_query;
use axum::body::{Body, Bytes};
use axum::extract::{FromRequest, FromRequestParts, Path, RawQuery, Request, State};
use axum::http::{header, request::Parts, HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::response::Response;
use serde::Deserialize;
use serde_json::json;
use std::marker::PhantomData;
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
        r!(
            GET,
            "/chart-sync/api/state",
            SessionOrDevice(ReadCharts),
            state
        ),
        r!(GET, "/chart-sync/api/summary", User, summary),
        r!(
            GET,
            "/chart-sync/api/modules/{sha256}",
            SessionOrDevice(ReadCharts),
            module
        ),
        r!(
            GET,
            "/chart-sync/api/instrument",
            DeviceOnly(ReadCharts),
            instrument
        ),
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

pub(crate) fn rate_limited() -> Response {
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

/// A route's request window: its bucket, and the 429 past it.
pub(crate) trait Window {
    const BUCKET: Bucket;

    fn over() -> Response {
        rate_limited()
    }
}

pub(crate) struct SaveWindow;
pub(crate) struct SummaryWindow;
pub(crate) struct StateWindow;
pub(crate) struct ModuleWindow;
pub(crate) struct InstrumentWindow;

impl Window for SaveWindow {
    const BUCKET: Bucket = Bucket::ChartSyncSave;
}
impl Window for SummaryWindow {
    const BUCKET: Bucket = Bucket::ChartSyncSummary;
}
impl Window for StateWindow {
    const BUCKET: Bucket = Bucket::ChartSyncState;
}
impl Window for ModuleWindow {
    const BUCKET: Bucket = Bucket::ChartSyncModule;
}
impl Window for InstrumentWindow {
    const BUCKET: Bucket = Bucket::ChartSyncInstrument;
}

/// The caller the route's guard admitted (the browser session, or a device
/// on its token), counted against the route's window `W` before anything
/// else is read: per browser session, so another browser of the account
/// cannot spend it, or per device (its grant), never reading the session
/// (web `_read_rate_key`). Both under a keyed digest.
pub(crate) struct Counted<W: Window>(pub(crate) Caller, pub(crate) PhantomData<W>);

impl<W: Window> FromRequestParts<Arc<AppState>> for Counted<W> {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, ctx: &Arc<AppState>) -> Result<Self, Response> {
        let caller = Caller::from_request_parts(parts, ctx).await?;
        let key = match &caller {
            Caller::Session(user) => keyed_limiter_key("chart-sync", &user.session_id),
            Caller::Device(device) => keyed_limiter_key("chart-sync-device", &device.grant_id),
        };
        match ctx.limiter.admit(W::BUCKET, key, ctx.limiter.now()) {
            Admission::Allowed => Ok(Counted(caller, PhantomData)),
            Admission::Over(_) | Admission::OverflowOver(_) => Err(W::over()),
        }
    }
}

/// Who reads: the session's account, or the device's (the token's).
fn reader(caller: &Caller) -> Reader {
    match caller.device() {
        Some(device) => Reader::Device(device.username.clone()),
        None => Reader::Session(caller.username().to_string()),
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
pub(crate) async fn save(
    State(ctx): Ctx,
    Counted(caller, _): Counted<SaveWindow>,
    SetupBody(body): SetupBody,
) -> Response {
    match service::save(&ctx, caller.username(), body).await {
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
pub(crate) async fn summary(
    State(ctx): Ctx,
    Counted(caller, _): Counted<SummaryWindow>,
) -> Response {
    match service::summary(&ctx, caller.username()).await {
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
pub(crate) async fn state(
    State(ctx): Ctx,
    Counted(caller, _): Counted<StateWindow>,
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
    match service::state(&ctx, reader(&caller), query).await {
        Ok(r) => reply(r),
        Err(e) => refused(e, "Reading the chart setup"),
    }
}

/// GET /chart-sync/api/modules/{sha256}
pub(crate) async fn module(
    State(ctx): Ctx,
    Counted(caller, _): Counted<ModuleWindow>,
    Path(sha256): Path<String>,
) -> Response {
    match service::module(&ctx, reader(&caller), &sha256).await {
        Ok(r) => reply(r),
        Err(e) => refused(e, "Reading a chart module"),
    }
}

/// The first value of `name` in a query, as Flask's `request.args.get`
/// reads it; a query that does not decode names nothing.
fn first_param(raw: Option<&str>, name: &str) -> Option<String> {
    serde_urlencoded::from_str::<Vec<(String, String)>>(raw.unwrap_or(""))
        .ok()?
        .into_iter()
        .find_map(|(k, v)| (k == name).then_some(v))
}

/// GET /chart-sync/api/instrument?symbol=&exchange= (a device only)
pub(crate) async fn instrument(
    State(ctx): Ctx,
    _: Counted<InstrumentWindow>,
    RawQuery(raw): RawQuery,
) -> Response {
    let symbol = first_param(raw.as_deref(), "symbol");
    let exchange = first_param(raw.as_deref(), "exchange");
    let (symbol, exchange) = match instrument_query(symbol.as_deref(), exchange.as_deref()) {
        Ok(checked) => checked,
        Err(why) => return error(StatusCode::BAD_REQUEST, why.message(), Some("malformed")),
    };
    match service::instrument(&ctx, symbol, exchange).await {
        Ok(r) => reply(r),
        Err(e) => refused(e, "Reading instrument facts for a device"),
    }
}
