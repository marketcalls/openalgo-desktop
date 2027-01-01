//! The prices and orders a bot watches: its watches, listed, cancelled,
//! changed and paused (the web's watch routes).

use super::{answer, path_id, AgentBody, ApiCaller, Caller, MAX_REQUEST_BYTES};
use crate::agent::watches::page;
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
    let one = "/agent/api/conversations/{id}/watches/{row}";
    vec![
        spec("/agent/api/conversations/{id}/watches", Method::GET, || {
            get(list)
        }),
        spec(one, Method::DELETE, || delete(cancel)),
        spec(one, Method::PATCH, || {
            patch(change).layer(DefaultBodyLimit::max(MAX_REQUEST_BYTES))
        }),
        spec("/agent/api/bots/{bot}/watches", Method::GET, || get(of_bot)),
        spec("/agent/api/watches/{row}", Method::PATCH, || {
            patch(pause).layer(DefaultBodyLimit::max(MAX_REQUEST_BYTES))
        }),
    ]
}

/// `GET`: the chat's watches that are on, and the ones that expired.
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

/// `DELETE /{row}`: stop one, or clear one that expired.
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

/// `GET /bots/{bot}/watches`: a bot's, or every bot's with `all`.
pub async fn of_bot(State(ctx): Ctx, Caller(c): ApiCaller, Path(bot): Path<String>) -> Response {
    answer(page::of_bot(&ctx, &c.user, &bot).await, StatusCode::OK)
}

/// `PATCH /watches/{row}` `{paused}`.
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
