//! Changing an automation, and putting the page's last change back (the
//! web's `update_routine` and `routine_undo.py`).
//!
//! - A change that turns it on, or gives it another schedule while it is on,
//!   runs no time that has passed: it is due from then on
//!   ([`Routine::due_from`]).
//! - The same schedule sent again keeps the runs it has left; another one
//!   begins its own.
//! - **Undo** puts back what the page's last change replaced, while the
//!   automation is still as that change left it. Any other change forgets
//!   it, and it never brings back what the clock has used since. Nor does
//!   it turn trading on its own back on ([`super::alone`]): that takes its
//!   switch, and the dialog that says what it does. A change of a script has
//!   no undo: what runs is what the trader read last ([`super::script`]).

use super::store::{self, reports, runs, Fields, Routine, Undo};
use crate::error::Result;
use chrono::{DateTime, Utc};
use rusqlite::Connection;

const NOTHING: &str = "Nothing to undo: its last change was not made on this page.";
const ONLY_ITS_SWITCH: &str =
    "Undo never lets an automation trade on its own again: turn that on with its switch.";
const TIME_PASSED: &str =
    "Its earlier time has passed, so it cannot be put back: edit it to pick a new time.";
const FINISHED: &str =
    "It used its last run after that change, so the change cannot be undone: edit it instead.";

/// The names of the fields that differ, for the page.
fn differing(a: &Fields, b: &Fields) -> Vec<String> {
    let differ = [
        ("ai_runs_per_day", a.ai_runs_per_day != b.ai_runs_per_day),
        ("check_spec", a.check != b.check),
        ("code", a.script != b.script),
        ("enabled", a.enabled != b.enabled),
        ("event", a.event != b.event),
        ("name", a.name != b.name),
        ("options", a.options != b.options),
        ("schedule", a.schedule != b.schedule),
        ("task", a.task != b.task),
    ];
    let changed = differ.into_iter().filter(|(_, differs)| *differs);
    changed.map(|(name, _)| name.to_string()).collect()
}

/// Write `fields` on an automation, in the transaction that read it, and the
/// automation as it is then. A change that changes nothing writes nothing.
/// `undoable`: the page made it, and may take it back.
pub fn apply(
    tx: &Connection,
    stored: Routine,
    fields: Fields,
    undoable: bool,
    now: DateTime<Utc>,
) -> Result<Routine> {
    let changed = differing(&stored.fields, &fields);
    if changed.is_empty() {
        return Ok(stored);
    }
    if stored.fields.options.to != fields.options.to {
        reports::sends_elsewhere(tx, stored.id)?;
    }
    let undoable = undoable && stored.fields.script == fields.script;
    let rescheduled = stored.fields.schedule != fields.schedule;
    let turned_on = fields.enabled && !stored.fields.enabled;
    let runs_left = match stored.runs_left {
        Some(0) if turned_on => store::repeats(&fields),
        _ if rescheduled => store::repeats(&fields),
        left => left,
    };
    let undo = Undo {
        changed,
        on: fields.enabled,
        left: stored.runs_left,
        before: stored.fields,
    };
    let routine = Routine {
        runs_left,
        failures: 0,
        failed_at: None,
        due_from: if turned_on || (rescheduled && fields.enabled) {
            Some(now)
        } else {
            stored.due_from
        },
        undo: undoable.then_some(undo),
        updated_at: now,
        fields,
        ..stored
    };
    store::save(tx, &routine)?;
    Ok(routine)
}

/// Put back what the page's last change to an automation replaced, in the
/// transaction that read it; or why not.
pub fn undo(
    tx: &Connection,
    stored: Routine,
    now: DateTime<Utc>,
) -> Result<std::result::Result<Routine, &'static str>> {
    let Some(change) = stored.undo.clone() else {
        return Ok(Err(NOTHING));
    };
    let once = stored.fields.schedule.as_ref().is_some_and(|s| s.is_once());
    let taken = once && runs::any_taken_since(tx, stored.id, stored.updated_at)?;
    let turned_off_since = change.on && !stored.fields.enabled;
    let mut fields = change.before;
    if fields.options.may_trade && !stored.fields.options.may_trade {
        fields.options.may_trade = false;
        if fields == stored.fields {
            return Ok(Err(ONLY_ITS_SWITCH));
        }
    }
    let left = match store::repeats(&fields) {
        None => None,
        Some(all) => [stored.runs_left, change.left]
            .into_iter()
            .flatten()
            .min()
            .or(Some(all)),
    };
    if taken || turned_off_since || (fields.enabled && left == Some(0)) {
        return Ok(Err(FINISHED));
    }
    let passed = fields.schedule.as_ref().is_some_and(|s| s.has_passed(now));
    if fields.enabled && passed {
        return Ok(Err(TIME_PASSED));
    }
    if stored.fields.options.to != fields.options.to {
        reports::sends_elsewhere(tx, stored.id)?;
    }
    let due_again =
        (fields.enabled && !stored.fields.enabled) || fields.schedule != stored.fields.schedule;
    let routine = Routine {
        runs_left: left,
        failures: 0,
        failed_at: None,
        due_from: if due_again {
            Some(now)
        } else {
            stored.due_from
        },
        undo: None,
        updated_at: now,
        fields,
        ..stored
    };
    store::save(tx, &routine)?;
    Ok(Ok(routine))
}
