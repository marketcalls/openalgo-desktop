//! `/agent/api/engines`: the AI engines of Agent settings (the web's routes of
//! the same names, less what OpenAlgo Desktop does not do for the trader:
//! install an engine, sign it in or out, keep a key of one). What names or
//! starts a program is for this computer alone, which `page` decides from
//! where the request came.

use super::{answer, AgentBody, ApiCaller, Caller, TestCaller};
use crate::agent::engines::page;
use crate::server::middleware::Src;
use crate::server::routes::{Access, RouteSpec};
use crate::state::AppState;
use axum::{
    extract::{Path, State},
    http::{Method, StatusCode},
    response::Response,
    routing::{get, post, put, MethodRouter},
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
        spec("/agent/api/engines", Method::GET, || get(list)),
        spec("/agent/api/engines/refresh", Method::POST, || {
            post(check_again)
        }),
        spec("/agent/api/engines/{kind}", Method::PUT, || put(change)),
        spec("/agent/api/engines/{kind}/test", Method::POST, || {
            post(test)
        }),
        spec("/agent/api/engines/{kind}/set-up", Method::POST, || {
            post(set_up)
        }),
        spec("/agent/api/engines/{kind}/models", Method::POST, || {
            post(add_model)
        }),
    ]
}

/// `GET /agent/api/engines`.
pub async fn list(State(ctx): Ctx, Src(source): Src, Caller(_): ApiCaller) -> Response {
    answer(page::list(&ctx, source.is_local()).await, StatusCode::OK)
}

/// `POST /agent/api/engines/refresh` (202).
pub async fn check_again(State(ctx): Ctx, Caller(_): ApiCaller) -> Response {
    answer(page::check_again(&ctx).await, StatusCode::ACCEPTED)
}

/// `PUT /agent/api/engines/<kind>` with `{enabled}` or `{cli_path}`.
pub async fn change(
    State(ctx): Ctx,
    Src(source): Src,
    Caller(_): ApiCaller,
    Path(kind): Path<String>,
    AgentBody(body): AgentBody,
) -> Response {
    let changed = page::change(&ctx, source.is_local(), &kind, &body).await;
    answer(changed, StatusCode::OK)
}

/// `POST /agent/api/engines/<kind>/test` with `{model?}`.
pub async fn test(
    State(ctx): Ctx,
    Src(source): Src,
    Caller(c): TestCaller,
    Path(kind): Path<String>,
    AgentBody(body): AgentBody,
) -> Response {
    let tested = page::test(&ctx, source.is_local(), &c, &kind, &body).await;
    answer(tested, StatusCode::OK)
}

/// `POST /agent/api/engines/<kind>/set-up` (202) with `{step, test}`.
pub async fn set_up(
    State(ctx): Ctx,
    Src(source): Src,
    Caller(c): TestCaller,
    Path(kind): Path<String>,
    AgentBody(body): AgentBody,
) -> Response {
    let begun = page::set_up(&ctx, source.is_local(), &c, &kind, &body).await;
    answer(begun, StatusCode::ACCEPTED)
}

/// `POST /agent/api/engines/<kind>/models` (201) with `{model}`.
pub async fn add_model(
    State(ctx): Ctx,
    Caller(_): ApiCaller,
    Path(kind): Path<String>,
    AgentBody(body): AgentBody,
) -> Response {
    answer(
        page::add_model(&ctx, &kind, &body).await,
        StatusCode::CREATED,
    )
}
