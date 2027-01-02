//! What the Agent's answers used, kept by month and by week (the web's
//! `usage_ledger.py`, `usage_report.py` and `spend_cap.py`).
//!
//! - [`ledger`]: the `ag_usage` table: one row for each answer, written when
//!   it ends, and the IST month's total.
//! - [`report`]: one IST week: each day by source, each bot, the total.
//! - [`spend_cap`]: the monthly limit on what API models may cost, checked
//!   before a question starts.
//! - [`text`]: that week in words, for a chat app's `/usage` and the Agent's
//!   own `usage_report` tool.
//!
//! The engines' rows come with the engines.

pub mod ledger;
pub mod report;
pub mod spend_cap;
pub mod text;

#[cfg(test)]
mod tests;

use crate::agent::models::success;
use crate::agent::reply::Refusal;
use crate::state::AppState;
use serde_json::{json, Value};
use std::sync::Arc;

const MONTH_UNREADABLE: &str = "Could not read the agent usage";

/// `GET /agent/api/usage`: this IST month.
pub async fn month_answer(app: &Arc<AppState>) -> Result<Value, Refusal> {
    let now = app.now();
    app.blocking(move |c| ledger::month(&*c.sqlite.conn()?, now))
        .await
        .map(|month| success(json!({ "data": month })))
        .map_err(|e| unreadable(e, MONTH_UNREADABLE))
}

/// `GET /agent/api/usage/week?weeks_ago=N`: one IST week, this one when none
/// is named.
pub async fn week_answer(app: &Arc<AppState>, asked: Option<&str>) -> Result<Value, Refusal> {
    let weeks_ago = report::weeks_ago_of(asked.unwrap_or("0"))
        .ok_or_else(|| Refusal::bad_request(report::weeks_refused()))?;
    let now = app.now();
    app.blocking(move |c| report::week(&*c.sqlite.conn()?, weeks_ago, now))
        .await
        .map(|week| success(json!({ "data": week })))
        .map_err(|e| unreadable(e, report::UNREADABLE))
}

fn unreadable(e: crate::error::AppError, message: &str) -> Refusal {
    tracing::error!("The Agent's usage could not be read: {}", e);
    Refusal::new(500, message, None)
}
