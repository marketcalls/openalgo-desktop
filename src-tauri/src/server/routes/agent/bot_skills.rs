//! `/agent/api/bots/{bot}/skills`: the skills a bot learned, as the trader
//! reads, switches, deletes and restores them (the web's routes).

use super::{answer, path_id, AgentBody, ApiCaller, Caller, MAX_REQUEST_BYTES};
use crate::agent::bots::learned_skills::service;
use crate::server::routes::{Access, RouteSpec};
use crate::state::AppState;
use axum::{
    extract::{DefaultBodyLimit, OriginalUri, Path, State},
    http::{Method, StatusCode},
    response::Response,
    routing::{delete, get, patch, post, MethodRouter},
};
use std::sync::Arc;

type Ctx = State<Arc<AppState>>;

/// `GET`: every skill the bot learned.
pub async fn show(State(ctx): Ctx, Caller(c): ApiCaller, Path(bot): Path<String>) -> Response {
    answer(service::show(&ctx, &c.user, &bot).await, StatusCode::OK)
}

/// `PATCH {name}`: turn one on or off.
pub async fn switch(
    State(ctx): Ctx,
    Caller(c): ApiCaller,
    Path((bot, name)): Path<(String, String)>,
    AgentBody(body): AgentBody,
) -> Response {
    answer(
        service::switch(&ctx, &c.user, &bot, name, body).await,
        StatusCode::OK,
    )
}

/// `DELETE {name}`, at the revision the trader saw.
pub async fn remove(
    State(ctx): Ctx,
    Caller(c): ApiCaller,
    Path((bot, name)): Path<(String, String)>,
    AgentBody(body): AgentBody,
) -> Response {
    answer(
        service::remove(&ctx, &c.user, &bot, name, body).await,
        StatusCode::OK,
    )
}

/// `GET changes`: who changed which skill, and when.
pub async fn changes(State(ctx): Ctx, Caller(c): ApiCaller, Path(bot): Path<String>) -> Response {
    answer(service::changes(&ctx, &c.user, &bot).await, StatusCode::OK)
}

/// `POST changes/{change}/undo`: the skill as it was before the bot's latest
/// change.
pub async fn undo(
    State(ctx): Ctx,
    Caller(c): ApiCaller,
    OriginalUri(uri): OriginalUri,
    Path((bot, change)): Path<(String, String)>,
) -> Response {
    let change = match path_id(&change, uri.path()) {
        Ok(id) => id,
        Err(reply) => return *reply,
    };
    answer(
        service::undo(&ctx, &c.user, &bot, change).await,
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
        spec("/agent/api/bots/{bot}/skills", Method::GET, || get(show)),
        spec("/agent/api/bots/{bot}/skills/{name}", Method::PATCH, || {
            patch(switch).layer(DefaultBodyLimit::max(MAX_REQUEST_BYTES))
        }),
        spec(
            "/agent/api/bots/{bot}/skills/{name}",
            Method::DELETE,
            || delete(remove).layer(DefaultBodyLimit::max(MAX_REQUEST_BYTES)),
        ),
        spec("/agent/api/bots/{bot}/skills/changes", Method::GET, || {
            get(changes)
        }),
        spec(
            "/agent/api/bots/{bot}/skills/changes/{change}/undo",
            Method::POST,
            || post(undo),
        ),
    ]
}
