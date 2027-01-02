//! A cron line: five fields, read in IST, checked and matched against a day
//! (the web's `services/agent/routine_cron.py`).
//!
//! `minute hour day-of-month month day-of-week`, as in a crontab. Each field
//! is `*`, a number, a range `a-b`, a step `*/n`, `a-b/n` or `a/n`, or a
//! comma list of those. Months take `JAN` to `DEC` and weekdays `SUN` to
//! `SAT` as well as numbers, where `0` and `7` are both Sunday. `L` in the
//! day of the month, alone or in its list, is the month's last day, whatever
//! its length. When both the day of the month and the weekday are restricted,
//! a day that matches either runs. Seconds, years, `W`, `#` and `@` macros
//! are refused, so the finest step is one minute.

use super::Said;
use chrono::{Datelike, NaiveDate, NaiveTime};
use std::collections::BTreeSet;

/// The values a field of a cron line allows, or the weekdays of a schedule.
pub type Numbers = BTreeSet<u32>;

pub const EXAMPLE: &str = "0 8 * * MON-FRI";

/// The most days each month has, February's in a leap year.
const LONGEST_MONTH: [u32; 12] = [31, 29, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];

const LAST_DAY: &str = "l";

/// One of the five fields: its name in a refusal, its bounds, and the names
/// its values may have, the first of which is `first`.
struct Field {
    name: &'static str,
    low: u32,
    high: u32,
    names: &'static [&'static str],
    first: u32,
}

const fn numbers(name: &'static str, low: u32, high: u32) -> Field {
    Field {
        name,
        low,
        high,
        names: &[],
        first: 0,
    }
}

const MINUTE: Field = numbers("minute", 0, 59);
const HOUR: Field = numbers("hour", 0, 23);
const MONTH_DAY: Field = numbers("day of the month", 1, 31);
const MONTH: Field = Field {
    names: &[
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ],
    first: 1,
    ..numbers("month", 1, 12)
};
const WEEKDAY: Field = Field {
    names: &["sun", "mon", "tue", "wed", "thu", "fri", "sat"],
    ..numbers("weekday", 0, 7)
};

/// A checked cron line, as the values each field allows.
///
/// As in a crontab, a day matches both day fields when either starts with
/// `*` (`*/2` included), and either of them otherwise.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CronRule {
    /// The line as it is kept: five fields, single spaces, names upper case.
    pub text: String,
    pub minutes: Numbers,
    pub hours: Numbers,
    pub month_days: Numbers,
    pub months: Numbers,
    /// 1 Monday to 7 Sunday.
    pub weekdays: Numbers,
    /// The day-of-month field starts with `*`.
    pub any_month_day: bool,
    /// The weekday field starts with `*`.
    pub any_weekday: bool,
    /// The day-of-month field holds `L`.
    pub last_day: bool,
}

impl CronRule {
    /// Whether a day must match the day of the month and the weekday, not
    /// either.
    pub fn both_days(&self) -> bool {
        self.any_month_day || self.any_weekday
    }

    pub fn every_month(&self) -> bool {
        self.months.len() == 12
    }

    pub fn every_month_day(&self) -> bool {
        self.month_days.len() == 31
    }

    pub fn every_weekday(&self) -> bool {
        self.weekdays.len() == 7
    }

    pub fn runs_on(&self, day: NaiveDate) -> bool {
        if !self.months.contains(&day.month()) {
            return false;
        }
        let is_last = day
            .succ_opt()
            .is_none_or(|next| next.month() != day.month());
        let by_date = self.month_days.contains(&day.day()) || (self.last_day && is_last);
        let by_weekday = self.weekdays.contains(&day.weekday().number_from_monday());
        if self.both_days() {
            by_date && by_weekday
        } else {
            by_date || by_weekday
        }
    }

    /// The days of the month it names that `month` has in some year.
    pub fn days_in(&self, month: u32) -> Vec<u32> {
        let (_, longest) = (1..)
            .zip(LONGEST_MONTH)
            .find(|(number, _)| *number == month)
            .unwrap_or_default();
        self.month_days.range(..=longest).copied().collect()
    }

    /// Whether some date, in some year, matches; 31 February never does.
    /// Every month has every weekday, and every date falls on every weekday
    /// in some year, so only the months and days of the month it allows can
    /// leave it no date.
    pub fn has_a_day(&self) -> bool {
        !self.both_days()
            || self.last_day
            || self.months.iter().any(|m| !self.days_in(*m).is_empty())
    }

    /// Its times on a day it runs, earliest first.
    pub fn times(&self) -> Vec<NaiveTime> {
        let of_hour = |hour: &u32| {
            let hour = *hour;
            let at = move |minute: &u32| NaiveTime::from_hms_opt(hour, *minute, 0);
            self.minutes.iter().filter_map(at)
        };
        self.hours.iter().flat_map(of_hour).collect()
    }
}

/// Whether `text` has the shape of a cron line, before its fields are
/// checked: five fields of cron characters, the minute and hour numbers or
/// `*`; or three to seven such fields with a `*` among them, so a line with a
/// field too many or too few is refused as a cron line rather than as words.
pub fn looks_like_cron(text: &str) -> bool {
    let fields: Vec<&str> = text.split_whitespace().collect();
    let of_cron = |f: &&str| {
        f.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"*,/-".contains(&b))
    };
    let starts = |f: &&str| f.starts_with(|c: char| c == '*' || c.is_ascii_digit());
    (3..=7).contains(&fields.len())
        && fields.iter().all(of_cron)
        && fields.iter().take(2).all(starts)
        && (fields.len() == 5 || text.contains('*'))
}

fn is_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

fn value(raw: &str, field: &Field) -> Said<u32> {
    let named = (field.first..)
        .zip(field.names)
        .find(|(_, name)| **name == raw);
    if let Some((number, _)) = named {
        return Ok(number);
    }
    if !is_digits(raw) {
        return Err(format!(
            "{} is not a {} in a cron line such as {}.",
            raw.to_uppercase(),
            field.name,
            EXAMPLE
        ));
    }
    let number = raw.parse().ok();
    number
        .filter(|n| (field.low..=field.high).contains(n))
        .ok_or_else(|| {
            format!(
                "The {} of a cron line is {} to {}, so {} is not one.",
                field.name,
                field.low,
                field.high,
                raw.parse::<u64>()
                    .map_or_else(|_| raw.to_string(), |n| n.to_string())
            )
        })
}

fn item(raw: &str, field: &Field) -> Said<Numbers> {
    let (span, step) = match raw.split_once('/') {
        Some((span, step)) => (span, Some(step)),
        None => (raw, None),
    };
    let word = |w: &str| !w.is_empty() && w.bytes().all(|b| b.is_ascii_alphanumeric());
    let ends = span.split_once('-');
    let is_range = ends.is_some_and(|(from, to)| word(from) && word(to));
    if !(span == "*" || word(span) || is_range) || !step.is_none_or(is_digits) {
        return Err(format!(
            "{} is not a {} in a cron line such as {}: use numbers, ranges like 1-5, \
             steps like */15 and lists like 1,15.",
            raw.to_uppercase(),
            field.name,
            EXAMPLE
        ));
    }
    // A step past any field leaves its first value.
    let by = step.map_or(1, |s| s.parse::<usize>().unwrap_or(usize::MAX));
    if by == 0 {
        return Err("A step in a cron line is at least 1, so /0 is not one.".into());
    }
    let (first, last) = match ends {
        _ if span == "*" => (field.low, field.high),
        Some((from, to)) => (value(from, field)?, value(to, field)?),
        None => {
            let first = value(span, field)?;
            (first, if step.is_some() { field.high } else { first })
        }
    };
    if last < first {
        return Err(format!(
            "A range in a cron line goes from low to high, so {} is not one.",
            raw.to_uppercase()
        ));
    }
    Ok((first..=last).step_by(by).collect())
}

fn values(raw: &str, field: &Field) -> Said<Numbers> {
    let mut found = Numbers::new();
    for part in raw.split(',') {
        if field.name != MONTH_DAY.name || part != LAST_DAY {
            found.extend(item(part, field)?);
        }
    }
    Ok(found)
}

/// `text` as a cron rule, or the sentence that says what is accepted.
pub fn parse(text: &str) -> Said<CronRule> {
    let line = text.to_lowercase();
    let fields: Vec<&str> = line.split_whitespace().collect();
    let [minute, hour, month_day, month, weekday] = fields[..] else {
        return Err(format!(
            "A cron line has five fields, minute hour day month weekday, such as {}.",
            EXAMPLE
        ));
    };
    Ok(CronRule {
        text: fields.join(" ").to_uppercase(),
        minutes: values(minute, &MINUTE)?,
        hours: values(hour, &HOUR)?,
        month_days: values(month_day, &MONTH_DAY)?,
        months: values(month, &MONTH)?,
        weekdays: values(weekday, &WEEKDAY)?
            .into_iter()
            .map(|day| if day == 0 { 7 } else { day })
            .collect(),
        any_month_day: month_day.starts_with('*'),
        any_weekday: weekday.starts_with('*'),
        last_day: month_day.split(',').any(|part| part == LAST_DAY),
    })
}
