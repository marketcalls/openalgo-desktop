//! The ChatGPT plan's routes (the ChatGPT part of the web's
//! `blueprints/agent.py`): its status, the sign-in, cancelling it,
//! disconnecting, and the models the plan offers.
//!
//! The server build also takes a sign-in made on another computer: an
//! import code for the signed-in trader, the program that makes the
//! sign-in, and the upload, which is public because that program has no
//! session. The one-use code is its credential.

use super::{answer, rate_limited, refused, ApiCaller, Caller, TestCaller, MAX_REQUEST_BYTES};
use crate::agent::chatgpt::service;
use crate::agent::reply::Refusal;
use crate::server::envelope::error;
use crate::server::middleware::{
    count_failure, failures_exhausted, foreign_origin, ClientIp, Deferred, Src,
};
use crate::server::ratelimit::Bucket;
use crate::server::routes::{Access, RouteSpec};
use crate::server::silent_json::SilentJson;
use crate::state::AppState;
use axum::{
    body::Body,
    extract::{DefaultBodyLimit, State},
    http::{header, HeaderMap, HeaderValue, Method, StatusCode},
    response::{IntoResponse, Response},
    routing::{delete, get, post, MethodRouter},
};
use serde_json::Value;
use std::sync::Arc;

type Ctx = State<Arc<AppState>>;

/// Where the sign-in tool sends its result.
pub const IMPORT_PATH: &str = "/agent/api/chatgpt/import";

fn no_store(mut r: Response) -> Response {
    r.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    r
}

/// `GET /agent/api/chatgpt/status`.
pub async fn status(State(ctx): Ctx, Src(source): Src, Caller(_): ApiCaller) -> Response {
    answer(
        service::status(&ctx, source.is_local()).await,
        StatusCode::OK,
    )
}

/// `POST /agent/api/chatgpt/login` with an optional `{"force": bool}`. The
/// page address it answers with is for this browser alone.
pub async fn login(
    State(ctx): Ctx,
    Src(source): Src,
    Caller(_): TestCaller,
    body: SilentJson,
) -> Response {
    match service::flag_of(body.value(), "force") {
        Ok(force) => {
            let started = service::login(&ctx, source.is_local(), force).await;
            no_store(answer(started, StatusCode::OK))
        }
        Err(r) => refused(r),
    }
}

/// `POST /agent/api/chatgpt/cancel`.
pub async fn cancel(State(ctx): Ctx, Caller(_): ApiCaller) -> Response {
    answer(service::cancel(&ctx).await, StatusCode::OK)
}

/// `DELETE /agent/api/chatgpt/session` with an optional
/// `{"forget_account": bool}`.
pub async fn sign_out(State(ctx): Ctx, Caller(_): ApiCaller, body: SilentJson) -> Response {
    match service::flag_of(body.value(), "forget_account") {
        Ok(account) => answer(service::sign_out(&ctx, account).await, StatusCode::OK),
        Err(r) => refused(r),
    }
}

/// `GET /agent/api/chatgpt/models`.
pub async fn models(State(ctx): Ctx, Caller(_): ApiCaller) -> Response {
    answer(service::models(&ctx).await, StatusCode::OK)
}

/// `POST /agent/api/chatgpt/import-code`.
pub async fn import_code(State(ctx): Ctx, Caller(_): ApiCaller) -> Response {
    no_store(answer(service::import_code(&ctx), StatusCode::OK))
}

/// `GET /agent/api/chatgpt/sign-in-tool`: the program, as a file to save.
pub async fn sign_in_tool(Caller(_): ApiCaller) -> Response {
    let headers = [
        (header::CONTENT_TYPE, "text/x-python; charset=utf-8"),
        (
            header::CONTENT_DISPOSITION,
            "attachment; filename=\"chatgpt_sign_in.py\"",
        ),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
    ];
    no_store((headers, service::SIGN_IN_TOOL).into_response())
}

/// The upload's JSON, within its size limit; the declared length is checked
/// before anything is read.
async fn upload(headers: &HeaderMap, body: Body) -> Result<Value, Refusal> {
    let too_large = || Refusal::new(413, service::UPLOAD_TOO_LARGE, None);
    headers
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok()?.parse::<usize>().ok())
        .filter(|n| *n <= service::MAX_IMPORT_BYTES)
        .ok_or_else(too_large)?;
    let bytes = axum::body::to_bytes(body, service::MAX_IMPORT_BYTES)
        .await
        .map_err(|_| too_large())?;
    Ok(serde_json::from_slice(&bytes).unwrap_or_default())
}

/// `POST /agent/api/chatgpt/import`. A right code is never refused because
/// of other callers; a wrong one counts against its caller's failures, and
/// once those are spent it is turned away as too many. A page of another
/// website is refused before anything is counted.
pub async fn import(
    State(ctx): Ctx,
    ClientIp(ip): ClientIp,
    Deferred(deferred): Deferred,
    headers: HeaderMap,
    body: Body,
) -> Response {
    if foreign_origin(&ctx, &headers) {
        return error(StatusCode::FORBIDDEN, "Request blocked.");
    }
    let sent = match upload(&headers, body).await {
        Ok(sent) => sent,
        Err(r) => return refused(r),
    };
    let kept = service::import(&ctx, &sent).await;
    if kept.as_ref().is_err_and(|r| r.status == 403) {
        if deferred || failures_exhausted(&ctx, ip, Bucket::WebhookFail) {
            return rate_limited(Bucket::WebhookFail.limit().1.as_secs());
        }
        count_failure(&ctx, ip, Bucket::WebhookFail);
    }
    no_store(answer(kept, StatusCode::OK))
}

fn spec(
    path: &'static str,
    method: Method,
    access: Access,
    make: fn() -> MethodRouter<Arc<AppState>>,
) -> RouteSpec {
    RouteSpec {
        path,
        method,
        access,
        make,
    }
}

pub fn table() -> Vec<RouteSpec> {
    let user = |path, method, make| spec(path, method, Access::User, make);
    let mut routes = vec![
        user("/agent/api/chatgpt/status", Method::GET, || get(status)),
        user("/agent/api/chatgpt/login", Method::POST, || {
            post(login).layer(DefaultBodyLimit::max(MAX_REQUEST_BYTES))
        }),
        user("/agent/api/chatgpt/cancel", Method::POST, || post(cancel)),
        user("/agent/api/chatgpt/session", Method::DELETE, || {
            delete(sign_out)
        }),
        user("/agent/api/chatgpt/models", Method::GET, || get(models)),
    ];
    // Taking a sign-in from another computer opens a public route, so only
    // the build that needs it, the one without a screen, has it.
    if crate::edition::SERVER {
        routes.extend([
            user("/agent/api/chatgpt/import-code", Method::POST, || {
                post(import_code)
            }),
            user("/agent/api/chatgpt/sign-in-tool", Method::GET, || {
                get(sign_in_tool)
            }),
            spec(IMPORT_PATH, Method::POST, Access::Public, || post(import)),
        ]);
    }
    routes
}
