//! `/agent/api/bots`: the trader's bots and the built-in one, each named by
//! its id or `builtin` (the web's bot routes).

use super::{answer, AgentBody, ApiCaller, Caller, MAX_REQUEST_BYTES};
use crate::agent::bots::service;
use crate::server::routes::{Access, RouteSpec};
use crate::state::AppState;
use axum::{
    extract::{DefaultBodyLimit, Path, State},
    http::{Method, StatusCode},
    response::Response,
    routing::{delete, get, patch, post, MethodRouter},
};
use std::sync::Arc;

type Ctx = State<Arc<AppState>>;

/// `GET`: every bot, and the toolkits a bot can be given.
pub async fn list(State(ctx): Ctx, Caller(c): ApiCaller) -> Response {
    answer(service::list(&ctx, &c.user).await, StatusCode::OK)
}

/// `POST`: make a bot (201).
pub async fn create(State(ctx): Ctx, Caller(c): ApiCaller, AgentBody(body): AgentBody) -> Response {
    answer(
        service::create(&ctx, &c.user, body).await,
        StatusCode::CREATED,
    )
}

/// `PATCH {bot}`: change the fields the body names.
pub async fn update(
    State(ctx): Ctx,
    Caller(c): ApiCaller,
    Path(bot): Path<String>,
    AgentBody(body): AgentBody,
) -> Response {
    answer(
        service::update(&ctx, &c.user, &bot, body).await,
        StatusCode::OK,
    )
}

/// `GET {bot}/changes`: what was changed in the bot, and by whom.
pub async fn changes(State(ctx): Ctx, Caller(c): ApiCaller, Path(bot): Path<String>) -> Response {
    answer(service::changes(&ctx, &c.user, &bot).await, StatusCode::OK)
}

/// `DELETE {bot}`: its chats stay, with the built-in bot.
pub async fn remove(State(ctx): Ctx, Caller(c): ApiCaller, Path(bot): Path<String>) -> Response {
    answer(service::delete(&ctx, &c.user, &bot).await, StatusCode::OK)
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
        spec("/agent/api/bots", Method::GET, || get(list)),
        spec("/agent/api/bots", Method::POST, || {
            post(create).layer(DefaultBodyLimit::max(MAX_REQUEST_BYTES))
        }),
        spec("/agent/api/bots/{bot}", Method::PATCH, || {
            patch(update).layer(DefaultBodyLimit::max(MAX_REQUEST_BYTES))
        }),
        spec("/agent/api/bots/{bot}", Method::DELETE, || delete(remove)),
        spec("/agent/api/bots/{bot}/changes", Method::GET, || {
            get(changes)
        }),
    ]
}
