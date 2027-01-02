//! When an automation runs: its schedule, checked, and the times it comes
//! due (the web's `services/agent/routine_schedule.py`).
//!
//! Every time is IST, the exchanges' clock. A schedule is one of four kinds
//! ([`When`]): one day and time; a time on chosen weekdays; every so many
//! minutes from one time to another, on chosen weekdays; or a [`cron`] line.
//! It may keep to the days NSE trades, which the caller answers for, so this
//! stays plain arithmetic ([`times`]), and stop after so many runs, which the
//! automation counts.
//!
//! [`parsed`] is the one way a schedule comes in: as fields, or as what a
//! trader typed ([`phrases`]). [`described`] says it in words. A refusal is a
//! sentence the trader reads.

pub mod cron;
mod described;
mod phrases;
#[cfg(test)]
mod tests;
mod times;

pub use times::{TradingDay, LOOKAHEAD_DAYS};

use chrono::{DateTime, Duration, NaiveDate, NaiveDateTime, NaiveTime, Utc};
use cron::{CronRule, Numbers};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

/// A value, or the sentence that says what is wrong.
pub type Said<T> = Result<T, String>;

const WEEKDAYS: &str = "12345";
const EVERY_DAY: &str = "1234567";
/// The most minutes between two runs of a repeating schedule.
const MAX_EVERY: i64 = 720;
/// The most runs a schedule can be told to stop after.
const MAX_REPEAT: i64 = 1000;
/// The longest schedule in words.
pub const TEXT_CHARS: usize = 200;

const UNREADABLE: &str = "That is not a schedule OpenAlgo reads: try 'every 15m', 'every minute from 9:15 to 15:30 on trading days', 'weekdays at 9:15', 'every monday 9am', 'in 30m', '2026-12-15 09:15' or a cron line such as '0 8 * * MON-FRI', all in IST.";

/// India's clock is this far ahead of UTC, and has no summer time.
const IST_MINUTES: i64 = 330;

/// A moment as the clock in India shows it.
pub fn ist(moment: DateTime<Utc>) -> NaiveDateTime {
    moment.naive_utc() + Duration::minutes(IST_MINUTES)
}

/// The moment the clock in India shows `local`.
pub fn from_ist(local: NaiveDateTime) -> DateTime<Utc> {
    (local - Duration::minutes(IST_MINUTES)).and_utc()
}

/// When it runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum When {
    /// Once, at a day and time.
    Once(NaiveDateTime),
    /// At a time, on weekdays 1 Monday to 7 Sunday.
    Daily {
        at: NaiveTime,
        days: Numbers,
    },
    /// Every `every` minutes from `at` up to `until`, on weekdays.
    Interval {
        at: NaiveTime,
        until: NaiveTime,
        every: i64,
        days: Numbers,
    },
    Cron(CronRule),
}

/// It is kept and sent as its fields ([`Schedule::to_json`]), and read back
/// through the checks of a schedule that is set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(into = "Value", try_from = "Map<String, Value>")]
pub struct Schedule {
    pub when: When,
    /// Only on the days NSE trades.
    pub trading_days: bool,
    /// How many runs it makes before it stops; 0 for no end.
    pub repeat: i64,
}

fn hhmm(at: NaiveTime) -> String {
    at.format("%H:%M").to_string()
}

fn digits(days: &Numbers) -> String {
    days.iter().map(u32::to_string).collect()
}

impl Schedule {
    pub fn is_once(&self) -> bool {
        matches!(self.when, When::Once(_))
    }

    /// As it is kept and sent (the web's `Schedule.to_dict`).
    pub fn to_json(&self) -> Value {
        let (mut at, mut days, mut until) = (String::new(), String::new(), String::new());
        let (mut every, mut line) = (0, "");
        let kind = match &self.when {
            When::Once(moment) => {
                at = moment.format("%Y-%m-%d %H:%M").to_string();
                "once"
            }
            When::Daily { at: time, days: on } => {
                (at, days) = (hhmm(*time), digits(on));
                "daily"
            }
            When::Interval {
                at: first,
                until: last,
                every: step,
                days: on,
            } => {
                (at, until, every, days) = (hhmm(*first), hhmm(*last), *step, digits(on));
                "interval"
            }
            When::Cron(rule) => {
                line = &rule.text;
                "cron"
            }
        };
        json!({
            "kind": kind,
            "at": at,
            "days": days,
            "every_minutes": every,
            "until": until,
            "trading_days": self.trading_days,
            "cron": line,
            "repeat": self.repeat,
        })
    }
}

impl From<Schedule> for Value {
    fn from(schedule: Schedule) -> Value {
        schedule.to_json()
    }
}

impl TryFrom<Map<String, Value>> for Schedule {
    type Error = String;

    fn try_from(raw: Map<String, Value>) -> Said<Schedule> {
        checked(&raw)
    }
}

/// A field as text; empty when it is none.
fn text_of(raw: &Map<String, Value>, field: &str) -> String {
    match raw.get(field) {
        Some(Value::String(text)) => text.split_whitespace().collect::<Vec<_>>().join(" "),
        Some(Value::Number(number)) => number.to_string(),
        _ => String::new(),
    }
}

/// `9:15` and `09:15`.
fn clock_time(text: &str) -> Option<NaiveTime> {
    let (hour, minute) = text.split_once(':')?;
    let digits = |t: &str| t.bytes().all(|b| b.is_ascii_digit());
    if !(1..=2).contains(&hour.len()) || minute.len() != 2 || !digits(hour) || !digits(minute) {
        return None;
    }
    NaiveTime::from_hms_opt(hour.parse().ok()?, minute.parse().ok()?, 0)
}

fn clock(raw: &Map<String, Value>, field: &str) -> Said<NaiveTime> {
    clock_time(&text_of(raw, field)).ok_or_else(|| format!("{} is a time, HH:MM, in IST.", field))
}

fn day_and_clock(text: &str) -> Said<NaiveDateTime> {
    const FORM: &str = "A one-time automation's at is YYYY-MM-DD HH:MM, in IST.";
    let (day, time) = text.split_once([' ', 'T']).ok_or(FORM)?;
    let is_date = day.len() == 10
        && day.bytes().enumerate().all(|(at, b)| match at {
            4 | 7 => b == b'-',
            _ => b.is_ascii_digit(),
        });
    if !is_date {
        return Err(FORM.into());
    }
    let day: NaiveDate = day.parse().map_err(|_| format!("{} is not a day.", day))?;
    let time = clock_time(time).ok_or("at is a time, HH:MM, in IST.")?;
    Ok(day.and_time(time))
}

fn days_of_week(raw: &Map<String, Value>) -> Said<Numbers> {
    let chosen = match raw.get("days") {
        None | Some(Value::Null) => WEEKDAYS.to_string(),
        Some(_) => text_of(raw, "days"),
    };
    if chosen.is_empty() {
        return Err("Choose at least one day.".into());
    }
    let day = |c: char| c.to_digit(10).filter(|n| (1..=7).contains(n));
    let days: Option<Numbers> = chosen.chars().map(day).collect();
    days.ok_or_else(|| "days are weekday numbers, 1 for Monday to 7 for Sunday.".into())
}

fn flag(raw: &Map<String, Value>, field: &str) -> Said<bool> {
    match raw.get(field) {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(on)) => Ok(*on),
        Some(_) => Err(format!("{} is true or false.", field)),
    }
}

fn repeat_of(raw: &Map<String, Value>) -> Said<i64> {
    match raw.get("repeat") {
        None | Some(Value::Null) => Ok(0),
        Some(runs) => runs
            .as_i64()
            .filter(|n| (0..=MAX_REPEAT).contains(n))
            .ok_or_else(|| {
                format!(
                    "repeat is how many runs before it stops, 1 to {}, or 0.",
                    MAX_REPEAT
                )
            }),
    }
}

fn cron_of(raw: &Map<String, Value>) -> Said<CronRule> {
    let line = text_of(raw, "cron");
    if line.is_empty() {
        return Err(format!(
            "A cron schedule needs its line, such as {}, in IST.",
            cron::EXAMPLE
        ));
    }
    cron::parse(&line)
}

fn interval(raw: &Map<String, Value>, at: NaiveTime, days: Numbers) -> Said<When> {
    let every = raw.get("every_minutes").and_then(Value::as_i64);
    let every = every
        .filter(|n| (1..=MAX_EVERY).contains(n))
        .ok_or_else(|| {
            format!(
                "A repeating automation runs every 1 to {} minutes.",
                MAX_EVERY
            )
        })?;
    let until = clock(raw, "until")?;
    if until <= at {
        return Err("until is later in the day than at.".into());
    }
    Ok(When::Interval {
        at,
        until,
        every,
        days,
    })
}

/// A schedule from its fields; a refusal names the one that is missing or
/// out of range.
pub fn checked(raw: &Map<String, Value>) -> Said<Schedule> {
    let kind = text_of(raw, "kind").to_lowercase();
    if !["once", "daily", "interval", "cron"].contains(&kind.as_str()) {
        return Err("kind is once, daily, interval or cron.".into());
    }
    let (trading_days, repeat) = (flag(raw, "trading_days")?, repeat_of(raw)?);
    let when = match kind.as_str() {
        "once" => {
            if repeat > 1 {
                return Err("A one-time automation runs once, so it has no repeat.".into());
            }
            return Ok(Schedule {
                when: When::Once(day_and_clock(&text_of(raw, "at"))?),
                trading_days: false,
                repeat: 0,
            });
        }
        "cron" => When::Cron(cron_of(raw)?),
        _ => {
            let (at, days) = (clock(raw, "at")?, days_of_week(raw)?);
            match kind.as_str() {
                "daily" => When::Daily { at, days },
                _ => interval(raw, at, days)?,
            }
        }
    };
    Ok(Schedule {
        when,
        trading_days,
        repeat,
    })
}

/// A schedule from what a trader typed, and the page's switches beside it.
fn from_text(text: &str, now: DateTime<Utc>, beside: &Map<String, Value>) -> Said<Schedule> {
    if text.chars().count() > TEXT_CHARS {
        return Err(format!(
            "A schedule in words is at most {} characters.",
            TEXT_CHARS
        ));
    }
    let mut found = phrases::read(text, now).ok_or(UNREADABLE)?;
    if flag(beside, "trading_days")? {
        found.insert("trading_days".into(), true.into());
    }
    if let Some(runs) = beside.get("repeat").filter(|runs| !runs.is_null()) {
        found.insert("repeat".into(), runs.clone());
    }
    checked(&found)
}

/// A schedule from what was sent: a phrase, a cron line or a day and time;
/// `{"text", "trading_days"?, "repeat"?}` for the same with those switches;
/// or its fields, `{"kind", ...}`.
pub fn parsed(raw: &Value, now: DateTime<Utc>) -> Said<Schedule> {
    match raw {
        Value::String(text) => from_text(text, now, &Map::new()),
        Value::Object(fields) => match fields.get("text") {
            None => checked(fields),
            Some(_) if fields.contains_key("kind") => {
                Err("Give the schedule in words or as fields, not both.".into())
            }
            Some(text) => from_text(text.as_str().unwrap_or_default(), now, fields),
        },
        _ => Err(UNREADABLE.into()),
    }
}
