//! `/agent/api/channels`: the chat apps the trader talks to their bots from,
//! paired, switched and unpaired (the web's channel routes).

use super::{answer, AgentBody, ApiCaller, Caller, MAX_REQUEST_BYTES};
use crate::agent::chat_apps::pairing;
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

pub fn table() -> Vec<RouteSpec> {
    let spec =
        |path: &'static str, method: Method, make: fn() -> MethodRouter<Arc<AppState>>| RouteSpec {
            path,
            method,
            access: Access::User,
            make,
        };
    let one = "/agent/api/channels/{kind}";
    vec![
        spec("/agent/api/channels", Method::GET, || get(list)),
        spec(one, Method::POST, || post(turn_on)),
        spec(one, Method::PATCH, || {
            patch(change).layer(DefaultBodyLimit::max(MAX_REQUEST_BYTES))
        }),
        spec(one, Method::DELETE, || delete(unpair)),
        spec("/agent/api/channels/{kind}/code", Method::POST, || {
            post(make_code)
        }),
    ]
}

/// `GET`: the paired apps, and whether each app's bot can be reached.
pub async fn list(State(ctx): Ctx, Caller(c): ApiCaller) -> Response {
    answer(pairing::list(&ctx, &c.user).await, StatusCode::OK)
}

/// `POST /{kind}`: turn on the app the trader linked to OpenAlgo.
pub async fn turn_on(State(ctx): Ctx, Caller(c): ApiCaller, Path(kind): Path<String>) -> Response {
    answer(pairing::turn_on(&ctx, &c.user, &kind).await, StatusCode::OK)
}

/// `POST /{kind}/code`: a one-time code that pairs the trader's account.
pub async fn make_code(
    State(ctx): Ctx,
    Caller(c): ApiCaller,
    Path(kind): Path<String>,
) -> Response {
    answer(
        pairing::make_code(&ctx, &c.user, &kind).await,
        StatusCode::OK,
    )
}

/// `PATCH /{kind}` `{trading, enabled}`.
pub async fn change(
    State(ctx): Ctx,
    Caller(c): ApiCaller,
    Path(kind): Path<String>,
    AgentBody(body): AgentBody,
) -> Response {
    answer(
        pairing::change(&ctx, &c.user, &kind, &body).await,
        StatusCode::OK,
    )
}

/// `DELETE /{kind}`.
pub async fn unpair(State(ctx): Ctx, Caller(c): ApiCaller, Path(kind): Path<String>) -> Response {
    answer(pairing::unpair(&ctx, &c.user, &kind).await, StatusCode::OK)
}
