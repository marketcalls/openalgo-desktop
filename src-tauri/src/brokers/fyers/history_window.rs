//! Which days of history Fyers serves (its "Plans & Limits" page, checked
//! 2026-12-23), so a chart that asks for more shows what there is.
//!
//! | Candles | Standard | Prime |
//! | --- | --- | --- |
//! | Daily | the last 5 years | NSE from 1 Jan 1998, BSE from 28 May 2019 |
//! | Intraday | the last year | NSE from 4 Dec 2017, BSE from 28 May 2019 |
//! | Seconds | none | the last 30 days (`data::effective_range`) |
//!
//! Fyers refuses a request that starts before what the plan holds, and one
//! refused chunk fails a whole history (marketcalls/openalgo-desktop#261).
//! So nothing is asked for before Prime's first day; the days every plan
//! holds are asked for first; and the older ones after them, newest first,
//! until Fyers refuses one. The trader's plan is not asked for: it stays
//! Standard on Broker Configuration until changed, and a Prime trader who
//! left it so would lose the older years.
//!
//! Fyers says "last 5 years" on that page and "from 2021", reset every
//! year, elsewhere. A chunk that straddles the real edge would be refused
//! with the days it should have held, so the older days are cut at both
//! readings: five years back, and 1 January of that year.

use crate::brokers::common::history::chunks;
use chrono::{Datelike, Days, Months, NaiveDate};

/// The requests of one history, each an inclusive range of days.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Requests {
    /// The days every plan holds, oldest first: a refusal fails the history.
    pub served: Vec<(NaiveDate, NaiveDate)>,
    /// Older days, newest first: a refusal is the end of what the plan
    /// holds.
    pub older: Vec<(NaiveDate, NaiveDate)>,
}

/// Candles of one length, as Fyers' page groups them.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Length {
    Daily,
    Intraday,
    Seconds,
}

impl Length {
    fn of(resolution: &str) -> Self {
        if resolution == "1D" {
            Self::Daily
        } else if resolution.ends_with('S') {
            Self::Seconds
        } else {
            Self::Intraday
        }
    }
}

/// The first day Fyers has any candles of `length` for on `exchange`
/// (Prime's); None where the page names none.
fn first_day(exchange: &str, length: Length) -> Option<NaiveDate> {
    let (y, m, d) = match (exchange, length) {
        ("NSE" | "NFO" | "NSE_INDEX", Length::Daily) => (1998, 1, 1),
        ("NSE" | "NFO" | "NSE_INDEX", Length::Intraday) => (2017, 12, 4),
        ("BSE" | "BFO" | "BSE_INDEX", Length::Daily | Length::Intraday) => (2019, 5, 28),
        _ => return None,
    };
    NaiveDate::from_ymd_opt(y, m, d)
}

/// The requests for `start..=end` on `today`, at most `chunk_days` days each.
pub(super) fn requests(
    exchange: &str,
    resolution: &str,
    chunk_days: i64,
    (start, end): (NaiveDate, NaiveDate),
    today: NaiveDate,
) -> Requests {
    let length = Length::of(resolution);
    let start = first_day(exchange, length).map_or(start, |first| start.max(first));
    let years = match length {
        Length::Daily => 5,
        Length::Intraday => 1,
        Length::Seconds => {
            return Requests {
                served: chunks(start, end, chunk_days),
                older: Vec::new(),
            }
        }
    };
    let back = today.checked_sub_months(Months::new(12 * years));
    let rolling = back.map_or(start, |d| d + Days::new(1));
    let calendar = back.and_then(|d| d.with_ordinal(1)).unwrap_or(start);
    let newest_first = |from: NaiveDate, to: NaiveDate| {
        let mut out = chunks(from, to.min(end), chunk_days);
        out.reverse();
        out
    };
    let mut older = newest_first(start.max(calendar), rolling - Days::new(1));
    older.extend(newest_first(start, calendar - Days::new(1)));
    Requests {
        served: chunks(start.max(rolling), end, chunk_days),
        older,
    }
}

#[cfg(test)]
mod tests;
