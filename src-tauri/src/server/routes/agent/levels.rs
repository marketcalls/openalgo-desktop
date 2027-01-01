//! `/agent/api/commands`: the approval level of a bot and of a chat, under
//! the web's addresses (`blueprints/agent_commands.py`, which keeps a bot's
//! commands there too). Nothing else sets a level.

use super::{answer, path_id, AgentBody, ApiCaller, Caller, MAX_REQUEST_BYTES};
use crate::agent::bots::levels::service;
use crate::server::routes::{Access, RouteSpec};
use crate::state::AppState;
use axum::{
    extract::{DefaultBodyLimit, OriginalUri, Path, State},
    http::{Method, StatusCode},
    response::Response,
    routing::{get, put, MethodRouter},
};
use std::sync::Arc;

type Ctx = State<Arc<AppState>>;

/// `GET bots/{bot}`: the bot's level, and what each one means.
pub async fn of_bot(State(ctx): Ctx, Caller(c): ApiCaller, Path(bot): Path<String>) -> Response {
    answer(service::show(&ctx, &c.user, &bot).await, StatusCode::OK)
}

/// `PUT bots/{bot}`: the level its chats follow.
pub async fn set_bot(
    State(ctx): Ctx,
    Caller(c): ApiCaller,
    Path(bot): Path<String>,
    AgentBody(body): AgentBody,
) -> Response {
    answer(
        service::set(&ctx, &c.user, &bot, &body).await,
        StatusCode::OK,
    )
}

/// `GET conversations/{id}/level`: the chat's own level, and its bot's.
pub async fn of_chat(
    State(ctx): Ctx,
    Caller(c): ApiCaller,
    OriginalUri(uri): OriginalUri,
    Path(id): Path<String>,
) -> Response {
    match path_id(&id, uri.path()) {
        Ok(id) => answer(service::show_chat(&ctx, &c.user, id).await, StatusCode::OK),
        Err(r) => *r,
    }
}

/// `PUT conversations/{id}/level`: a level of the chat's own, null to follow
/// its bot.
pub async fn set_chat(
    State(ctx): Ctx,
    Caller(c): ApiCaller,
    OriginalUri(uri): OriginalUri,
    Path(id): Path<String>,
    AgentBody(body): AgentBody,
) -> Response {
    match path_id(&id, uri.path()) {
        Ok(id) => answer(
            service::set_chat(&ctx, &c.user, id, &body).await,
            StatusCode::OK,
        ),
        Err(r) => *r,
    }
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
        spec("/agent/api/commands/bots/{bot}", Method::GET, || {
            get(of_bot)
        }),
        spec("/agent/api/commands/bots/{bot}", Method::PUT, || {
            put(set_bot).layer(DefaultBodyLimit::max(MAX_REQUEST_BYTES))
        }),
        spec(
            "/agent/api/commands/conversations/{id}/level",
            Method::GET,
            || get(of_chat),
        ),
        spec(
            "/agent/api/commands/conversations/{id}/level",
            Method::PUT,
            || put(set_chat).layer(DefaultBodyLimit::max(MAX_REQUEST_BYTES)),
        ),
    ]
}
