//! When a bot comes back to a chat: its check-backs, listed, cancelled,
//! changed and paused (the web's check-back routes).

use super::{answer, path_id, AgentBody, ApiCaller, Caller, MAX_REQUEST_BYTES};
use crate::agent::check_backs::page;
use crate::server::routes::{Access, RouteSpec};
use crate::state::AppState;
use axum::{
    extract::{DefaultBodyLimit, OriginalUri, Path, State},
    http::{Method, StatusCode},
    response::Response,
    routing::{delete, get, patch, MethodRouter},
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
    let of_chat = "/agent/api/conversations/{id}/check-backs";
    let one = "/agent/api/conversations/{id}/check-backs/{row}";
    vec![
        spec(of_chat, Method::GET, || get(list)),
        spec(one, Method::DELETE, || delete(cancel)),
        spec(one, Method::PATCH, || {
            patch(change).layer(DefaultBodyLimit::max(MAX_REQUEST_BYTES))
        }),
        spec("/agent/api/bots/{bot}/check-backs", Method::GET, || {
            get(of_bot)
        }),
        spec("/agent/api/check-backs/{row}", Method::PATCH, || {
            patch(pause).layer(DefaultBodyLimit::max(MAX_REQUEST_BYTES))
        }),
        spec("/agent/api/routines/send-to", Method::GET, || get(channels)),
    ]
}

/// `GET`: the chat's check-backs to come, and the ones that failed.
pub async fn list(
    State(ctx): Ctx,
    Caller(c): ApiCaller,
    OriginalUri(uri): OriginalUri,
    Path(id): Path<String>,
) -> Response {
    match path_id(&id, uri.path()) {
        Ok(chat) => answer(page::of_chat(&ctx, &c.user, chat).await, StatusCode::OK),
        Err(r) => *r,
    }
}

/// `DELETE /{row}`: cancel one, or clear one that failed.
pub async fn cancel(
    State(ctx): Ctx,
    Caller(c): ApiCaller,
    OriginalUri(uri): OriginalUri,
    Path((id, row)): Path<(String, String)>,
) -> Response {
    let path = uri.path();
    match (path_id(&id, path), path_id(&row, path)) {
        (Ok(chat), Ok(row)) => answer(page::cancel(&ctx, &c.user, chat, row).await, StatusCode::OK),
        (Err(r), _) | (_, Err(r)) => *r,
    }
}

/// `PATCH /{row}` `{send_to}`: where its answer also goes.
pub async fn change(
    State(ctx): Ctx,
    Caller(c): ApiCaller,
    OriginalUri(uri): OriginalUri,
    Path((id, row)): Path<(String, String)>,
    AgentBody(body): AgentBody,
) -> Response {
    let path = uri.path();
    match (path_id(&id, path), path_id(&row, path)) {
        (Ok(chat), Ok(row)) => answer(
            page::change_send_to(&ctx, &c.user, chat, row, &body).await,
            StatusCode::OK,
        ),
        (Err(r), _) | (_, Err(r)) => *r,
    }
}

/// `GET /bots/{bot}/check-backs`: a bot's, or every bot's with `all`.
pub async fn of_bot(State(ctx): Ctx, Caller(c): ApiCaller, Path(bot): Path<String>) -> Response {
    answer(page::of_bot(&ctx, &c.user, &bot).await, StatusCode::OK)
}

/// `PATCH /check-backs/{row}` `{paused}`.
pub async fn pause(
    State(ctx): Ctx,
    Caller(c): ApiCaller,
    OriginalUri(uri): OriginalUri,
    Path(row): Path<String>,
    AgentBody(body): AgentBody,
) -> Response {
    match path_id(&row, uri.path()) {
        Ok(row) => answer(
            page::set_paused(&ctx, &c.user, row, &body).await,
            StatusCode::OK,
        ),
        Err(r) => *r,
    }
}

/// `GET /routines/send-to`: the alert channels that are set up.
pub async fn channels(State(ctx): Ctx, Caller(_): ApiCaller) -> Response {
    answer(page::channels(&ctx).await, StatusCode::OK)
}
