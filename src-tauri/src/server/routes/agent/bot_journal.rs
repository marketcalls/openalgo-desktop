//! `/agent/api/bots/{bot}/journal`: what a bot did on one day (the web's
//! journal route).

use super::{answer, ApiCaller, Caller};
use crate::agent::bots::journal;
use crate::server::routes::{Access, RouteSpec};
use crate::state::AppState;
use axum::{
    extract::{Path, Query, State},
    http::{Method, StatusCode},
    response::Response,
    routing::get,
};
use std::collections::HashMap;
use std::sync::Arc;

/// `GET ?day=YYYY-MM-DD`: that day, today without one.
pub async fn show(
    State(ctx): State<Arc<AppState>>,
    Caller(c): ApiCaller,
    Path(bot): Path<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let day = query.get("day").map(String::as_str);
    answer(
        journal::show(&ctx, &c.user, &bot, day).await,
        StatusCode::OK,
    )
}

pub fn table() -> Vec<RouteSpec> {
    vec![RouteSpec {
        path: "/agent/api/bots/{bot}/journal",
        method: Method::GET,
        access: Access::User,
        make: || get(show),
    }]
}
