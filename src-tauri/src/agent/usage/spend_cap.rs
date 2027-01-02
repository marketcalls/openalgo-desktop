//! The monthly limit on what API models may cost (the web's `spend_cap.py`,
//! openalgo#2616), checked before a question starts.
//!
//! Only what is paid per token counts: a ChatGPT plan's model still answers
//! at the limit. A chat's summary is held to it too ([`allows`]). An answer
//! already running is never stopped, and a run that goes on after an approval
//! is not checked: it finishes work the trader has already started.

use super::ledger;
use crate::agent::contract::frames::Billing;
use crate::agent::contract::model::ResolvedModel;
use crate::agent::reply::Refusal;
use crate::agent::settings::{schema, Snapshot};
use crate::clock::ist_offset;
use crate::error::Result;
use crate::state::AppState;
use chrono::{DateTime, Datelike, Months, Utc};
use parking_lot::Mutex;
use serde_json::json;
use std::sync::Arc;

/// Refused when a limit is set and the ledger cannot be read.
pub const UNREADABLE: &str = "The monthly spend limit could not be checked, because this month's usage could not be read. Try again in a moment, or set the limit to 0 in Agent settings to stop checking.";

/// The month the 80% warning was last given in: once a month, each time
/// OpenAlgo runs.
#[derive(Debug, Default)]
pub struct Warned(Mutex<String>);

impl Warned {
    fn first(&self, month: &str) -> bool {
        let mut last = self.0.lock();
        if *last == month {
            return false;
        }
        *last = month.to_string();
        true
    }
}

/// What the limit says about a question about to start on `model`: refused,
/// or let through, perhaps with a warning to show first.
pub async fn check(
    app: &Arc<AppState>,
    model: &ResolvedModel,
) -> std::result::Result<Option<String>, Refusal> {
    let Some(spending) = judged(app, model).await? else {
        return Ok(None);
    };
    // 80% of the limit.
    let close = spending.spent.saturating_mul(10) >= spending.limit.saturating_mul(8);
    if !close || !app.agent.spend_warned().first(&spending.month) {
        return Ok(None);
    }
    Ok(Some(format!(
        "This month's API model spend is {} of your {} monthly limit. New messages to API models stop at the limit.",
        dollars(spending.spent),
        dollars(spending.limit)
    )))
}

/// What the limit says about a call no answer is shown for, such as a chat's
/// summary: the month's warning stays for the next question, which shows it.
pub async fn allows(
    app: &Arc<AppState>,
    model: &ResolvedModel,
) -> std::result::Result<(), Refusal> {
    judged(app, model).await.map(|_| ())
}

/// The month's spending under its limit, in millionths of a dollar.
struct Spending {
    month: String,
    spent: i64,
    limit: i64,
}

/// Refused at the limit; none for a model or a month without one.
async fn judged(
    app: &Arc<AppState>,
    model: &ResolvedModel,
) -> std::result::Result<Option<Spending>, Refusal> {
    if model.pricing.billing() != Billing::Metered {
        return Ok(None);
    }
    let now = app.now();
    app.blocking(move |c| verdict(c, now))
        .await
        .unwrap_or_else(|e| {
            tracing::error!(
                "The Agent's usage could not be read, so a question was refused: {}",
                e
            );
            Err(UNREADABLE.to_string())
        })
        .map_err(|message| Refusal::new(409, message, Some(json!({"kind": "config"}))))
}

type Verdict = std::result::Result<Option<Spending>, String>;

fn verdict(app: &AppState, now: DateTime<Utc>) -> Result<Verdict> {
    // Unreadable settings read as no limit, as on the web.
    let limit = Snapshot::read(app)
        .decimal(schema::MONTHLY_SPEND_LIMIT_USD)
        .and_then(|d| d.parse::<f64>().ok())
        .map_or(0, micros);
    if limit <= 0 {
        return Ok(Ok(None));
    }
    let month = ledger::month(&*app.sqlite.conn()?, now)?;
    let spent = micros(month.spent_usd);
    if spent >= limit {
        return Ok(Err(format!(
            "This month's API model spend, {}, has reached your {} monthly limit. Raise the limit in Agent settings, or ask with a ChatGPT plan model. The limit resets on {}.",
            dollars(spent),
            dollars(limit),
            next_month(now)
        )));
    }
    Ok(Ok(Some(Spending {
        month: month.month,
        spent,
        limit,
    })))
}

/// Dollars as whole millionths, so a sum of small costs compares exactly
/// with the limit the trader typed.
fn micros(dollars: f64) -> i64 {
    (dollars * 1e6).round() as i64
}

fn dollars(micros: i64) -> String {
    format!("${:.2}", micros as f64 / 1e6)
}

/// The first day of the next IST month: `1 January`.
fn next_month(now: DateTime<Utc>) -> String {
    let today = now.with_timezone(&ist_offset()).date_naive();
    let first = today.with_day(1).unwrap_or(today);
    let next = first.checked_add_months(Months::new(1)).unwrap_or(first);
    next.format("%-d %B").to_string()
}
