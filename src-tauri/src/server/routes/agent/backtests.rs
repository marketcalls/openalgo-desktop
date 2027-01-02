//! The kept backtests, for the trader who ran them (the web's
//! `blueprints/agent_backtests.py`).
//!
//! `GET /agent/api/backtests/{run}` is what the run's own page draws
//! (`/agent/backtests/{run}`), and `GET /agent/api/backtests/{run}/trades` its
//! trades as CSV. The web serves a made HTML page with scripts of its own; here
//! the page is the app's, and a run is data.
//!
//! - Only the run's owner gets it: it is looked up under the signed-in trader's
//!   own folder, and somebody else's answers as a missing one.
//! - No path is made of the request: the id has to be one the store makes and the
//!   file is one of two fixed names (`agent::backtest::store::read`).
//! - No other site may embed either, and nothing keeps a copy.

use super::{refused, BacktestCaller};
use crate::agent::backtest::store;
use crate::agent::reply::Refusal;
use crate::server::routes::{Access, RouteSpec};
use crate::state::AppState;
use axum::{
    body::Body,
    extract::{Path, State},
    http::{header, HeaderName, HeaderValue, Method},
    response::Response,
    routing::{get, MethodRouter},
};
use std::sync::Arc;

const NOT_FOUND: &str = "That backtest is not one of yours.";

static ALWAYS: [(HeaderName, &str); 4] = [
    (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
    (
        header::CONTENT_SECURITY_POLICY,
        "default-src 'none'; sandbox",
    ),
    (
        HeaderName::from_static("cross-origin-resource-policy"),
        "same-origin",
    ),
    (header::CACHE_CONTROL, "private, no-store"),
];

pub fn table() -> Vec<RouteSpec> {
    let read = |path: &'static str, make: fn() -> MethodRouter<Arc<AppState>>| RouteSpec {
        path,
        method: Method::GET,
        access: Access::User,
        make,
    };
    vec![
        read("/agent/api/backtests/{run}", || get(result)),
        read("/agent/api/backtests/{run}/trades", || get(trades)),
    ]
}

async fn result(
    State(ctx): State<Arc<AppState>>,
    super::Caller(caller): BacktestCaller,
    Path(run): Path<String>,
) -> Response {
    send(&ctx, caller.user, run, store::RESULT, "application/json").await
}

async fn trades(
    State(ctx): State<Arc<AppState>>,
    super::Caller(caller): BacktestCaller,
    Path(run): Path<String>,
) -> Response {
    let name = format!("attachment; filename=\"backtest-{}-trades.csv\"", run);
    let mut response = send(&ctx, caller.user, run, store::TRADES, "text/csv").await;
    if let (true, Ok(name)) = (response.status().is_success(), name.parse()) {
        let headers = response.headers_mut();
        headers.insert(header::CONTENT_DISPOSITION, name);
    }
    response
}

async fn send(
    ctx: &Arc<AppState>,
    user: String,
    run: String,
    file: &'static str,
    mime: &'static str,
) -> Response {
    let read = move |c: &AppState| Ok(store::read(&c.data_dir, &user, &run, file)?);
    let found = ctx.blocking(read).await.unwrap_or_else(|e| {
        tracing::warn!("A kept backtest could not be read: {}", e);
        None
    });
    let Some(found) = found else {
        return refused(Refusal::new(404, NOT_FOUND, None));
    };
    let mut response = Response::new(Body::from(found));
    let headers = response.headers_mut();
    for (name, value) in &ALWAYS {
        headers.insert(name, HeaderValue::from_static(value));
    }
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    response
}
