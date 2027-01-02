//! What a run's answer starts with: the message the bot reads and the chat
//! shows as OpenAlgo's (the web's `routines.opening`).

use super::alone;
use super::pages::address;
use super::reports::reading::RULES;
use super::schedule::ist;
use super::store::calls::WaitingRun;
use super::store::runs::Source;
use super::store::{Routine, Trigger};
use super::triggers::described;
use crate::agent::prompts::untrusted::wrap_outside_event;
use crate::error::{AppError, Result};
use chrono::{DateTime, Duration, Utc};

/// A run this much after its time says so.
const LATE: Duration = Duration::minutes(2);

/// A moment as an opening says it: `09:20 IST on Mon 7 Dec`.
pub fn ist_label(at: DateTime<Utc>) -> String {
    ist(at).format("%H:%M IST on %a %-d %b").to_string()
}

/// The opening of a run that something outside the chat started: what came
/// stands in a block of its own, as text from outside. The task is the
/// trader's own.
pub fn of_a_call(routine: &Routine, run: &WaitingRun) -> Result<String> {
    let (fields, source) = (&routine.fields, run.source.as_str());
    let block = wrap_outside_event(source, &run.said.text, &[("routine", Some(&fields.name))]);
    let block = block.map_err(|e| AppError::Internal(format!("an opening names {:?}", e.0)))?;
    let why = match run.source {
        Source::Webhook => "called by its webhook".into(),
        _ => format!("started because {}", run.said.happened),
    };
    Ok(format!(
        "[Routine] {}, {} at {}. Task: {}\n\n{}\n\n{}",
        fields.name,
        why,
        ist_label(run.at),
        fields.task,
        block,
        RULES
    ))
}

/// The opening of a run that an order or a position of the trader's started,
/// for a bot whose account tools are off: nothing of it is told but what the
/// automation waits for.
pub fn of_an_untold_event(routine: &Routine, at: DateTime<Utc>) -> String {
    format!(
        "[Routine] {}, started by what it waits for at {}. Task: {}\n\nIt waits for this: {}. That has happened, and this bot's account tools are off, so nothing more of the order or the position is told here.\n\n{}",
        routine.fields.name,
        ist_label(at),
        routine.fields.task,
        described(routine),
        RULES
    )
}

/// The opening of a Run now of an automation that waits for something other
/// than a time.
pub fn of_a_trial(routine: &Routine) -> String {
    let what = match routine.trigger {
        Trigger::Webhook => "no webhook was called",
        _ => "no event happened",
    };
    format!(
        "[Routine] {}, a test run from the Automations page. Task: {}\n\nThis is a test: {}. Do not place, change or cancel any order. Say what you would look at and what you would do when it comes for real.\n\n{}",
        routine.fields.name, routine.fields.task, what, RULES
    )
}

/// The opening of a run that was due at `at`, or that the trader started.
pub fn of_a_time(
    routine: &Routine,
    source: Source,
    at: DateTime<Utc>,
    now: DateTime<Utc>,
) -> String {
    let alone = match source == Source::Schedule && alone::is_on(routine) {
        true => format!("\n{}", on_its_own(now - at)),
        false => String::new(),
    };
    format!("{}{}\n\n{}", due(routine, at, now), alone, RULES)
}

/// What the bot is told of the switch to trade on its own, in a run that
/// started `late` after its time.
fn on_its_own(late: Duration) -> String {
    if late > alone::ON_TIME {
        return format!(
            "The trader lets this routine trade on its own, but this run started {} minutes after its time, more than {} minutes late, so every order call in it waits for the trader's approval.",
            late.num_minutes(),
            alone::ON_TIME.num_minutes()
        );
    }
    format!(
        "The trader lets this routine trade on its own: up to {} order calls in this run go through without waiting for their approval until {} minutes after its time, and the risk limits still apply. Once the run has read a web page, a search result, a file or a connector's answer, its orders wait for their approval again.",
        alone::CALLS_PER_RUN,
        alone::LASTS.num_minutes()
    )
}

fn due(routine: &Routine, at: DateTime<Utc>, now: DateTime<Utc>) -> String {
    let late = now - at;
    let note = if late > LATE {
        format!(" (started {} minutes after its time)", late.num_minutes())
    } else {
        String::new()
    };
    format!(
        "[Routine] {}, the run for {}. Task: {}{}",
        routine.fields.name,
        ist_label(at),
        routine.fields.task,
        note
    )
}

/// What a run of an automation made of code says at the top of its chat, where
/// no bot was asked (the web's words): `found` as text from outside.
pub fn of_a_script(routine: &Routine, at: DateTime<Utc>, found: &str) -> Result<String> {
    let name = &routine.fields.name;
    let block = wrap_outside_event("code", found, &[("routine", Some(name))]);
    let block = block.map_err(|e| AppError::Internal(format!("an opening names {:?}", e.0)))?;
    Ok(format!(
        "[Routine] {}, the run for {}. Its code ran.\n\n{}",
        name,
        ist_label(at),
        block
    ))
}

/// The opening of a run, due `at` and started `now`, whose script found
/// something its bot is to look at.
pub fn of_an_alert(
    routine: &Routine,
    (at, now): (DateTime<Utc>, DateTime<Utc>),
    found: &str,
) -> Result<String> {
    let labels = [("routine", Some(routine.fields.name.as_str()))];
    let block = wrap_outside_event("check", found, &labels);
    let block = block.map_err(|e| AppError::Internal(format!("an opening names {:?}", e.0)))?;
    Ok(format!(
        "{}\n\n{}\n\n{}",
        due(routine, at, now),
        block,
        RULES
    ))
}

/// The opening of a run, due `at` and started `now`, whose page changed:
/// `lines` of it since it was `read`, as text from outside.
pub fn of_a_change(
    routine: &Routine,
    (at, now): (DateTime<Utc>, DateTime<Utc>),
    (url, read): (&str, DateTime<Utc>),
    lines: &str,
) -> Result<String> {
    let said = format!(
        "The page {} changed since it was read at {}.\nLines starting with - were removed and lines starting with + were added:\n\n{}",
        address::told(url).address,
        ist_label(read),
        lines
    );
    let labels = [("routine", Some(routine.fields.name.as_str()))];
    let block = wrap_outside_event("check", &said, &labels);
    let block = block.map_err(|e| AppError::Internal(format!("an opening names {:?}", e.0)))?;
    Ok(format!(
        "{}\n\n{}\n\n{}",
        due(routine, at, now),
        block,
        RULES
    ))
}
