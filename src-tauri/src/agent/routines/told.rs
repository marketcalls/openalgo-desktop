//! What the Inbox is told of an automation: that it could not run, that it
//! reached its limit, that it runs again, and that it was deleted.

use super::store::Routine;
use crate::agent::inbox::store::{settle, settle_of_runs, Kind, NewItem, SettledBy, Which};
use crate::agent::inbox::words::{one_line, PREVIEW_CHARS};
use crate::agent::inbox::{open_once, After};
use crate::agent::unattended::TurnOrigin;
use crate::error::Result;
use chrono::{DateTime, Utc};
use rusqlite::Connection;
use serde_json::json;

const RAN_AGAIN: &str = "The automation ran again.";
/// What becomes of whatever waited for it.
pub const DELETED: &str = "The automation was deleted.";

fn item(routine: &Routine, about: &str, text: &str) -> NewItem {
    let text = one_line(text, PREVIEW_CHARS);
    let name = &routine.fields.name;
    NewItem {
        bot_id: routine.owner.bot,
        routine_id: Some(routine.id),
        request_id: Some(format!("routine:{}:{}", routine.id, about)),
        card: Some(json!({"fix": "routine"})),
        ..NewItem::new(
            &routine.owner.user,
            Kind::Failed,
            TurnOrigin::Routine.as_str(),
            name,
            &text,
        )
    }
}

/// It could not run, for the `failures`th time in a row: one item until it
/// runs again.
pub fn could_not_run(
    tx: &Connection,
    routine: &Routine,
    why: &str,
    failures: i64,
    now: DateTime<Utc>,
) -> Result<After> {
    let times = match failures {
        0 | 1 => "once".to_string(),
        n => format!("{} times in a row", n),
    };
    let text = format!("It could not run ({}). {}", times, why);
    open_once(tx, &item(routine, "failed", &text), now)
}

/// It reached its daily limit.
pub fn at_its_limit(tx: &Connection, routine: &Routine, now: DateTime<Utc>) -> Result<After> {
    let text = super::limits::notice(routine.fields.ai_runs_per_day);
    open_once(tx, &item(routine, "limit", &text), now)
}

/// A time of it went by because the trader has not approved its code: one item
/// until it runs again.
pub fn code_is_unread(tx: &Connection, routine: &Routine, now: DateTime<Utc>) -> Result<After> {
    open_once(
        tx,
        &item(routine, "code", super::checks::READ_ITS_CODE),
        now,
    )
}

/// A run of it started: what could not run before is settled.
pub fn runs_again(tx: &Connection, routine: i64, now: DateTime<Utc>) -> Result<After> {
    let failures = Which::of_routine(routine, Some(Kind::Failed));
    settle(tx, &failures, SettledBy::Resolved, RAN_AGAIN, now).map(After::changed)
}

/// It is about to be deleted, and with it goes what waits about it and what
/// its runs asked. An approval one of them waits for holds no longer
/// ([`crate::agent::unattended::ties`]).
pub fn deleted(tx: &Connection, routine: i64, now: DateTime<Utc>) -> Result<After> {
    let all = Which::of_routine(routine, None);
    let about = settle(tx, &all, SettledBy::Resolved, DELETED, now)?;
    let asked = settle_of_runs(tx, routine, DELETED, now)?;
    Ok(After::changed(about || asked))
}
