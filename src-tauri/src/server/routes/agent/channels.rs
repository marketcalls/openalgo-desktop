//! `/agent/api/channels`: the chat apps the trader talks to their bots from,
//! paired, switched and unpaired (the web's channel routes), and
//! `/agent/api/chat-apps`: Slack and Discord connected with the trader's own
//! bot (the web's `agent_chat_apps.py`).

use super::{answer, AgentBody, ApiCaller, Caller, TestCaller, MAX_REQUEST_BYTES};
use crate::agent::chat_apps::{connect, pairing};
use crate::server::routes::{Access, RouteSpec};
use crate::state::AppState;
use axum::{
    extract::{DefaultBodyLimit, Path, State},
    http::{Method, StatusCode},
    response::Response,
    routing::{delete, get, patch, post, put, MethodRouter},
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
    let connection = "/agent/api/chat-apps/{kind}";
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
        spec(connection, Method::PUT, || put(connect_app)),
        spec(connection, Method::PATCH, || patch(pick_channel)),
        spec(connection, Method::DELETE, || delete(disconnect)),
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

/// `PUT /agent/api/chat-apps/{kind}` `{tokens}`: check them with the app, keep
/// them and connect. Asks the app, so it is limited as the tests of a key are.
pub async fn connect_app(
    State(ctx): Ctx,
    Caller(_): TestCaller,
    Path(kind): Path<String>,
    AgentBody(body): AgentBody,
) -> Response {
    answer(connect::connect(&ctx, &kind, &body).await, StatusCode::OK)
}

/// `PATCH /agent/api/chat-apps/{kind}` `{channel_id}`.
pub async fn pick_channel(
    State(ctx): Ctx,
    Caller(_): TestCaller,
    Path(kind): Path<String>,
    AgentBody(body): AgentBody,
) -> Response {
    let picked = connect::pick_channel(&ctx, &kind, &body).await;
    answer(picked, StatusCode::OK)
}

/// `DELETE /agent/api/chat-apps/{kind}`: its tokens and the pairing go too.
pub async fn disconnect(
    State(ctx): Ctx,
    Caller(c): ApiCaller,
    Path(kind): Path<String>,
) -> Response {
    answer(
        connect::disconnect(&ctx, &c.user, &kind).await,
        StatusCode::OK,
    )
}
