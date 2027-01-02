//! `/agent/api/conversations/{id}/compact` and `/fresh-start`: a long chat
//! goes on from a summary of its earlier turns, or from a line above which
//! the model reads nothing (the web's routes of the same names).

use super::{answer, path_id, AgentBody, ApiCaller, Caller};
use crate::agent::long_chats as service;
use crate::server::routes::{Access, RouteSpec};
use crate::state::AppState;
use axum::{
    extract::{OriginalUri, Path, State},
    http::{Method, StatusCode},
    response::Response,
    routing::{post, MethodRouter},
};
use std::sync::Arc;

type Ctx = State<Arc<AppState>>;

pub fn table() -> Vec<RouteSpec> {
    let spec = |path: &'static str, make: fn() -> MethodRouter<Arc<AppState>>| RouteSpec {
        path,
        method: Method::POST,
        access: Access::User,
        make,
    };
    vec![
        spec("/agent/api/conversations/{id}/compact", || post(compact)),
        spec("/agent/api/conversations/{id}/fresh-start", || {
            post(start_fresh)
        }),
        spec("/agent/api/conversations/{id}/fresh-start/undo", || {
            post(undo_fresh_start)
        }),
    ]
}

/// `POST compact` `{model_id}`: summarise the earlier turns now.
pub async fn compact(
    State(ctx): Ctx,
    Caller(c): ApiCaller,
    OriginalUri(uri): OriginalUri,
    Path(id): Path<String>,
    AgentBody(body): AgentBody,
) -> Response {
    match path_id(&id, uri.path()) {
        Ok(id) => answer(service::compact(&ctx, &c, id, &body).await, StatusCode::OK),
        Err(r) => *r,
    }
}

/// `POST fresh-start`: draw the line.
pub async fn start_fresh(
    State(ctx): Ctx,
    Caller(c): ApiCaller,
    OriginalUri(uri): OriginalUri,
    Path(id): Path<String>,
) -> Response {
    match path_id(&id, uri.path()) {
        Ok(id) => answer(service::start_fresh(&ctx, &c, id).await, StatusCode::OK),
        Err(r) => *r,
    }
}

/// `POST fresh-start/undo` `{message_id}`: take it back.
pub async fn undo_fresh_start(
    State(ctx): Ctx,
    Caller(c): ApiCaller,
    OriginalUri(uri): OriginalUri,
    Path(id): Path<String>,
    AgentBody(body): AgentBody,
) -> Response {
    match path_id(&id, uri.path()) {
        Ok(id) => answer(
            service::undo_fresh_start(&ctx, &c, id, &body).await,
            StatusCode::OK,
        ),
        Err(r) => *r,
    }
}
