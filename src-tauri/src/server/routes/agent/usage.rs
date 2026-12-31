//! What the Agent's answers used (the web's `usage` route and
//! `blueprints/agent_usage.py`): this IST month, and one IST week. Both read
//! the usage ledger only, never a chat's words.

use super::{answer, ApiCaller, Caller};
use crate::agent::usage;
use crate::server::routes::{Access, RouteSpec};
use crate::state::AppState;
use axum::{
    extract::{Query, State},
    http::{Method, StatusCode},
    response::Response,
    routing::get,
};
use std::collections::HashMap;
use std::sync::Arc;

pub fn table() -> Vec<RouteSpec> {
    vec![
        RouteSpec {
            path: "/agent/api/usage",
            method: Method::GET,
            access: Access::User,
            make: || get(month),
        },
        RouteSpec {
            path: "/agent/api/usage/week",
            method: Method::GET,
            access: Access::User,
            make: || get(week),
        },
    ]
}

async fn month(State(ctx): State<Arc<AppState>>, Caller(_): ApiCaller) -> Response {
    answer(usage::month_answer(&ctx).await, StatusCode::OK)
}

async fn week(
    State(ctx): State<Arc<AppState>>,
    Caller(_): ApiCaller,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let asked = q.get("weeks_ago").map(String::as_str);
    answer(usage::week_answer(&ctx, asked).await, StatusCode::OK)
}
