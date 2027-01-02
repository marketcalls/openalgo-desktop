//! The runs ahead of an automation, as the clock will start them: the next
//! few for its card, and a week of them for the calendar (the web's
//! `routines.run_days` and `routine_calendar.py`).
//!
//! The times past its daily limit are told apart, as skipped; they do not
//! count down the runs it has left. Of one that reads a page first none is:
//! which of its runs will ask the bot is not known ahead.

use super::schedule::{ist, Said, Schedule, TradingDay, LOOKAHEAD_DAYS};
use super::store::{shown, Fields, Routine};
use chrono::{DateTime, Days, Duration, NaiveDate, Utc};
use serde_json::{json, Value};

/// The most days the calendar shows at once.
const MOST_DAYS: i64 = 7;
/// The most times it gives of one automation on one day; an automation of
/// every minute is drawn as one band.
const TIMES_SHOWN: usize = 24;
/// How far ahead it looks.
const FURTHEST_DAYS: i64 = 366;
const WHICH_DAYS: &str =
    "Ask for 1 to 7 days from a start date, YYYY-MM-DD, within a year of today.";

/// The times of an automation on one IST day after now.
#[derive(Debug, PartialEq, Eq)]
pub struct DayRuns {
    pub day: NaiveDate,
    /// Those it starts.
    pub starting: Vec<DateTime<Utc>>,
    /// Those past its daily limit.
    pub skipped: Vec<DateTime<Utc>>,
}

/// An automation's schedule with what the clock counts beside it.
#[derive(Clone, Copy)]
struct Planned<'a> {
    schedule: &'a Schedule,
    /// The runs it has left; none for no end.
    left: Option<i64>,
    /// None for no limit.
    per_day: Option<i64>,
    used_today: i64,
}

impl<'a> Planned<'a> {
    /// Each day from `first` to `last` on which it has times after now.
    /// `first` is today where the runs left are counted.
    fn days(
        self,
        first: NaiveDate,
        last: NaiveDate,
        now: DateTime<Utc>,
        trading_day: TradingDay<'a>,
    ) -> impl Iterator<Item = DayRuns> + 'a {
        let today = ist(now).date();
        let mut left = self.left;
        let mut days = self.schedule.days(first, last, trading_day);
        std::iter::from_fn(move || loop {
            if left.is_some_and(|left| left <= 0) {
                return None;
            }
            let (day, mut starting) = days.next()?;
            starting.retain(|at| *at > now);
            let used = if day == today { self.used_today } else { 0 };
            let room = self.per_day.map_or(starting.len(), |limit| {
                usize::try_from(limit - used).unwrap_or(0)
            });
            let mut skipped = starting.split_off(room.min(starting.len()));
            if let Some(left) = &mut left {
                let runs = usize::try_from(*left).unwrap_or(0);
                if starting.len() >= runs {
                    starting.truncate(runs);
                    skipped.clear();
                }
                *left -= i64::try_from(starting.len()).unwrap_or(0);
            }
            if !(starting.is_empty() && skipped.is_empty()) {
                return Some(DayRuns {
                    day,
                    starting,
                    skipped,
                });
            }
        })
    }
}

/// The runs a day it may start, where that says anything of its times.
fn per_day(fields: &Fields) -> Option<i64> {
    fields.check.is_none().then_some(fields.ai_runs_per_day)
}

/// The next `count` runs of an automation; of one that is off, those it
/// would start if it were turned on now.
pub fn next_runs(
    routine: &Routine,
    used_today: i64,
    count: usize,
    now: DateTime<Utc>,
    trading_day: TradingDay<'_>,
) -> Vec<DateTime<Utc>> {
    let fields = &routine.fields;
    let Some(schedule) = &fields.schedule else {
        return Vec::new();
    };
    let left = match routine.runs_left {
        Some(0) if !fields.enabled => super::store::repeats(fields),
        left => left,
    };
    let planned = Planned {
        schedule,
        left,
        per_day: per_day(fields),
        used_today,
    };
    let today = ist(now).date();
    let last = today.checked_add_days(Days::new(LOOKAHEAD_DAYS));
    planned
        .days(today, last.unwrap_or(today), now, trading_day)
        .flat_map(|day| day.starting)
        .take(count)
        .collect()
}

/// The days a request for the calendar asks for: the first, and the last.
pub fn span(
    start: Option<&str>,
    days: Option<&str>,
    now: DateTime<Utc>,
) -> Said<(NaiveDate, NaiveDate)> {
    let refused = || WHICH_DAYS.to_string();
    let start = start.and_then(|text| NaiveDate::parse_from_str(text, "%Y-%m-%d").ok());
    let start = start.ok_or_else(refused)?;
    let days: i64 = days.unwrap_or("7").parse().map_err(|_| refused())?;
    let today = ist(now).date();
    let near = (today - Duration::days(MOST_DAYS)..=today + Duration::days(FURTHEST_DAYS))
        .contains(&start);
    if !(1..=MOST_DAYS).contains(&days) || !near {
        return Err(refused());
    }
    Ok((start, start + Duration::days(days - 1)))
}

/// An automation's days from `start` to `last`, for the calendar; none of
/// one that is off.
pub fn calendar(
    routine: &Routine,
    used_today: i64,
    (start, last): (NaiveDate, NaiveDate),
    now: DateTime<Utc>,
    trading_day: TradingDay<'_>,
) -> Vec<Value> {
    let fields = &routine.fields;
    let Some(schedule) = fields.schedule.as_ref().filter(|_| fields.enabled) else {
        return Vec::new();
    };
    let planned = Planned {
        schedule,
        left: routine.runs_left,
        per_day: per_day(fields),
        used_today,
    };
    let today = ist(now).date();
    // The runs it has left are counted from today on.
    let first = match planned.left {
        Some(_) => today,
        None => start.max(today),
    };
    planned
        .days(first, last, now, trading_day)
        .filter(|day| day.day >= start)
        .map(|day| {
            json!({
                "routine_id": routine.id,
                "date": day.day.to_string(),
                "times": day.starting.iter().take(TIMES_SHOWN).map(|at| shown(Some(*at)))
                    .collect::<Vec<_>>(),
                "count": day.starting.len(),
                "last": shown(day.starting.last().copied()),
                "skipped": day.skipped.len(),
                "skipped_from": shown(day.skipped.first().copied()),
                "skipped_until": shown(day.skipped.last().copied()),
            })
        })
        .collect()
}
