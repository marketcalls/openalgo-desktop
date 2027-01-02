//! `/agent/api/conversations/{id}/queue`: the messages sent while a
//! conversation answers and not asked yet (the web's queue routes).

use super::{answer, path_id, AgentBody, ApiCaller, Caller, MAX_REQUEST_BYTES};
use crate::agent::follow_ups as service;
use crate::server::envelope::EarlyReply;
use crate::server::routes::{Access, RouteSpec};
use crate::state::AppState;
use axum::{
    extract::{DefaultBodyLimit, OriginalUri, Path, State},
    http::{Method, StatusCode, Uri},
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
        spec("/agent/api/conversations/{id}/queue", Method::GET, || {
            get(list)
        }),
        spec("/agent/api/conversations/{id}/queue", Method::POST, || {
            post(add).layer(DefaultBodyLimit::max(MAX_REQUEST_BYTES))
        }),
        spec(
            "/agent/api/conversations/{id}/queue/{message_id}",
            Method::DELETE,
            || delete(remove),
        ),
        spec(
            "/agent/api/conversations/{id}/queue/{message_id}/steer",
            Method::POST,
            || post(steer),
        ),
        spec(
            "/agent/api/conversations/{id}/queue/{message_id}/restart",
            Method::POST,
            || post(restart),
        ),
    ]
}

fn both_ids((id, message): &(String, String), uri: &Uri) -> Result<(i64, i64), EarlyReply> {
    Ok((path_id(id, uri.path())?, path_id(message, uri.path())?))
}

/// `GET`: what waits, oldest first.
pub async fn list(
    State(ctx): Ctx,
    Caller(c): ApiCaller,
    OriginalUri(uri): OriginalUri,
    Path(id): Path<String>,
) -> Response {
    match path_id(&id, uri.path()) {
        Ok(id) => answer(service::list(&ctx, &c, id).await, StatusCode::OK),
        Err(r) => *r,
    }
}

/// `POST` `{message, follow_up, ...}`: a message (201).
pub async fn add(
    State(ctx): Ctx,
    Caller(c): ApiCaller,
    OriginalUri(uri): OriginalUri,
    Path(id): Path<String>,
    AgentBody(body): AgentBody,
) -> Response {
    match path_id(&id, uri.path()) {
        Ok(id) => answer(service::add(&ctx, &c, id, &body).await, StatusCode::CREATED),
        Err(r) => *r,
    }
}

/// `DELETE {message_id}`.
pub async fn remove(
    State(ctx): Ctx,
    Caller(c): ApiCaller,
    OriginalUri(uri): OriginalUri,
    Path(ids): Path<(String, String)>,
) -> Response {
    match both_ids(&ids, &uri) {
        Ok((id, message)) => answer(service::remove(&ctx, &c, id, message).await, StatusCode::OK),
        Err(r) => *r,
    }
}

/// `POST {message_id}/steer` `{all}`: into the running answer.
pub async fn steer(
    State(ctx): Ctx,
    Caller(c): ApiCaller,
    OriginalUri(uri): OriginalUri,
    Path(ids): Path<(String, String)>,
    AgentBody(body): AgentBody,
) -> Response {
    match both_ids(&ids, &uri) {
        Ok((id, message)) => answer(
            service::steer(&ctx, &c, id, message, &body).await,
            StatusCode::OK,
        ),
        Err(r) => *r,
    }
}

/// `POST {message_id}/restart` `{all}`: in place of the running answer.
pub async fn restart(
    State(ctx): Ctx,
    Caller(c): ApiCaller,
    OriginalUri(uri): OriginalUri,
    Path(ids): Path<(String, String)>,
    AgentBody(body): AgentBody,
) -> Response {
    match both_ids(&ids, &uri) {
        Ok((id, message)) => answer(
            service::restart(&ctx, &c, id, message, &body).await,
            StatusCode::OK,
        ),
        Err(r) => *r,
    }
}
