//! `/agent/api/inbox`: what waits on the trader (the web's Inbox routes).

use super::{answer, path_id, AgentBody, ApiCaller, Caller, MAX_REQUEST_BYTES};
use crate::agent::inbox::answering as service;
use crate::server::routes::{Access, RouteSpec};
use crate::state::AppState;
use axum::{
    extract::{DefaultBodyLimit, OriginalUri, Path, State},
    http::{Method, StatusCode},
    response::Response,
    routing::{delete, get, post, MethodRouter},
};
use std::sync::Arc;

type Ctx = State<Arc<AppState>>;

pub fn table() -> Vec<RouteSpec> {
    let spec =
        |path: &'static str, method: Method, make: fn() -> MethodRouter<Arc<AppState>>| RouteSpec {
            path,
            method,
            access: Access::User,
            make,
        };
    vec![
        spec("/agent/api/inbox", Method::GET, || get(list)),
        spec("/agent/api/inbox/{id}/answer", Method::POST, || {
            post(give).layer(DefaultBodyLimit::max(MAX_REQUEST_BYTES))
        }),
        spec("/agent/api/inbox/{id}", Method::DELETE, || delete(dismiss)),
    ]
}

/// `GET`: what waits, newest first, and how many items that is.
pub async fn list(State(ctx): Ctx, Caller(c): ApiCaller) -> Response {
    answer(service::list(&ctx, &c).await, StatusCode::OK)
}

/// `POST /{id}/answer` `{decision, note}` or `{text, trading_enabled}`.
pub async fn give(
    State(ctx): Ctx,
    Caller(c): ApiCaller,
    OriginalUri(uri): OriginalUri,
    Path(id): Path<String>,
    AgentBody(body): AgentBody,
) -> Response {
    match path_id(&id, uri.path()) {
        Ok(id) => answer(service::answer(&ctx, &c, id, &body).await, StatusCode::OK),
        Err(r) => *r,
    }
}

/// `DELETE /{id}`: dismiss an item that asks no decision on a call.
pub async fn dismiss(
    State(ctx): Ctx,
    Caller(c): ApiCaller,
    OriginalUri(uri): OriginalUri,
    Path(id): Path<String>,
) -> Response {
    match path_id(&id, uri.path()) {
        Ok(id) => answer(service::dismiss(&ctx, &c, id).await, StatusCode::OK),
        Err(r) => *r,
    }
}
