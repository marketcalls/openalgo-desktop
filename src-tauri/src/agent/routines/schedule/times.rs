//! The times a schedule comes due.

use super::{from_ist, ist, Schedule, When};
use chrono::{DateTime, Duration, NaiveDate, NaiveTime, Timelike, Utc};

/// Whether NSE trades on a day.
pub type TradingDay<'a> = &'a dyn Fn(NaiveDate) -> bool;

/// How far back a due time is looked for; one later than this is missed
/// anyway.
const LOOKBACK_DAYS: i64 = 8;
/// How far ahead the next time is looked for: eight years, as 29 February
/// can be.
pub const LOOKAHEAD_DAYS: u64 = 8 * 366;

fn minute_of_day(at: NaiveTime) -> i64 {
    i64::from(at.hour() * 60 + at.minute())
}

/// The times of an interval on one day.
fn stepped(at: NaiveTime, until: NaiveTime, every: i64) -> Vec<NaiveTime> {
    let span = minute_of_day(until) - minute_of_day(at);
    (0..=span / every.max(1))
        .map(|index| at + Duration::minutes(every * index))
        .collect()
}

impl Schedule {
    /// The times of day it runs at, on a day it runs.
    fn times_of_day(&self) -> Vec<NaiveTime> {
        match &self.when {
            When::Once(moment) => vec![moment.time()],
            When::Daily { at, .. } => vec![*at],
            When::Interval {
                at, until, every, ..
            } => stepped(*at, *until, *every),
            When::Cron(rule) => rule.times(),
        }
    }

    fn runs_on(&self, day: NaiveDate) -> bool {
        use chrono::Datelike;
        match &self.when {
            When::Once(moment) => moment.date() == day,
            When::Daily { days, .. } | When::Interval { days, .. } => {
                days.contains(&day.weekday().number_from_monday())
            }
            When::Cron(rule) => rule.runs_on(day),
        }
    }

    /// Its times on one IST day, earliest first.
    fn times_on(&self, day: NaiveDate, trading_day: TradingDay<'_>) -> Vec<DateTime<Utc>> {
        if !self.runs_on(day) || (self.trading_days && !trading_day(day)) {
            return Vec::new();
        }
        self.times_of_day()
            .into_iter()
            .map(|at| from_ist(day.and_time(at)))
            .collect()
    }

    /// The newest time after `since` and no later than `now`. A repeating
    /// schedule looks back a week at most; a one-time schedule's single time
    /// is found however long ago it was.
    pub fn latest_due(
        &self,
        now: DateTime<Utc>,
        since: DateTime<Utc>,
        trading_day: TradingDay<'_>,
    ) -> Option<DateTime<Utc>> {
        if let When::Once(moment) = &self.when {
            return Some(from_ist(*moment)).filter(|at| since < *at && *at <= now);
        }
        let floor = since.max(now - Duration::days(LOOKBACK_DAYS));
        let first = ist(floor).date();
        // `iter_days().rev()` begins at the last day there is, not at this one.
        std::iter::successors(Some(ist(now).date()), NaiveDate::pred_opt)
            .take_while(|day| *day >= first)
            .find_map(|day| {
                let times = self.times_on(day, trading_day);
                times.into_iter().rev().find(|at| floor < *at && *at <= now)
            })
    }

    /// Each IST day from `first` to `last` with its times on it.
    pub fn days<'a>(
        &'a self,
        first: NaiveDate,
        last: NaiveDate,
        trading_day: TradingDay<'a>,
    ) -> impl Iterator<Item = (NaiveDate, Vec<DateTime<Utc>>)> + 'a {
        let (first, last) = match &self.when {
            When::Once(moment) => (first.max(moment.date()), last.min(moment.date())),
            _ => (first, last),
        };
        first
            .iter_days()
            .take_while(move |day| *day <= last)
            .map(move |day| (day, self.times_on(day, trading_day)))
    }

    /// The next `count` times after `after`.
    pub fn upcoming(
        &self,
        after: DateTime<Utc>,
        trading_day: TradingDay<'_>,
        count: usize,
    ) -> Vec<DateTime<Utc>> {
        let first = ist(after).date();
        let last = match &self.when {
            When::Once(moment) => Some(moment.date()),
            _ => first.checked_add_days(chrono::Days::new(LOOKAHEAD_DAYS)),
        };
        self.days(first, last.unwrap_or(first), trading_day)
            .flat_map(|(_, times)| times)
            .filter(|at| *at > after)
            .take(count)
            .collect()
    }

    /// Whether its one time has passed; never for one that comes again.
    pub fn has_passed(&self, now: DateTime<Utc>) -> bool {
        matches!(&self.when, When::Once(moment) if from_ist(*moment) <= now)
    }

    /// Whether it matches some date; a cron line for 31 February never does.
    pub fn has_dates(&self) -> bool {
        match &self.when {
            When::Cron(rule) => rule.has_a_day(),
            _ => true,
        }
    }

    /// How many times it comes due on a day it runs.
    pub fn busiest_day(&self) -> usize {
        self.times_of_day().len()
    }

    /// The fewest minutes between two of its times on one day; none when it
    /// comes due once a day.
    pub fn shortest_gap_minutes(&self) -> Option<i64> {
        let minutes: Vec<i64> = self.times_of_day().into_iter().map(minute_of_day).collect();
        minutes.windows(2).map(|pair| pair[1] - pair[0]).min()
    }
}
