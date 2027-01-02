//! A time cell read as seconds, and times written as text or for an axis.
//! A time that names no zone is in IST, as every read of OpenAlgo is.

use crate::agent::indicators::json::Json;
use crate::agent::tools::market::IST;
use crate::agent::tools::values::Pattern;
use chrono::{DateTime, Datelike, NaiveDate, NaiveDateTime, TimeZone, Timelike};
use chrono_tz::Tz;

/// A date, a month, or a moment as ISO text.
static ISO: Pattern = Pattern::new(
    r"^(\d{4}-\d{2}(?:-\d{2})?)(?:[ T](\d{2}:\d{2})(:\d{2})?(?:[.,](\d+))?(Z|[+-]\d{2}(?::?\d{2})?)?)?$",
);
/// Whether a cell looks like an ISO date at all.
static ISO_LIKE: Pattern =
    Pattern::new(r"^\d{4}-\d{2}(?:-\d{2})?(?:[ T]\d{2}:\d{2}(?::\d{2})?.*)?$");
/// Order and trade books carry the broker's own clock, in IST: AngelOne's
/// `17-Dec-2025 10:54:03`, Flattrade's `09:41:01 17-12-2025`.
const BOOK_TIMES: [&str; 3] = [
    "%d-%b-%Y %H:%M:%S",
    "%H:%M:%S %d-%m-%Y",
    "%d-%m-%Y %H:%M:%S",
];
/// A month as filings and shareholding patterns name it: `Mar 2026`.
const MONTHS: [&str; 2] = ["%d %B %Y", "%d %B-%Y"];
/// The latest day of a month its first trading day falls on.
const FIRST_TRADING_DAY_BY: u32 = 7;
const DAILY_SECONDS: f64 = 20.0 * 3600.0;

/// How far apart a run of times is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Month,
    Day,
    Moment,
}

pub fn looks_iso(text: &str) -> bool {
    ISO_LIKE.is_match(text)
}

/// `seconds` as an IST moment.
pub fn ist(seconds: f64) -> DateTime<Tz> {
    let micros = (seconds * 1e6).round_ties_even() as i64;
    DateTime::from_timestamp_micros(micros)
        .unwrap_or_default()
        .with_timezone(&IST)
}

fn in_ist(moment: NaiveDateTime) -> Option<f64> {
    let at = IST.from_local_datetime(&moment).single()?;
    Some(at.timestamp_micros() as f64 / 1e6)
}

/// A time cell as UTC epoch seconds, or none when it is not one. An epoch
/// may be in seconds or milliseconds.
pub fn seconds_of(cell: &Json) -> Option<f64> {
    match cell {
        Json::Int(n) => epoch(*n as f64),
        Json::Num(n) => epoch(*n),
        Json::Str(text) => of_text(text.trim()),
        _ => None,
    }
}

fn epoch(number: f64) -> Option<f64> {
    if !number.is_finite() {
        return None;
    }
    let seconds = if number > 1e12 {
        number / 1000.0
    } else {
        number
    };
    (seconds > 1e8).then_some(seconds)
}

fn of_text(text: &str) -> Option<f64> {
    if looks_iso(text) {
        return of_iso(text);
    }
    let first = format!("01 {text}");
    let booked = BOOK_TIMES
        .iter()
        .filter_map(|p| NaiveDateTime::parse_from_str(text, p).ok());
    let months = MONTHS
        .iter()
        .filter_map(|p| NaiveDate::parse_from_str(&first, p).ok())
        .filter_map(|day| day.and_hms_opt(0, 0, 0));
    booked
        .chain(months)
        // A two-digit year is text, never the year 26. Nor is `Mar-2026` the
        // year -2026: chrono lets the space of `%B %Y` match nothing and then
        // reads the dash as a minus.
        .find(|moment| moment.year() >= 1000)
        .and_then(in_ist)
}

fn of_iso(text: &str) -> Option<f64> {
    let found = ISO.captures(text)?;
    let part = |n: usize| found.get(n).map(|m| m.as_str());
    let day = part(1)?;
    let day = match day.len() {
        7 if part(2).is_some() => return None,
        7 => format!("{day}-01"),
        _ => day.to_string(),
    };
    let clock = format!("{}{}", part(2).unwrap_or("00:00"), part(3).unwrap_or(":00"));
    let moment =
        NaiveDateTime::parse_from_str(&format!("{day} {clock}"), "%Y-%m-%d %H:%M:%S").ok()?;
    let fraction = part(4).map_or(0.0, |digits| {
        let micros: String = digits.chars().take(6).collect();
        format!("0.{micros}").parse().unwrap_or(0.0)
    });
    let whole = match part(5) {
        None => in_ist(moment)?,
        Some(zone) => moment.and_utc().timestamp() as f64 - offset_seconds(zone)?,
    };
    Some(whole + fraction)
}

/// `Z`, `+05`, `+0530` or `+05:30` in seconds.
fn offset_seconds(zone: &str) -> Option<f64> {
    if zone == "Z" {
        return Some(0.0);
    }
    let digits: String = zone.chars().filter(char::is_ascii_digit).collect();
    let hours: f64 = digits.get(..2)?.parse().ok()?;
    let minutes: f64 = digits
        .get(2..4)
        .map_or(Some(0.0), |minutes| minutes.parse().ok())?;
    let sign = if zone.starts_with('-') { -1.0 } else { 1.0 };
    Some(sign * (hours * 3600.0 + minutes * 60.0))
}

/// Whether times are whole months, whole days or moments within a day.
pub fn step(seconds: &[f64]) -> Step {
    let moments: Vec<DateTime<Tz>> = seconds.iter().map(|s| ist(*s)).collect();
    if monthly(&moments) {
        return Step::Month;
    }
    let apart = match (seconds.first(), seconds.last()) {
        (Some(first), Some(last)) if seconds.len() > 1 => {
            (last - first) / (seconds.len() - 1) as f64
        }
        _ => f64::INFINITY,
    };
    if one_clock(&moments) && apart >= DAILY_SECONDS {
        Step::Day
    } else {
        Step::Moment
    }
}

fn one_clock(moments: &[DateTime<Tz>]) -> bool {
    moments
        .windows(2)
        .all(|w| (w[0].hour(), w[0].minute()) == (w[1].hour(), w[1].minute()))
}

/// One bar a month at one clock time, each dated within its month's first
/// days: a broker dates a monthly bar on the month's first trading day,
/// which a weekend and a holiday can push past the 1st.
fn monthly(moments: &[DateTime<Tz>]) -> bool {
    let month = |m: &DateTime<Tz>| m.year() * 12 + m.month0() as i32;
    moments.len() > 1
        && one_clock(moments)
        && moments.iter().all(|m| m.day() <= FIRST_TRADING_DAY_BY)
        && moments.windows(2).all(|w| month(&w[1]) > month(&w[0]))
}

/// A time as text reads it: a month, a date, or a date and an IST clock.
pub fn label(seconds: f64, step: Step) -> String {
    let pattern = match step {
        Step::Month => "%b %Y",
        Step::Day => "%Y-%m-%d",
        Step::Moment => "%Y-%m-%d %H:%M",
    };
    ist(seconds).format(pattern).to_string()
}

/// Times for a chart's axis: `2025-11`, `2026-12-07`, or an ISO moment that
/// names its offset, which a browser would else read in its own zone.
pub fn axis_labels(seconds: &[f64]) -> Vec<String> {
    let pattern = match step(seconds) {
        Step::Month => "%Y-%m",
        Step::Day => "%Y-%m-%d",
        Step::Moment => "%Y-%m-%dT%H:%M:%S%:z",
    };
    seconds
        .iter()
        .map(|s| ist(*s).format(pattern).to_string())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 17 December 2026 10:54:03 IST is 05:24:03 UTC.
    const AT: f64 = 1_797_485_043.0;

    #[test]
    fn a_time_is_read_however_the_read_wrote_it() {
        for text in [
            "17-Dec-2026 10:54:03",
            "10:54:03 17-12-2026",
            "17-12-2026 10:54:03",
            "2026-12-17 10:54:03",
            "2026-12-17T10:54:03+05:30",
            "2026-12-17T05:24:03Z",
            "2026-12-17T05:24:03+00",
        ] {
            assert_eq!(seconds_of(&Json::str(text)), Some(AT), "{text}");
        }
        assert_eq!(seconds_of(&Json::Int(1_797_485_043)), Some(AT));
        assert_eq!(seconds_of(&Json::Int(1_797_485_043_000)), Some(AT));
        // 1 March 2026 00:00 IST.
        for text in ["2026-03", "Mar 2026", "Mar-2026", "March 2026"] {
            assert_eq!(
                seconds_of(&Json::str(text)),
                Some(1_772_303_400.0),
                "{text}"
            );
        }
        for text in [
            "INFY",
            "",
            "2026-13-40",
            "2026-12-17 25:00",
            "17-12-2026",
            "17-Dec-26 10:54:03",
            "Mar 26",
        ] {
            assert_eq!(seconds_of(&Json::str(text)), None, "{text}");
        }
        assert_eq!(seconds_of(&Json::Int(250)), None);
    }

    #[test]
    fn a_run_of_times_is_months_days_or_moments() {
        let read = |all: [&str; 3]| all.map(|t| seconds_of(&Json::str(t)).unwrap_or(0.0));
        // The first trading day of October 2026, November and December.
        let months = read(["2026-10-01", "2026-11-02", "2026-12-01"]);
        assert_eq!(step(&months), Step::Month);
        assert_eq!(axis_labels(&months), ["2026-10", "2026-11", "2026-12"]);
        let days = read(["2026-12-14", "2026-12-15", "2026-12-16"]);
        assert_eq!(step(&days), Step::Day);
        assert_eq!(label(days[0], Step::Day), "2026-12-14");
        let bars = read(["2026-12-14 09:15", "2026-12-14 09:20", "2026-12-14 09:25"]);
        assert_eq!(step(&bars), Step::Moment);
        assert_eq!(axis_labels(&bars)[0], "2026-12-14T09:15:00+05:30");
    }
}
