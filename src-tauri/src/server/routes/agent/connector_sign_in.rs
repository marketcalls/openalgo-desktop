//! Signing in to a connector (the sign-in part of the web's
//! `blueprints/agent.py`): starting one, for a connector that is saved or is
//! being added, where it is, Connect, cancelling it, signing out, and the
//! address the browser comes back to.
//!
//! That address is public: the browser the app opens has no session here. It
//! asks nobody anything, answers every stranger with the same plain page, and
//! believes an answer only as `oauth::flow` says.

use super::external::changed;
use super::{answer, refused, AgentBody, ApiCaller, Caller, TestCaller};
use crate::agent::mcp::adding::{self, off_runtime};
use crate::agent::mcp::manage;
use crate::agent::mcp::oauth::flow::{self, Arrived, Back, CALLBACK_PATH};
use crate::agent::mcp::oauth::tokens;
use crate::agent::reply::Refusal;
use crate::server::middleware::{SessionCtx, Src};
use crate::server::origin::request_host;
use crate::server::routes::{Access, RouteSpec};
use crate::state::AppState;
use axum::{
    extract::{FromRequestParts, Path, RawQuery, State},
    http::{header, request::Parts, HeaderMap, HeaderValue, Method, StatusCode},
    response::{Html, IntoResponse, Response},
    routing::{get, post, MethodRouter},
    Extension,
};
use serde_json::{json, Value};
use std::convert::Infallible;
use std::sync::Arc;

type Ctx = State<Arc<AppState>>;

/// Where a browser opened by this request's page comes back to.
pub struct Came(pub Result<Back, Refusal>);

impl FromRequestParts<Arc<AppState>> for Came {
    type Rejection = Infallible;

    async fn from_request_parts(
        parts: &mut Parts,
        ctx: &Arc<AppState>,
    ) -> Result<Self, Self::Rejection> {
        let Src(source) = Src::from_request_parts(parts, ctx).await?;
        let host = request_host(&parts.headers);
        Ok(Came(Back::of(ctx, source.is_local(), host)))
    }
}

/// An answer that may carry the page of a sign-in, which is for this browser
/// alone.
fn status(shown: Result<Value, Refusal>) -> Response {
    let shown = shown.map(|data| json!({"status": "success", "data": data}));
    let mut response = answer(shown, StatusCode::OK);
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

/// `POST /agent/api/mcp/servers/{key}/sign-in`: sign in, or reconnect.
pub async fn start(
    State(ctx): Ctx,
    Caller(caller): TestCaller,
    Came(back): Came,
    Path(key): Path<String>,
) -> Response {
    let begun = async {
        let back = back?;
        let connector = off_runtime(&ctx, move |app| manage::require(app, &key)).await?;
        adding::sign_in(&ctx, &connector, (caller.session, back)).await
    };
    status(begun.await)
}

/// `POST /agent/api/mcp/sign-ins`: sign in to a connector being added.
pub async fn start_new(
    State(ctx): Ctx,
    Caller(caller): TestCaller,
    Came(back): Came,
    AgentBody(body): AgentBody,
) -> Response {
    match back {
        Ok(back) => status(adding::sign_in_new(&ctx, &body, (caller.session, back)).await),
        Err(r) => refused(r),
    }
}

/// `GET /agent/api/mcp/sign-ins/{flow}`.
pub async fn where_it_is(
    State(ctx): Ctx,
    Caller(caller): ApiCaller,
    Path(id): Path<String>,
) -> Response {
    let flows = ctx.agent.mcp().sign_ins();
    status(flows.status(&ctx, &caller.session, &id))
}

/// `DELETE /agent/api/mcp/sign-ins/{flow}`.
pub async fn cancel(
    State(ctx): Ctx,
    Caller(caller): ApiCaller,
    Path(id): Path<String>,
) -> Response {
    let flows = ctx.agent.mcp().sign_ins();
    status(flows.cancel(&ctx, &caller.session, &id))
}

/// `POST /agent/api/mcp/sign-ins/{flow}`: Connect, after the browser came
/// back. Answers the connector.
pub async fn finish(
    State(ctx): Ctx,
    Caller(caller): TestCaller,
    Path(id): Path<String>,
) -> Response {
    match flow::finish(&ctx, &caller.session, &id).await {
        Ok(key) => changed(&ctx, key, Ok(())).await,
        Err(r) => refused(r),
    }
}

/// `POST /agent/api/mcp/servers/{key}/sign-out`.
pub async fn sign_out(State(ctx): Ctx, Caller(_): TestCaller, Path(key): Path<String>) -> Response {
    let named = key.clone();
    let done = async {
        let connector = off_runtime(&ctx, move |app| manage::require(app, &named)).await?;
        adding::signing_in(&connector)?;
        tokens::sign_out(&ctx, &connector.spec).await
    };
    let done = done.await;
    changed(&ctx, key, done).await
}

/// `GET /agent/mcp/oauth/callback`: the browser comes back from a service.
pub async fn came_back(
    State(ctx): Ctx,
    Src(source): Src,
    Extension(SessionCtx(session)): Extension<SessionCtx>,
    headers: HeaderMap,
    RawQuery(query): RawQuery,
) -> Response {
    // A public route: the session is there only when the browser brought one,
    // and counts only while its trader is signed in.
    let session = session.filter(|s| s.user.is_some());
    let page = ctx.agent.mcp().sign_ins().arrived(
        &ctx,
        &Arrived {
            query: query.as_deref().unwrap_or_default(),
            local: source.is_local(),
            host: request_host(&headers),
            session: session.as_ref().map(|s| s.id.as_str()),
        },
    );
    let body = format!(
        "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>OpenAlgo</title></head><body><p>{}</p></body></html>",
        page.text
    );
    let plain = [
        (header::CACHE_CONTROL, "no-store"),
        (header::REFERRER_POLICY, "no-referrer"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::X_FRAME_OPTIONS, "DENY"),
        (header::CONTENT_SECURITY_POLICY, "default-src 'none'"),
    ];
    let code = StatusCode::from_u16(page.status).unwrap_or(StatusCode::BAD_REQUEST);
    (code, plain, Html(body)).into_response()
}

pub fn table() -> Vec<RouteSpec> {
    let spec = |path: &'static str,
                method: Method,
                access: Access,
                make: fn() -> MethodRouter<Arc<AppState>>| RouteSpec {
        path,
        method,
        access,
        make,
    };
    let user = |path, method, make| spec(path, method, Access::User, make);
    const FLOW: &str = "/agent/api/mcp/sign-ins/{flow}";
    vec![
        user("/agent/api/mcp/servers/{key}/sign-in", Method::POST, || {
            post(start)
        }),
        user(
            "/agent/api/mcp/servers/{key}/sign-out",
            Method::POST,
            || post(sign_out),
        ),
        user("/agent/api/mcp/sign-ins", Method::POST, || post(start_new)),
        user(FLOW, Method::GET, || get(where_it_is)),
        user(FLOW, Method::POST, || post(finish)),
        user(FLOW, Method::DELETE, || axum::routing::delete(cancel)),
        spec(CALLBACK_PATH, Method::GET, Access::Public, || {
            get(came_back)
        }),
    ]
}
