//! A schedule typed in words, read into the fields [`super::checked`] checks
//! (the web's `services/agent/routine_phrases.py`).
//!
//! Every time is IST. What it reads:
//!
//! - a cron line, `0 8 * * MON-FRI`;
//! - a delay, run once: `in 30m`, `in 2h`;
//! - a day and time, run once: `2026-12-15 09:15`,
//!   `2026-12-15T09:15:00+05:30`, `tomorrow at 9:15`;
//! - a step, all day unless a window says otherwise: `every 15m`,
//!   `every 2h`, `every minute from 9:15 to 15:30`;
//! - a time on some days: `weekdays at 9:15`, `every monday 9am`,
//!   `daily at 7am`, `monday, wednesday at 9am`, `at 18:00`.
//!
//! Any of them may end with `on trading days` (only the days NSE trades) and
//! a recurring one with `5 times` (stop after five runs). What is none of
//! these gives none, and the caller refuses it.

use super::cron::looks_like_cron;
use super::{ist, EVERY_DAY};
use chrono::{DateTime, Duration, FixedOffset, NaiveDate, NaiveDateTime, NaiveTime, Timelike, Utc};
use regex::{Captures, Regex};
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;
use std::sync::LazyLock;

/// The first and the last time of a step that has no window.
pub const ALL_DAY: (&str, &str) = ("00:00", "23:59");

type Pattern = LazyLock<Option<Regex>>;

const TIME: &str = r"(?:\d{1,2}(?:[:.]\d{2})?\s*(?:am|pm)?|noon|midday|midnight)";
const UNIT: &str = r"(?:m|min|mins|minute|minutes|h|hr|hrs|hour|hours|d|day|days)";

/// `text` with `{T}` for a time, `{U}` for a unit, and its digits 0 to 9.
fn pattern(text: &str) -> Option<Regex> {
    let text = text.replace("{T}", TIME).replace("{U}", UNIT);
    Regex::new(&text.replace(r"\d", "[0-9]")).ok()
}

static REPEAT: Pattern = LazyLock::new(|| {
    pattern(r"[,\s]*(?:(?:then\s+)?stop\s+after\s+|for\s+)?(\d{1,4})\s+(?:times|runs)$")
});
static TRADING: Pattern =
    LazyLock::new(|| pattern(r"[,\s]*(?:only\s+)?on\s+(?:nse\s+)?trading\s+days(?:\s+only)?"));
static WINDOW: Pattern = LazyLock::new(|| {
    pattern(r"[,\s]*(?:from|between)\s+(?P<start>{T})\s+(?:to|and|until|till|-)\s+(?P<end>{T})")
});
static STEP: Pattern =
    LazyLock::new(|| pattern(r"^(?:every\s+)?(?P<count>\d+)?\s*(?P<unit>{U})\b(?P<rest>.*)$"));
static DELAY: Pattern = LazyLock::new(|| pattern(r"^in\s+(?P<count>\d+)\s*(?P<unit>{U})$"));
static DAY_THEN_TIME: Pattern =
    LazyLock::new(|| pattern(r"^(?:every\s+)?(?P<days>.*?)[,\s]*(?:\bat\s+)?(?P<time>{T})$"));
static TIME_THEN_DAY: Pattern =
    LazyLock::new(|| pattern(r"^at\s+(?P<time>{T})[,\s]+(?:on\s+|every\s+)?(?P<days>.+)$"));
static ISO: Pattern = LazyLock::new(|| {
    pattern(
        r"^(?P<date>\d{4}-\d{2}-\d{2})[ t](?P<clock>\d{2}:\d{2}(?::\d{2}(?:\.\d+)?)?)(?P<zone>z|[+-]\d{2}:?\d{2})?$",
    )
});
static DATE_AND_TIME: Pattern =
    LazyLock::new(|| pattern(r"^(?P<date>\d{4}-\d{2}-\d{2})(?:\s+at)?\s+(?P<time>{T})$"));
static NEARBY: Pattern = LazyLock::new(|| {
    pattern(
        r"^(?:(?P<before>today|tomorrow)\s+(?:at\s+)?(?P<time>{T})|(?:at\s+)?(?P<time2>{T})\s+(?P<after>today|tomorrow))$",
    )
});
static CLOCK: Pattern = LazyLock::new(|| pattern(r"^(\d{1,2})(?:[:.](\d{2}))?(am|pm)?$"));
static RANGE: Pattern = LazyLock::new(|| pattern(r"\s*(?:-|\bto\b|\bthrough\b|\bthru\b)\s*"));
static LIST: Pattern = LazyLock::new(|| pattern(r"\s*(?:,|&|/|\band\b)\s*"));

const DAY_NAMES: &[(&str, &[&str])] = &[
    ("mon", &["monday"]),
    ("tue", &["tues", "tuesday"]),
    ("wed", &["weds", "wednesday"]),
    ("thu", &["thur", "thurs", "thursday"]),
    ("fri", &["friday"]),
    ("sat", &["saturday"]),
    ("sun", &["sunday"]),
];

/// The text of a group, empty where it took no part.
fn group<'t>(found: &Captures<'t>, name: &str) -> &'t str {
    found.name(name).map_or("", |m| m.as_str())
}

/// `9am`, `9:30 pm`, `9.15`, `14:00`, `7`, `noon` or `midnight` as `HH:MM`.
fn clock(text: &str) -> Option<String> {
    let words = text.trim().to_lowercase().replace(' ', "");
    match words.as_str() {
        "noon" | "midday" => return Some("12:00".into()),
        "midnight" => return Some("00:00".into()),
        _ => {}
    }
    let found = CLOCK.as_ref()?.captures(&words)?;
    let number = |at: usize| found.get(at).map_or(Some(0), |m| m.as_str().parse().ok());
    let (hour, minute): (u32, u32) = (number(1)?, number(2)?);
    let hour = match found.get(3).map(|half| half.as_str()) {
        None => hour,
        Some(_) if !(1..=12).contains(&hour) => return None,
        Some("pm") => hour % 12 + 12,
        Some(_) => hour % 12,
    };
    let at = NaiveTime::from_hms_opt(hour, minute, 0)?;
    Some(at.format("%H:%M").to_string())
}

/// A day name as its number, 1 Monday to 7 Sunday; `mondays` too.
fn day_named(name: &str) -> Option<u32> {
    let called = |name: &str| {
        let is = |(short, longer): &(&str, &[&str])| *short == name || longer.contains(&name);
        DAY_NAMES.iter().position(is)
    };
    let single = name.strip_suffix('s').unwrap_or(name);
    let at = called(single).or_else(|| called(name))?;
    u32::try_from(at + 1).ok()
}

fn day_or_range(item: &str) -> Option<Vec<u32>> {
    let ends: Vec<&str> = RANGE.as_ref()?.split(item).collect();
    match ends[..] {
        [day] => Some(vec![day_named(day)?]),
        [first, last] => {
            let (first, last) = (day_named(first)?, day_named(last)?);
            let span = (last + 7 - first) % 7;
            Some((0..=span).map(|step| (first - 1 + step) % 7 + 1).collect())
        }
        _ => None,
    }
}

/// A day choice as weekday digits, and whether it means NSE's trading days:
/// `weekdays`, `weekends`, `every day`, `trading days`, a day name, a range
/// such as `mon-fri` or `monday to friday`, or a list of those.
fn days(text: &str) -> Option<(String, bool)> {
    let words = text.trim().trim_matches(',').trim();
    let words = ["every ", "on "]
        .iter()
        .find_map(|lead| words.strip_prefix(lead))
        .unwrap_or(words)
        .trim_start();
    match words {
        "day" | "days" | "daily" | "everyday" | "every day" | "all days" => {
            return Some((EVERY_DAY.into(), false))
        }
        "weekday" | "weekdays" => return Some(("12345".into(), false)),
        "weekend" | "weekends" => return Some(("67".into(), false)),
        "trading days" | "trading day" | "nse trading days" => {
            return Some((EVERY_DAY.into(), true))
        }
        _ => {}
    }
    let mut chosen = BTreeSet::new();
    for item in LIST.as_ref()?.split(words).filter(|item| !item.is_empty()) {
        chosen.extend(day_or_range(item)?);
    }
    let digits: String = chosen.iter().map(u32::to_string).collect();
    (!digits.is_empty()).then_some((digits, false))
}

/// How many minutes a count of units is; one when it is not said.
fn minutes(found: &Captures<'_>) -> Option<i64> {
    let count = match group(found, "count") {
        "" => 1,
        said => said.parse::<i64>().ok()?,
    };
    let unit = match group(found, "unit").chars().next()? {
        'h' => 60,
        'd' => 1440,
        _ => 1,
    };
    count.checked_mul(unit)
}

/// One run at `moment`, in IST, on the whole minute it is in or the next:
/// never earlier than asked.
fn once(moment: DateTime<Utc>) -> Option<Value> {
    let local = ist(moment);
    let whole = local.with_second(0)?.with_nanosecond(0)?;
    let at = if whole == local {
        whole
    } else {
        whole.checked_add_signed(Duration::minutes(1))?
    };
    Some(json!({"kind": "once", "at": at.format("%Y-%m-%d %H:%M").to_string()}))
}

fn delay(words: &str, now: DateTime<Utc>) -> Option<Value> {
    let found = DELAY.as_ref()?.captures(words)?;
    let wait = Duration::try_minutes(minutes(&found)?)?;
    // A wait longer than a lifetime is no time anybody meant.
    once(
        now.checked_add_signed(wait)
            .filter(|_| wait.num_days() < 36_500)?,
    )
}

/// A time as it is written between programs, with its own zone or in IST.
fn iso(words: &str) -> Option<Option<Value>> {
    let found = ISO.as_ref()?.captures(words)?;
    let read = || {
        let (date, clock) = (group(&found, "date"), group(&found, "clock"));
        let clock = match clock.len() {
            5 => format!("{}:00", clock),
            _ => clock.to_string(),
        };
        let written = format!("{} {}", date, clock);
        let local = NaiveDateTime::parse_from_str(&written, "%Y-%m-%d %H:%M:%S%.f").ok()?;
        let zone = match group(&found, "zone") {
            "" => "+0530".to_string(),
            "z" => "+0000".to_string(),
            zone => zone.replace(':', ""),
        };
        let zone: FixedOffset = zone.parse().ok()?;
        once(local.and_local_timezone(zone).single()?.with_timezone(&Utc))
    };
    Some(read())
}

fn timestamp(words: &str) -> Option<Value> {
    if let Some(read) = iso(words) {
        return read;
    }
    let found = DATE_AND_TIME.as_ref()?.captures(words)?;
    let at = clock(group(&found, "time"))?;
    let day: NaiveDate = group(&found, "date").parse().ok()?;
    Some(json!({"kind": "once", "at": format!("{} {}", day, at)}))
}

fn nearby(words: &str, now: DateTime<Utc>) -> Option<Value> {
    let found = NEARBY.as_ref()?.captures(words)?;
    let said = |name| group(&found, name);
    let at = clock(&format!("{}{}", said("time"), said("time2")))?;
    let today = ist(now).date();
    let day = if [said("before"), said("after")].contains(&"tomorrow") {
        today.succ_opt()?
    } else {
        today
    };
    Some(json!({"kind": "once", "at": format!("{} {}", day, at)}))
}

/// `words` without what `found` of them was.
fn without(words: &str, found: &Captures<'_>) -> String {
    let whole = found.get(0).map_or(0..0, |m| m.range());
    let left = format!("{}{}", &words[..whole.start], &words[whole.end..]);
    left.trim_matches([' ', ',']).to_string()
}

fn step(words: &str) -> Option<Value> {
    let found = STEP.as_ref()?.captures(words)?;
    let counted = found.name("count").is_some();
    if (!counted && !words.starts_with("every")) || group(&found, "unit").starts_with('d') {
        return None;
    }
    let rest = group(&found, "rest").trim_matches([' ', ',']);
    let (start, end, left) = match WINDOW.as_ref()?.captures(rest) {
        None => (ALL_DAY.0.into(), ALL_DAY.1.into(), rest.to_string()),
        Some(window) => (
            clock(group(&window, "start"))?,
            clock(group(&window, "end"))?,
            without(rest, &window),
        ),
    };
    let (on, trading) = match left.as_str() {
        "" => (EVERY_DAY.to_string(), false),
        left => days(left)?,
    };
    Some(json!({
        "kind": "interval",
        "at": start,
        "until": end,
        "every_minutes": minutes(&found)?,
        "days": on,
        "trading_days": trading,
    }))
}

fn day_and_time(words: &str) -> Option<Value> {
    let found = TIME_THEN_DAY
        .as_ref()?
        .captures(words)
        .or_else(|| DAY_THEN_TIME.as_ref()?.captures(words))?;
    let at = clock(group(&found, "time"))?;
    let spoken = group(&found, "days").trim_matches([' ', ',']);
    let (on, trading) = match spoken {
        "" if !words.starts_with("at ") => return None,
        "" => (EVERY_DAY.to_string(), false),
        spoken => days(spoken)?,
    };
    Some(json!({"kind": "daily", "at": at, "days": on, "trading_days": trading}))
}

/// `text` as a schedule's fields, or none when it is no schedule this reads.
/// `now` is for a delay, and for today and tomorrow.
pub fn read(text: &str, now: DateTime<Utc>) -> Option<Map<String, Value>> {
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut words = words.to_lowercase().trim_end_matches('.').to_string();
    let mut repeat = None;
    let counted = REPEAT.as_ref()?.captures(&words).map(|found| {
        repeat = found.get(1).and_then(|m| m.as_str().parse::<i64>().ok());
        without(&words, &found)
    });
    words = counted.unwrap_or(words);
    let trading = TRADING.as_ref()?.captures(&words);
    let on_trading_days = trading.is_some();
    let left = trading.map(|found| without(&words, &found));
    words = left.unwrap_or(words);
    if words.is_empty() {
        return None;
    }
    let found = if looks_like_cron(&words) {
        Some(json!({"kind": "cron", "cron": words}))
    } else {
        delay(&words, now)
            .or_else(|| timestamp(&words))
            .or_else(|| nearby(&words, now))
            .or_else(|| step(&words))
            .or_else(|| day_and_time(&words))
    };
    let Some(Value::Object(mut found)) = found else {
        return None;
    };
    if on_trading_days {
        found.insert("trading_days".into(), true.into());
    }
    if let Some(runs) = repeat {
        found.insert("repeat".into(), runs.into());
    }
    Some(found)
}
