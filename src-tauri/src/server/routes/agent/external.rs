//! The connectors (MCP) part of the web's `blueprints/agent.py`: listing
//! them, adding, editing, testing, switching and deleting one, what each of
//! its tools may do, and its icon. The switch over all of them is written
//! through `PUT /agent/api/settings`. No answer carries a header value.
//! Signing in to one is in [`super::connector_sign_in`].

use super::connector_sign_in::Came;
use super::{answer, AgentBody, ApiCaller, Caller, TestCaller};
use crate::agent::mcp::adding::{self, off_runtime};
use crate::agent::mcp::manage;
use crate::agent::reply::Refusal;
use crate::server::envelope::not_found;
use crate::server::routes::{Access, RouteSpec};
use crate::server::silent_json::SilentJson;
use crate::state::AppState;
use axum::{
    extract::{OriginalUri, Path, State},
    http::{header, Method, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post, put, MethodRouter},
};
use serde_json::json;
use std::sync::Arc;

type Ctx = State<Arc<AppState>>;

/// The answer to a change: the connector as it is saved now.
pub(super) async fn changed(
    ctx: &Arc<AppState>,
    key: String,
    done: Result<(), Refusal>,
) -> Response {
    let now = match done {
        Ok(()) => off_runtime(ctx, move |app| manage::saved(app, &key)).await,
        Err(refused) => Err(refused),
    };
    answer(now, StatusCode::OK)
}

/// `GET /agent/api/mcp`: every connector, the modules and the switch.
pub async fn servers(State(ctx): Ctx, Caller(_): ApiCaller) -> Response {
    let listing = off_runtime(&ctx, |app| Ok(manage::listing(app))).await;
    answer(listing, StatusCode::OK)
}

/// `POST /agent/api/mcp/servers`: add a connector once it has answered (201).
pub async fn add(State(ctx): Ctx, Caller(_): ApiCaller, AgentBody(body): AgentBody) -> Response {
    let added = match adding::add(&ctx, &body).await {
        Ok(key) => off_runtime(&ctx, move |app| manage::saved(app, &key)).await,
        Err(refused) => Err(refused),
    };
    answer(added, StatusCode::CREATED)
}

/// `PUT /agent/api/mcp/servers/{key}`: edit one; it has to pass a test again.
pub async fn update(
    State(ctx): Ctx,
    Caller(_): ApiCaller,
    Path(key): Path<String>,
    AgentBody(body): AgentBody,
) -> Response {
    let wanted = key.clone();
    let done = match off_runtime(&ctx, move |app| manage::require(app, &wanted)).await {
        Ok(connector) => adding::update(&ctx, &connector, &body).await,
        Err(refused) => Err(refused),
    };
    changed(&ctx, key, done).await
}

/// `PUT /agent/api/mcp/servers/{key}/auth`: change the headers it sends.
pub async fn change_auth(
    State(ctx): Ctx,
    Caller(_): ApiCaller,
    Path(key): Path<String>,
    AgentBody(body): AgentBody,
) -> Response {
    let wanted = key.clone();
    let done = match off_runtime(&ctx, move |app| manage::require(app, &wanted)).await {
        Ok(connector) => adding::change_auth(&ctx, &connector, &body).await,
        Err(refused) => Err(refused),
    };
    changed(&ctx, key, done).await
}

/// `PATCH /agent/api/mcp/servers/{key}`: switch one on or off, or set what
/// its tools may do.
pub async fn patch(
    State(ctx): Ctx,
    Caller(_): ApiCaller,
    Path(key): Path<String>,
    AgentBody(body): AgentBody,
) -> Response {
    let patched = off_runtime(&ctx, move |app| manage::patch(app, &key, &body)).await;
    answer(patched, StatusCode::OK)
}

/// `DELETE /agent/api/mcp/servers/{key}`.
pub async fn remove(State(ctx): Ctx, Caller(_): ApiCaller, Path(key): Path<String>) -> Response {
    answer(adding::delete(&ctx, key).await, StatusCode::OK)
}

/// `POST /agent/api/mcp/test` with an optional `{"server": key}` (12 a
/// minute, the web's `agent_test` limit).
pub async fn test(State(ctx): Ctx, Caller(_): TestCaller, body: SilentJson) -> Response {
    answer(manage::test(&ctx, body.value()).await, StatusCode::OK)
}

/// `POST /agent/api/mcp/probe` with `{"url": address}`: what is there.
pub async fn probe(
    State(ctx): Ctx,
    Caller(_): TestCaller,
    Came(back): Came,
    AgentBody(body): AgentBody,
) -> Response {
    let found = adding::probe(&ctx, &body, back.ok()).await;
    answer(
        found.map(|data| json!({"status": "success", "data": data})),
        StatusCode::OK,
    )
}

/// `GET /agent/api/mcp/servers/{key}/icon`: the image a connector's server
/// sent of itself, served so that it can only ever be an image.
pub async fn icon(
    State(ctx): Ctx,
    Caller(_): ApiCaller,
    OriginalUri(uri): OriginalUri,
    Path(key): Path<String>,
) -> Response {
    match off_runtime(&ctx, move |app| Ok(manage::icon(app, &key))).await {
        Ok(Some((kind, image))) => (
            [
                (header::CONTENT_TYPE, kind),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
                (
                    header::CONTENT_SECURITY_POLICY,
                    "default-src 'none'; sandbox",
                ),
                (header::CACHE_CONTROL, "private, no-cache"),
            ],
            image,
        )
            .into_response(),
        Ok(None) => not_found(uri.path()),
        Err(refused) => answer(Err(refused), StatusCode::OK),
    }
}

const SERVER: &str = "/agent/api/mcp/servers/{key}";

pub fn table() -> Vec<RouteSpec> {
    let spec =
        |path: &'static str, method: Method, make: fn() -> MethodRouter<Arc<AppState>>| RouteSpec {
            path,
            method,
            access: Access::User,
            make,
        };
    vec![
        spec("/agent/api/mcp", Method::GET, || get(servers)),
        spec("/agent/api/mcp/test", Method::POST, || post(test)),
        spec("/agent/api/mcp/probe", Method::POST, || post(probe)),
        spec("/agent/api/mcp/servers", Method::POST, || post(add)),
        spec(SERVER, Method::PUT, || put(update)),
        spec(SERVER, Method::PATCH, || axum::routing::patch(patch)),
        spec(SERVER, Method::DELETE, || axum::routing::delete(remove)),
        spec("/agent/api/mcp/servers/{key}/auth", Method::PUT, || {
            put(change_auth)
        }),
        spec("/agent/api/mcp/servers/{key}/icon", Method::GET, || {
            get(icon)
        }),
    ]
}
