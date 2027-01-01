//! The daily limit on an automation's runs, so a schedule of every minute
//! does not ask the model all day (the web's
//! `services/agent/routine_limits.py`).
//!
//! An automation starts at most [`Fields::ai_runs_per_day`] runs in one IST
//! day. Those its trigger starts count, on the day they start; the trader's
//! own Run now neither counts nor is held back. A run past the limit is
//! recorded as skipped, and the first one each day leaves one item in the
//! Inbox.
//!
//! [`Fields::ai_runs_per_day`]: super::store::Fields::ai_runs_per_day

use super::schedule::{from_ist, ist, Said};
use super::store::{self, Routine};
use super::told;
use crate::agent::inbox::After;
use crate::error::Result;
use chrono::{DateTime, NaiveTime, Utc};
use rusqlite::Connection;
use serde_json::Value;

/// The limit an automation starts with.
pub const USUAL: i64 = 24;
/// The highest one.
pub const MOST: i64 = 1440;

/// A limit as it was sent.
pub fn checked(raw: &Value) -> Said<i64> {
    raw.as_i64()
        .filter(|runs| (1..=MOST).contains(runs))
        .ok_or_else(|| format!("The daily limit is 1 to {} AI runs.", MOST))
}

/// Midnight in India of the day `now` is in.
pub fn day_start(now: DateTime<Utc>) -> DateTime<Utc> {
    from_ist(ist(now).date().and_time(NaiveTime::MIN))
}

/// Why a run past the limit was skipped.
pub fn reason(limit: i64) -> String {
    format!(
        "Skipped: it reached its limit of {} AI runs for today.",
        limit
    )
}

/// What the Inbox says of the first one of a day.
pub fn notice(limit: i64) -> String {
    format!(
        "It reached its limit of {} AI runs for today, so its other runs today are skipped and it runs again tomorrow. Raise the limit on its Automations page if it needs more.",
        limit
    )
}

/// The runs that count against today.
pub fn used_today(conn: &Connection, routine: i64, now: DateTime<Utc>) -> Result<i64> {
    store::runs::counted_since(conn, routine, day_start(now))
}

/// Tell the trader, once a day, that an automation reached its limit.
pub fn tell_once(tx: &Connection, routine: &Routine, now: DateTime<Utc>) -> Result<After> {
    let today = ist(now).date().to_string();
    if !store::mark_capped(tx, routine.id, &today)? {
        return Ok(After::default());
    }
    told::at_its_limit(tx, routine, now)
}
