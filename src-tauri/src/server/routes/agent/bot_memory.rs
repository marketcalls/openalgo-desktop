//! `/agent/api/bots/{bot}/memory`: what a bot keeps across chats, read and
//! changed by the trader (the web's memory routes).

use super::{answer, path_id, AgentBody, ApiCaller, Caller, MAX_REQUEST_BYTES};
use crate::agent::bots::memory::service;
use crate::server::routes::{Access, RouteSpec};
use crate::state::AppState;
use axum::{
    extract::{DefaultBodyLimit, OriginalUri, Path, State},
    http::{Method, StatusCode},
    response::Response,
    routing::{delete, get, post, put, MethodRouter},
};
use std::sync::Arc;

type Ctx = State<Arc<AppState>>;

/// `GET`: the notes, how full they are, and what was forgotten.
pub async fn show(State(ctx): Ctx, Caller(c): ApiCaller, Path(bot): Path<String>) -> Response {
    answer(service::show(&ctx, &c.user, &bot).await, StatusCode::OK)
}

/// `PUT`: the trader's own text in place of the notes.
pub async fn edit(
    State(ctx): Ctx,
    Caller(c): ApiCaller,
    Path(bot): Path<String>,
    AgentBody(body): AgentBody,
) -> Response {
    answer(
        service::edit(&ctx, &c.user, &bot, body).await,
        StatusCode::OK,
    )
}

/// `GET changes`: who changed the memory, when and what.
pub async fn changes(State(ctx): Ctx, Caller(c): ApiCaller, Path(bot): Path<String>) -> Response {
    answer(service::changes(&ctx, &c.user, &bot).await, StatusCode::OK)
}

/// `DELETE changes`: the list of changes goes, the memory stays.
pub async fn clear_changes(
    State(ctx): Ctx,
    Caller(c): ApiCaller,
    Path(bot): Path<String>,
) -> Response {
    answer(
        service::clear_changes(&ctx, &c.user, &bot).await,
        StatusCode::OK,
    )
}

/// `POST changes/{change}/undo`: the memory as it was before its latest
/// change.
pub async fn undo(
    State(ctx): Ctx,
    Caller(c): ApiCaller,
    OriginalUri(uri): OriginalUri,
    Path((bot, change)): Path<(String, String)>,
    AgentBody(body): AgentBody,
) -> Response {
    let change = match path_id(&change, uri.path()) {
        Ok(id) => id,
        Err(reply) => return *reply,
    };
    answer(
        service::undo(&ctx, &c.user, &bot, change, body).await,
        StatusCode::OK,
    )
}

pub fn table() -> Vec<RouteSpec> {
    let spec =
        |path: &'static str, method: Method, make: fn() -> MethodRouter<Arc<AppState>>| RouteSpec {
            path,
            method,
            access: Access::User,
            make,
        };
    vec![
        spec("/agent/api/bots/{bot}/memory", Method::GET, || get(show)),
        spec("/agent/api/bots/{bot}/memory", Method::PUT, || {
            put(edit).layer(DefaultBodyLimit::max(MAX_REQUEST_BYTES))
        }),
        spec("/agent/api/bots/{bot}/memory/changes", Method::GET, || {
            get(changes)
        }),
        spec(
            "/agent/api/bots/{bot}/memory/changes",
            Method::DELETE,
            || delete(clear_changes),
        ),
        spec(
            "/agent/api/bots/{bot}/memory/changes/{change}/undo",
            Method::POST,
            || post(undo).layer(DefaultBodyLimit::max(MAX_REQUEST_BYTES)),
        ),
    ]
}
