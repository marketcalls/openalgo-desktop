//! Desktop: the channel of a short OpenScript job's page
//! (`trading::script_jobs`): its job, its bars, its answer, and a word that it
//! is there.
//!
//! These are not for the trader's pages. They are public in the route table and
//! ask for no session, as the live runs' `host/` routes are, because the page that
//! calls them has none: the app opens it in a hidden window and hands it a secret
//! for this one job in its URL fragment, which no server and no log sees. The
//! secret is worth one job's script, history and one answer, for as long as that
//! job runs; no route here takes an order or answers anything of the account. On
//! the server build the engine is in this process and a request from a socket is
//! not answered at all (`super::reachable`).

use super::caller::JobPage;
use super::{gone, reachable, router_of};
use crate::server::envelope::{error, json_response};
use crate::server::routes::{Access, RouteSpec};
use crate::state::AppState;
use crate::trading::script_jobs::{BarsQuery, Stop};
use axum::{
    body::to_bytes,
    extract::{Query, Request, State},
    http::{Method, StatusCode},
    response::Response,
    routing::{get, post, MethodRouter},
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

type Ctx = State<Arc<AppState>>;

pub fn table() -> Vec<RouteSpec> {
    let page =
        |path: &'static str, method: Method, make: fn() -> MethodRouter<Arc<AppState>>| RouteSpec {
            path,
            method,
            access: Access::Public,
            make,
        };
    vec![
        page("/openscript/job/host/{job}/spec", Method::GET, || {
            reachable(get(spec))
        }),
        page("/openscript/job/host/{job}/bars", Method::GET, || {
            reachable(get(bars))
        }),
        page("/openscript/job/host/{job}/here", Method::POST, || {
            reachable(post(here))
        }),
        page("/openscript/job/host/{job}/result", Method::POST, || {
            reachable(post(result))
        }),
    ]
}

/// The channel as a router of its own, for the engine in this process.
pub fn page_router(ctx: Arc<AppState>) -> axum::Router {
    router_of(table(), ctx)
}

fn ok(body: Value) -> Response {
    json_response(StatusCode::OK, body)
}

pub async fn spec(State(ctx): Ctx, page: JobPage) -> Response {
    match ctx.trading.jobs.page_job(&page.job, &page.token) {
        Some(answer) => ok(answer),
        None => gone(),
    }
}

/// What the page asks bars of; without the three it is the job's own series.
#[derive(Debug, Deserialize)]
pub struct Wanted {
    symbol: Option<String>,
    exchange: Option<String>,
    interval: Option<String>,
    #[serde(default)]
    warm: u8,
}

pub async fn bars(State(ctx): Ctx, page: JobPage, Query(wanted): Query<Wanted>) -> Response {
    let query = BarsQuery {
        symbol: wanted.symbol,
        exchange: wanted.exchange,
        interval: wanted.interval,
        warm: wanted.warm == 1,
    };
    let jobs = &ctx.trading.jobs;
    match jobs.page_bars(&ctx, &page.job, &page.token, query).await {
        None => gone(),
        Some(Ok(answer)) => ok(answer),
        Some(Err(why)) => error(StatusCode::BAD_GATEWAY, why),
    }
}

pub async fn here(State(ctx): Ctx, page: JobPage) -> Response {
    if ctx.trading.jobs.page_here(&page.job, &page.token) {
        ok(json!({"status": "success"}))
    } else {
        gone()
    }
}

/// What a page or its host says at the end: the kind's own answer, or a word for
/// why there is none.
#[derive(Debug, Deserialize)]
struct Said {
    answer: Option<Value>,
    stopped: Option<String>,
}

fn read(body: &[u8]) -> Result<Value, Stop> {
    let said: Said = serde_json::from_slice(body).map_err(|e| {
        tracing::error!("A script job's answer could not be read: {}", e);
        Stop::Failed
    })?;
    match (said.answer, said.stopped.as_deref()) {
        (Some(answer), None) => Ok(answer),
        (_, Some("memory")) => Err(Stop::OutOfMemory),
        _ => Err(Stop::Failed),
    }
}

/// The body is read here and not by an extractor, so that no more of it is ever
/// held than this job's own answer may have.
pub async fn result(State(ctx): Ctx, page: JobPage, request: Request) -> Response {
    let answer = match to_bytes(request.into_body(), page.limit).await {
        Ok(body) => read(&body),
        Err(_) => Err(Stop::TooLarge),
    };
    if ctx.trading.jobs.page_answer(&page.job, &page.token, answer) {
        ok(json!({"status": "success"}))
    } else {
        gone()
    }
}
