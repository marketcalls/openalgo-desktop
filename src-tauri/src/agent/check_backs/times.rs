//! When a check-back comes due, and the words for it. Every time a bot or a
//! trader says or reads is IST.

use crate::agent::redact::redact_secrets;
use crate::agent::reordering;
use chrono::{DateTime, Duration, NaiveDate, NaiveTime, TimeZone, Utc};
use chrono_tz::Asia::Kolkata;

/// The longest note (the web's `NOTE_CHARS`).
pub const NOTE_CHARS: usize = 500;
const LATEST_DAYS: i64 = 30;

const WANTED: &str = "at is an IST time, HH:MM for the next one or YYYY-MM-DD HH:MM.";

/// `09:20 IST on Tue 8 Dec`.
pub fn label(at: DateTime<Utc>) -> String {
    at.with_timezone(&Kolkata)
        .format("%H:%M IST on %a %-d %b")
        .to_string()
}

/// `text` with one space between its words.
pub fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

/// `9:20` as its two numbers, however large they are.
fn clock(text: &str) -> Option<(u32, u32)> {
    let (hour, minute) = text.split_once(':')?;
    if hour.len() > 2 || minute.len() != 2 || !digits(hour) || !digits(minute) {
        return None;
    }
    Some((hour.parse().ok()?, minute.parse().ok()?))
}

/// Whether `text` is written as `2026-12-08` is.
fn is_day(text: &str) -> bool {
    let parts: Vec<&str> = text.split('-').collect();
    matches!(parts.as_slice(), [y, m, d]
        if [y, m, d].iter().all(|p| digits(p)) && (y.len(), m.len(), d.len()) == (4, 2, 2))
}

/// The time `raw` names, the next one where it names no day.
fn at(raw: &str, now: DateTime<Utc>) -> Result<DateTime<Utc>, String> {
    let text = one_line(raw);
    let (day, time) = match text.split_once([' ', 'T']) {
        Some((day, time)) if is_day(day) => (Some(day), time),
        Some(_) => return Err(WANTED.into()),
        None => (None, text.as_str()),
    };
    let (hour, minute) = clock(time).ok_or(WANTED)?;
    let wrong = || format!("'{}' is not a time.", text);
    let time = NaiveTime::from_hms_opt(hour, minute, 0).ok_or_else(wrong)?;
    let today = now.with_timezone(&Kolkata).date_naive();
    let on = |day: NaiveDate| {
        let local = Kolkata.from_local_datetime(&day.and_time(time)).single();
        local.map(|local| local.with_timezone(&Utc))
    };
    let due = match day {
        Some(day) => NaiveDate::parse_from_str(day, "%Y-%m-%d").ok().and_then(on),
        None => on(today)
            .filter(|due| *due > now)
            .or_else(|| today.succ_opt().and_then(on)),
    };
    due.ok_or_else(wrong)
}

/// When a check-back set now comes due: at a time, or in some minutes.
pub fn due_time(
    at_time: &str,
    in_minutes: i64,
    now: DateTime<Utc>,
) -> Result<DateTime<Utc>, String> {
    if at_time.trim().is_empty() == (in_minutes == 0) {
        return Err("Give at or in_minutes, one of the two.".into());
    }
    let too_far = || format!("A check-back is at most {} days away.", LATEST_DAYS);
    let due = if in_minutes == 0 {
        at(at_time, now)?
    } else {
        Duration::try_minutes(in_minutes)
            .and_then(|wait| now.checked_add_signed(wait))
            .ok_or_else(too_far)?
    };
    if due - now < Duration::minutes(1) {
        return Err("A check-back is at least a minute away.".into());
    }
    if due - now > Duration::days(LATEST_DAYS) {
        return Err(too_far());
    }
    Ok(due)
}

/// What to do then, as it is kept: on one line, all of it to be seen, its
/// keys masked. `none` is said when there is nothing of it.
pub fn checked_note(raw: &str, none: &str) -> Result<String, String> {
    let note = redact_secrets(&one_line(&reordering::seen(raw)));
    if note.is_empty() {
        return Err(none.into());
    }
    if note.chars().count() > NOTE_CHARS {
        return Err(format!("A note is at most {} characters.", NOTE_CHARS));
    }
    Ok(note)
}
