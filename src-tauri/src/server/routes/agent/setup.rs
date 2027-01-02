//! `/agent/api/conversations/{id}/setup`: what a new bot proposes to be, and
//! the trader's answer to each part of it (the desktop's own: the web's bot
//! writes its profile itself). Nothing else saves a proposal.

use super::{answer, path_id, AgentBody, ApiCaller, Caller, MAX_REQUEST_BYTES};
use crate::agent::bots::setup::service;
use crate::server::routes::{Access, RouteSpec};
use crate::state::AppState;
use axum::{
    extract::{DefaultBodyLimit, OriginalUri, Path, State},
    http::{Method, StatusCode},
    response::Response,
    routing::{get, post, MethodRouter},
};
use std::sync::Arc;

type Ctx = State<Arc<AppState>>;

/// `GET`: the chat's newest proposal, and what was answered of it.
pub async fn newest(
    State(ctx): Ctx,
    Caller(c): ApiCaller,
    OriginalUri(uri): OriginalUri,
    Path(id): Path<String>,
) -> Response {
    match path_id(&id, uri.path()) {
        Ok(id) => answer(service::newest(&ctx, &c.user, id).await, StatusCode::OK),
        Err(r) => *r,
    }
}

/// `POST` `{"proposal", "part", "action": "save" | "leave", "value"}`: save one
/// part as it stands on the card, or leave it out.
pub async fn decide(
    State(ctx): Ctx,
    Caller(c): ApiCaller,
    OriginalUri(uri): OriginalUri,
    Path(id): Path<String>,
    AgentBody(body): AgentBody,
) -> Response {
    match path_id(&id, uri.path()) {
        Ok(id) => answer(
            service::answer(&ctx, &c.user, id, &body).await,
            StatusCode::OK,
        ),
        Err(r) => *r,
    }
}

pub fn table() -> Vec<RouteSpec> {
    const PATH: &str = "/agent/api/conversations/{id}/setup";
    let spec = |method: Method, make: fn() -> MethodRouter<Arc<AppState>>| RouteSpec {
        path: PATH,
        method,
        access: Access::User,
        make,
    };
    vec![
        spec(Method::GET, || get(newest)),
        spec(Method::POST, || {
            post(decide).layer(DefaultBodyLimit::max(MAX_REQUEST_BYTES))
        }),
    ]
}
