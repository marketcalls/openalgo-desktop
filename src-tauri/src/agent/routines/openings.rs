//! What a run's answer starts with: the message the bot reads and the chat
//! shows as OpenAlgo's (the web's `routines.opening`).

use super::reports::reading::RULES;
use super::schedule::ist;
use super::store::Routine;
use chrono::{DateTime, Duration, Utc};

/// A run this much after its time says so.
const LATE: Duration = Duration::minutes(2);

/// A moment as an opening says it: `09:20 IST on Mon 7 Dec`.
pub fn ist_label(at: DateTime<Utc>) -> String {
    ist(at).format("%H:%M IST on %a %-d %b").to_string()
}

/// The opening of a run that was due at `at`, or that the trader started.
pub fn of_a_time(routine: &Routine, at: DateTime<Utc>, now: DateTime<Utc>) -> String {
    let late = now - at;
    let note = if late > LATE {
        format!(" (started {} minutes after its time)", late.num_minutes())
    } else {
        String::new()
    };
    format!(
        "[Routine] {}, the run for {}. Task: {}{}\n\n{}",
        routine.fields.name,
        ist_label(at),
        routine.fields.task,
        note,
        RULES
    )
}
