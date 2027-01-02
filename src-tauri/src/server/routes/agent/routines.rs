//! `/agent/api/routines` and a bot's own: the Automations page (the web's
//! automation routes).

use super::{answer, path_id, AgentBody, ApiCaller, Caller, StreamCaller, MAX_REQUEST_BYTES};
use crate::agent::routines::service;
use crate::server::routes::{Access, RouteSpec};
use crate::state::AppState;
use axum::{
    extract::{DefaultBodyLimit, OriginalUri, Path, Query, State},
    http::{Method, StatusCode},
    response::Response,
    routing::{delete, get, patch, post, put, MethodRouter},
};
use std::collections::HashMap;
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
        spec("/agent/api/bots/{bot}/routines", Method::GET, || get(list)),
        spec("/agent/api/bots/{bot}/routines", Method::POST, || {
            post(create).layer(DefaultBodyLimit::max(MAX_REQUEST_BYTES))
        }),
        spec(
            "/agent/api/bots/{bot}/routines/calendar",
            Method::GET,
            || get(calendar),
        ),
        spec("/agent/api/bots/{bot}/automations", Method::GET, || {
            get(switches)
        }),
        spec("/agent/api/bots/{bot}/automations", Method::PATCH, || {
            patch(switch_bot).layer(DefaultBodyLimit::max(MAX_REQUEST_BYTES))
        }),
        spec("/agent/api/automations/pause", Method::GET, || {
            get(read_pause)
        }),
        spec("/agent/api/automations/pause", Method::PUT, || {
            put(pause_all).layer(DefaultBodyLimit::max(MAX_REQUEST_BYTES))
        }),
        spec("/agent/api/routines/preview", Method::POST, || {
            post(preview).layer(DefaultBodyLimit::max(MAX_REQUEST_BYTES))
        }),
        spec("/agent/api/routines/texts", Method::POST, || {
            post(texts).layer(DefaultBodyLimit::max(MAX_REQUEST_BYTES))
        }),
        spec("/agent/api/routines/{id}", Method::PATCH, || {
            patch(update).layer(DefaultBodyLimit::max(MAX_REQUEST_BYTES))
        }),
        spec("/agent/api/routines/{id}", Method::DELETE, || {
            delete(remove)
        }),
        spec("/agent/api/routines/{id}/undo", Method::POST, || post(undo)),
        spec("/agent/api/routines/{id}/address", Method::POST, || {
            post(replace_address)
        }),
        spec("/agent/api/routines/{id}/run", Method::POST, || {
            post(run_now)
        }),
        spec("/agent/api/routines/{id}/runs", Method::GET, || get(runs)),
    ]
}

/// `GET bots/{bot}/routines`: a bot's automations, or every bot's for `all`.
pub async fn list(State(ctx): Ctx, Caller(c): ApiCaller, Path(bot): Path<String>) -> Response {
    answer(service::list(&ctx, &c.user, &bot).await, StatusCode::OK)
}

/// `POST bots/{bot}/routines` (201).
pub async fn create(
    State(ctx): Ctx,
    Caller(c): ApiCaller,
    Path(bot): Path<String>,
    AgentBody(body): AgentBody,
) -> Response {
    let made = service::create(&ctx, &c.user, &bot, body).await;
    answer(made, StatusCode::CREATED)
}

/// `GET bots/{bot}/routines/calendar?start=YYYY-MM-DD&days=7`.
pub async fn calendar(
    State(ctx): Ctx,
    Caller(c): ApiCaller,
    Path(bot): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let asked = |name: &str| q.get(name).map(String::as_str);
    let days = service::calendar(&ctx, &c.user, &bot, asked("start"), asked("days"));
    answer(days.await, StatusCode::OK)
}

/// `GET bots/{bot}/automations`: Pause all, and "Automations on".
pub async fn switches(State(ctx): Ctx, Caller(c): ApiCaller, Path(bot): Path<String>) -> Response {
    let read = service::read_switches(&ctx, &c.user, &bot).await;
    answer(read, StatusCode::OK)
}

/// `PATCH bots/{bot}/automations` `{on}`.
pub async fn switch_bot(
    State(ctx): Ctx,
    Caller(c): ApiCaller,
    Path(bot): Path<String>,
    AgentBody(body): AgentBody,
) -> Response {
    let switched = service::switch_bot(&ctx, &c.user, &bot, &body).await;
    answer(switched, StatusCode::OK)
}

/// `GET automations/pause`.
pub async fn read_pause(State(ctx): Ctx, Caller(_): ApiCaller) -> Response {
    answer(service::read_pause(&ctx).await, StatusCode::OK)
}

/// `PUT automations/pause` `{paused}`.
pub async fn pause_all(
    State(ctx): Ctx,
    Caller(_): ApiCaller,
    AgentBody(body): AgentBody,
) -> Response {
    answer(service::pause_all(&ctx, &body).await, StatusCode::OK)
}

/// `POST routines/preview` `{schedule}`.
pub async fn preview(
    State(ctx): Ctx,
    Caller(_): ApiCaller,
    AgentBody(body): AgentBody,
) -> Response {
    answer(service::preview(&ctx, body).await, StatusCode::OK)
}

/// `POST routines/texts` `{id, name, task}`.
pub async fn texts(State(ctx): Ctx, Caller(c): ApiCaller, AgentBody(body): AgentBody) -> Response {
    let read = service::read_texts(&ctx, &c.user, body).await;
    answer(read, StatusCode::OK)
}

/// `PATCH routines/{id}`.
pub async fn update(
    State(ctx): Ctx,
    Caller(c): ApiCaller,
    OriginalUri(uri): OriginalUri,
    Path(id): Path<String>,
    AgentBody(body): AgentBody,
) -> Response {
    match path_id(&id, uri.path()) {
        Ok(id) => answer(
            service::update(&ctx, &c.user, id, body).await,
            StatusCode::OK,
        ),
        Err(r) => *r,
    }
}

/// `DELETE routines/{id}`.
pub async fn remove(
    State(ctx): Ctx,
    Caller(c): ApiCaller,
    OriginalUri(uri): OriginalUri,
    Path(id): Path<String>,
) -> Response {
    match path_id(&id, uri.path()) {
        Ok(id) => answer(service::delete(&ctx, &c.user, id).await, StatusCode::OK),
        Err(r) => *r,
    }
}

/// `POST routines/{id}/undo`.
pub async fn undo(
    State(ctx): Ctx,
    Caller(c): ApiCaller,
    OriginalUri(uri): OriginalUri,
    Path(id): Path<String>,
) -> Response {
    match path_id(&id, uri.path()) {
        Ok(id) => answer(service::undo(&ctx, &c.user, id).await, StatusCode::OK),
        Err(r) => *r,
    }
}

/// `POST routines/{id}/address`: another webhook address, shown this once.
pub async fn replace_address(
    State(ctx): Ctx,
    Caller(c): ApiCaller,
    OriginalUri(uri): OriginalUri,
    Path(id): Path<String>,
) -> Response {
    let id = match path_id(&id, uri.path()) {
        Ok(id) => id,
        Err(r) => return *r,
    };
    let replaced = service::replace_address(&ctx, &c.user, id).await;
    answer(replaced, StatusCode::OK)
}

/// `POST routines/{id}/run`: a run now. It counts as an answer that is
/// asked for.
pub async fn run_now(
    State(ctx): Ctx,
    Caller(c): StreamCaller,
    OriginalUri(uri): OriginalUri,
    Path(id): Path<String>,
) -> Response {
    match path_id(&id, uri.path()) {
        Ok(id) => answer(service::run_now(&ctx, &c.user, id).await, StatusCode::OK),
        Err(r) => *r,
    }
}

/// `GET routines/{id}/runs`: the newest first.
pub async fn runs(
    State(ctx): Ctx,
    Caller(c): ApiCaller,
    OriginalUri(uri): OriginalUri,
    Path(id): Path<String>,
) -> Response {
    match path_id(&id, uri.path()) {
        Ok(id) => answer(service::history(&ctx, &c.user, id).await, StatusCode::OK),
        Err(r) => *r,
    }
}
