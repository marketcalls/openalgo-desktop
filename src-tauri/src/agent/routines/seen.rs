//! An automation as its card shows it: with its trigger in words, its next
//! runs, today's runs and its newest one (the web's `_routine_view`).

use super::reports::places;
use super::running::{key, trading_day};
use super::store::runs::{self, Run};
use super::store::{pages, shown, Routine};
use super::triggers::described;
use super::{ahead, calls, limits};
use crate::error::Result;
use crate::state::AppState;
use chrono::{DateTime, Utc};
use rusqlite::Connection;
use serde_json::{json, Value};

/// How many next runs a card and a preview show.
pub const NEXT_SHOWN: usize = 3;

const APPROVAL: &str = "Waiting for your approval in the Inbox";

/// An automation with what is read beside it.
pub struct Seen {
    pub routine: Routine,
    pub used_today: i64,
    newest: Option<Run>,
    waits_for_approval: bool,
    /// When the page it watches was read last.
    page_read: Option<DateTime<Utc>>,
}

/// Read what a card shows of an automation.
pub fn read(conn: &Connection, routine: Routine, now: DateTime<Utc>) -> Result<Seen> {
    Ok(Seen {
        used_today: limits::used_today(conn, routine.id, now)?,
        newest: runs::newest(conn, routine.id, 1)?.pop(),
        waits_for_approval: runs::waits_for_approval(conn, routine.id)?,
        page_read: pages::read_at(conn, routine.id)?,
        routine,
    })
}

impl Seen {
    /// The card. Reads the market calendar, so no connection may be held.
    pub fn to_json(&self, app: &AppState, now: DateTime<Utc>) -> Value {
        let routine = &self.routine;
        let fields = &routine.fields;
        let schedule = fields.schedule.as_ref();
        let passed = schedule.is_some_and(|s| s.has_passed(now));
        let open = |day| trading_day(app, day);
        let next = ahead::next_runs(routine, self.used_today, NEXT_SHOWN, now, &open);
        let first = next.first().filter(|_| fields.enabled).copied();
        let mut card = routine.to_json();
        card["described"] = json!(described(routine));
        card["next_at"] = shown(first);
        card["next_runs"] = next.into_iter().map(|at| shown(Some(at))).collect();
        card["done"] = json!(passed && !fields.enabled);
        card["waiting"] = json!(passed && fields.enabled);
        card["runs_per_day"] = json!(schedule.map(|s| s.busiest_day()));
        card["ai_runs_today"] = json!(self.used_today);
        card["reports_apart"] = json!(places::apart(schedule));
        card["check_read_at"] = shown(self.page_read);
        card["last_run"] = json!(self.newest.as_ref().map(Run::to_json));
        card["queued"] = self.queued(app);
        card
    }

    /// What its run waits for; null when it waits for nothing.
    fn queued(&self, app: &AppState) -> Value {
        if self.waits_for_approval {
            return json!({"ahead": null, "line": APPROVAL});
        }
        let line = app.agent.unattended().line();
        // A called run waits by itself; a time, as its automation.
        let called = self.newest.as_ref().filter(|run| run.is_waiting());
        let place = called.map_or(key(self.routine.id), |run| calls::key(run.id));
        match line.ahead_of(place) {
            Some(ahead) => json!({
                "ahead": ahead,
                "line": format!("Waiting for a free slot ({} ahead)", ahead),
            }),
            None => Value::Null,
        }
    }
}
