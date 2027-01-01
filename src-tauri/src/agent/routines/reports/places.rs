//! The chat an automation reports into (the web's `reports.target`).

use crate::agent::routines::schedule::Schedule;
use crate::agent::routines::store::chats::{self, Place};
use crate::agent::routines::store::{ReportPlace, ReportTo, Routine};
use crate::error::Result;
use chrono::{DateTime, Utc};
use rusqlite::Connection;

/// One that comes due more often than this reports into a chat of its own.
const OFTEN_MINUTES: i64 = 15;

/// Whether an automation reports into a chat of its own whatever its trader
/// chose: one that runs often, or whenever something happens, would bury a
/// chat they work in.
pub fn apart(schedule: Option<&Schedule>) -> bool {
    match schedule {
        Some(schedule) => schedule
            .shortest_gap_minutes()
            .is_some_and(|gap| gap < OFTEN_MINUTES),
        None => true,
    }
}

/// The chat an automation reports into now, made when it has none. One the
/// trader chose that is not theirs to report into any more gives way to the
/// bot's own.
pub fn of(tx: &Connection, routine: &Routine, now: DateTime<Utc>) -> Result<i64> {
    let chosen = routine.fields.options.report_to;
    if apart(routine.fields.schedule.as_ref()) || chosen == ReportTo::Named(ReportPlace::Results) {
        return chats::special(tx, routine, Place::Results, now);
    }
    if let ReportTo::Chat(chat) = chosen {
        if chats::takes_reports(tx, chat, &routine.owner)? {
            return Ok(chat);
        }
    }
    chats::special(tx, routine, Place::Main, now)
}
