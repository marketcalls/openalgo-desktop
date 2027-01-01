//! Keeping the last few trading sessions of a run of candles (the web's
//! `services/agent/tools/trading_sessions.py`).
//!
//! A chart, a history read and the instrument card's intraday strip keep
//! "the last N sessions" the same way: by the IST date of each bar, whatever
//! the calendar did between them. So the last week of dates with one session
//! is the latest session that traded, also on a Monday before the open, and a
//! holiday in the range never counts as one.

use crate::agent::contract::tool::ToolOutcome;
use crate::agent::tools::market::normalise::refuse;
use crate::agent::tools::market::IST;
use crate::agent::tools::numbers::as_number;
use crate::agent::tools::values::py_repr;
use chrono::{DateTime, NaiveDate};
use serde_json::Value;
use std::collections::BTreeSet;

/// Most trading sessions `sessions` may keep.
pub const MAX_SESSIONS: usize = 60;

/// `sessions` as a tool was given it, checked to 1 to [`MAX_SESSIONS`];
/// `None` when it was left out.
pub fn session_count(sessions: Option<&Value>) -> Result<Option<usize>, ToolOutcome> {
    let Some(asked) = sessions.filter(|v| !v.is_null()) else {
        return Ok(None);
    };
    as_number(asked)
        .filter(|n| n.fract() == 0.0 && (1.0..=MAX_SESSIONS as f64).contains(n))
        .map(|n| Some(n as usize))
        .ok_or_else(|| {
            refuse(
                "sessions",
                &format!(
                    "{} is not a whole number between 1 and {}.",
                    py_repr(asked),
                    MAX_SESSIONS
                ),
                "Pass an integer in that range, or leave it out to keep the whole range.",
            )
        })
}

/// The IST trading date of a bar time in UTC epoch seconds.
pub fn session_of(seconds: i64) -> Option<NaiveDate> {
    DateTime::from_timestamp(seconds, 0).map(|t| t.with_timezone(&IST).date_naive())
}

/// The items of the last `count` IST sessions among them, in their order.
/// One whose time `seconds_of` cannot read belongs to no session and is
/// dropped.
pub fn last_sessions<T>(
    items: Vec<T>,
    count: usize,
    seconds_of: impl Fn(&T) -> Option<i64>,
) -> Vec<T> {
    let day_of = |item: &T| seconds_of(item).and_then(session_of);
    let days: BTreeSet<NaiveDate> = items.iter().filter_map(day_of).collect();
    let Some(oldest) = days.iter().nth(days.len().saturating_sub(count)).copied() else {
        return Vec::new();
    };
    items
        .into_iter()
        .filter(|item| day_of(item).is_some_and(|day| day >= oldest))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use serde_json::json;

    fn at(month: u32, day: u32, hour: u32, minute: u32) -> i64 {
        IST.with_ymd_and_hms(2026, month, day, hour, minute, 0)
            .single()
            .map_or(0, |t| t.timestamp())
    }

    /// Thursday, Friday and the Monday after a weekend: two sessions are
    /// Friday and Monday, not the last two calendar days.
    #[test]
    fn sessions_are_the_days_that_traded() {
        let bars = vec![
            at(10, 8, 15, 15),
            at(10, 9, 9, 15),
            at(10, 9, 15, 25),
            at(10, 12, 9, 15),
        ];
        let kept = last_sessions(bars.clone(), 2, |t| Some(*t));
        assert_eq!(kept, bars[1..]);
        assert_eq!(last_sessions(bars.clone(), 1, |t| Some(*t)), bars[3..]);
        assert_eq!(last_sessions(bars.clone(), 60, |t| Some(*t)), bars);
    }

    /// An MCX bar at 23:00 IST is 17:30 UTC the same day, and one at 00:05
    /// IST is the day before in UTC: the session is the Indian date.
    #[test]
    fn a_session_is_an_indian_date() {
        assert_eq!(
            session_of(at(10, 9, 23, 0)),
            NaiveDate::from_ymd_opt(2026, 10, 9)
        );
        assert_eq!(
            session_of(at(10, 10, 0, 5)),
            NaiveDate::from_ymd_opt(2026, 10, 10)
        );
    }

    #[test]
    fn a_bar_without_a_time_belongs_to_no_session() {
        let bars = vec![None, Some(at(10, 9, 9, 15))];
        assert_eq!(last_sessions(bars, 1, |t| *t), vec![Some(at(10, 9, 9, 15))]);
        assert!(last_sessions(vec![None::<i64>], 1, |t| *t).is_empty());
    }

    #[test]
    fn the_count_is_a_whole_number_from_1_to_60() {
        assert_eq!(session_count(None), Ok(None));
        assert_eq!(session_count(Some(&json!(null))), Ok(None));
        assert_eq!(session_count(Some(&json!(5))), Ok(Some(5)));
        assert_eq!(session_count(Some(&json!("60"))), Ok(Some(60)));
        for bad in [json!(0), json!(61), json!(2.5), json!("two"), json!(true)] {
            assert!(session_count(Some(&bad)).is_err(), "{}", bad);
        }
        let refused = session_count(Some(&json!(0)))
            .err()
            .map(|r| r.text().to_string());
        assert_eq!(
            refused.as_deref(),
            Some("The 'sessions' argument is invalid: 0 is not a whole number between 1 and 60. Pass an integer in that range, or leave it out to keep the whole range.")
        );
    }
}
