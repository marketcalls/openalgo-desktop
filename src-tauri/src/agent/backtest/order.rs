//! What a backtest is asked to run: the script, its instrument, its days and
//! its money.

use super::limits;
use chrono::{Days, NaiveDate, NaiveTime, TimeZone};
use chrono_tz::Asia::Kolkata;
use serde_json::{json, Value};

/// The most a strategy may be given to trade with (the web's `MAX_CAPITAL`).
pub const MAX_CAPITAL: f64 = 1e12;

/// Bars before the start, so that the indicators are ready on the first day.
const WARM_UP_BARS: i64 = 600;
const DAILY_WARM_UP_DAYS: i64 = 800;
/// What a weekly or monthly series a strategy reads begins earlier.
const LONGER_WARM_UP_DAYS: i64 = 3650;
const SESSION_MINUTES: i64 = 375;

/// One backtest, its arguments checked.
#[derive(Debug, Clone, PartialEq)]
pub struct Order {
    pub code: String,
    pub symbol: String,
    pub exchange: String,
    pub interval: String,
    /// The days it trades, both included.
    pub start: NaiveDate,
    pub end: NaiveDate,
    pub capital: f64,
    /// What one order trades, in the strategy's own unit.
    pub size: Option<f64>,
    /// Whether the app's charges are worked out on its trades.
    pub charges: bool,
    /// The index it is compared with.
    pub benchmark: Option<String>,
}

impl Order {
    /// The job as `src/runner/backtest.ts` reads it. `facts` is what the app
    /// knows of the instrument, as the chart's own run gets it.
    pub fn to_json(&self, facts: Value) -> Value {
        json!({
            "script": self.code,
            "symbol": self.symbol,
            "exchange": self.exchange,
            "interval": self.interval,
            "from": self.first_moment(),
            "to": moment(self.end.checked_add_days(Days::new(1)).unwrap_or(self.end)) - 1,
            "capital": self.capital,
            "size": self.size,
            "facts": facts,
        })
    }

    /// When its first day begins in India, in epoch milliseconds.
    pub fn first_moment(&self) -> i64 {
        moment(self.start)
    }

    /// The days from its first to its last.
    pub fn days(&self) -> i64 {
        (self.end - self.start).num_days()
    }

    /// Whether its bars are shorter than a day.
    pub fn is_intraday(&self) -> bool {
        limits::minutes(&self.interval).is_some()
    }
}

fn moment(day: NaiveDate) -> i64 {
    Kolkata
        .from_local_datetime(&day.and_time(NaiveTime::MIN))
        .single()
        .map_or(0, |at| at.timestamp_millis())
}

/// Calendar days of bars read before the start (the web's `warm_up_days`).
pub fn warm_up_days(interval: &str) -> i64 {
    match limits::minutes(interval) {
        Some(minutes) => {
            let per_session = (SESSION_MINUTES / minutes).max(1);
            let sessions = WARM_UP_BARS.div_euclid(per_session)
                + i64::from(WARM_UP_BARS.rem_euclid(per_session) > 0)
                + 2;
            sessions * 7 / 5 + 5
        }
        None if interval == "D" => DAILY_WARM_UP_DAYS,
        None => LONGER_WARM_UP_DAYS,
    }
}
