//! Candles from Nubra's Market Data V2 timeseries API (web
//! `api/history_v2.py`, openalgo#2928).
//!
//! What the service does beyond its documentation was measured by the web on 23
//! December 2026: 1 minute candles reach back at least a year and daily ones to
//! 2015, a request may hold 180 days of 1 minute candles, and 1 second candles
//! exist for about the last week, at most one hour of them in a request. An
//! answer must be ready within Nubra's ten seconds, which the windows below
//! leave room for.
//!
//! * Open interest is a request of its own. Asked for together with prices,
//!   Nubra adds candles without trades and changes the open and low of some
//!   that traded (GOLDM 5m on 21 December 2026 at 09:00).
//! * A window that cannot be read fails the whole history: a gap in it looks
//!   like a time without trades.
//! * Prices are paise and stamps nanoseconds; a daily candle is stamped at
//!   midnight UTC. Candles outside the session are left out by the history
//!   service (`Broker::history_session_bar_seconds`).

use super::market_data_v2::{
    not_in_master, read, resolve, stated_error, unreadable, Answer, Instrument, InstrumentId,
    TIMESERIES,
};
use super::{session_expired, NubraBroker, TIMEFRAME_MAP};
use crate::brokers::common::book_read::whole;
use crate::brokers::common::history::SessionReader;
use crate::brokers::common::outcome;
use crate::brokers::common::ratelimit::{Budget, Limits, Rolling, BUSY_MESSAGE};
use crate::brokers::types::*;
use crate::error::{AppError, Result};
use chrono::{DateTime, Duration, NaiveDate, NaiveTime, Utc};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};

/// One request's part of a history: from the first instant up to, and not
/// including, the second.
type Window = (DateTime<Utc>, DateTime<Utc>);

const PRICES: [&str; 4] = ["openPrice", "highPrice", "lowPrice", "closePrice"];

/// History requests Nubra takes a minute, a future's open interest included.
const REQUESTS_PER_MINUTE: u32 = 60;
/// Requests after which a history counts as long.
const LONG_HISTORY: u32 = 25;
/// How long one request of a history waits for its turn at most. A full
/// minute has room again after that.
const TURN_WAIT: std::time::Duration = std::time::Duration::from_secs(60);

/// Sessions in a row without a candle after which a 1 second history stops:
/// Nubra keeps about five, and a year of them would be over 1,700 requests.
const EMPTY_SESSIONS_BEFORE_STOP: usize = 5;
/// Days whose sessions are read from the market calendar at a time.
const CALENDAR_DAYS: usize = 31;

/// The history requests of a minute, shared by every chart and by the open
/// interest of futures.
pub(super) fn request_budget() -> Budget {
    Budget::new(Limits {
        windows: vec![Rolling::per_minute(REQUESTS_PER_MINUTE)],
        per_day: None,
    })
}

/// Wait for a history's next request, `sent` having gone before it. A history
/// leaves room for the open interest of quotes (55 of the 60 a minute are its
/// at most), and a long one for other charts too (45).
async fn turn(budget: &Budget, sent: u32) -> Result<()> {
    let mut limits = budget.limits();
    let left_free = if sent < LONG_HISTORY { 12 } else { 4 };
    for w in &mut limits.windows {
        w.max -= w.max / left_free;
    }
    let deadline = tokio::time::Instant::now() + TURN_WAIT;
    budget
        .acquire_under(&limits, None, deadline)
        .await
        .map_err(|denied| {
            tracing::warn!("A Nubra history request found no turn: {:?}", denied);
            outcome::busy(BUSY_MESSAGE)
        })
}

/// Days of candles asked for in one request. Daily and longer ones fit in one.
fn window_days(interval: &str) -> i64 {
    match interval {
        "1m" | "2m" | "3m" => 60,
        "5m" => 180,
        "15m" | "30m" | "1h" => 365,
        _ => 10_000,
    }
}

/// The days from `start` to `end`, both included, as one window per request,
/// oldest first. Nothing is asked of the future. No session falls on both
/// sides of midnight UTC, which is 05:30 IST.
fn split_days(interval: &str, start: NaiveDate, end: NaiveDate, now: DateTime<Utc>) -> Vec<Window> {
    let midnight = |day: NaiveDate| day.and_time(NaiveTime::MIN).and_utc();
    let stop = midnight(end) + Duration::days(1);
    let mut at = midnight(start);
    let mut windows = Vec::new();
    while at < stop.min(now) {
        let until = (at + Duration::days(window_days(interval))).min(stop);
        windows.push((at, until));
        at = until;
    }
    windows
}

/// One-hour windows over a session (open and close in epoch seconds), oldest
/// first: the most 1 second candles a request holds.
fn session_hours((open, close): (i64, i64), now: DateTime<Utc>) -> Vec<Window> {
    let (Some(mut at), Some(close)) = (
        DateTime::from_timestamp(open, 0),
        DateTime::from_timestamp(close, 0),
    ) else {
        return Vec::new();
    };
    let mut windows = Vec::new();
    while at < close.min(now) {
        let until = (at + Duration::hours(1)).min(close);
        windows.push((at, until));
        at = until;
    }
    windows
}

/// The sessions of `days`, in their order; a day without one is left out, and
/// a calendar that cannot be read is an error, as a window is. The calendar is
/// a database, so it is read off the runtime.
async fn sessions_of(days: Vec<NaiveDate>, session: SessionReader) -> Result<Vec<(i64, i64)>> {
    let read = move || -> Result<Vec<(i64, i64)>> {
        days.into_iter()
            .filter_map(|day| session(day).transpose())
            .collect()
    };
    tokio::task::spawn_blocking(read)
        .await
        .map_err(|e| AppError::Internal(format!("market calendar read: {}", e)))?
}

/// The candles of `req`. `session` reads the market calendar, which only a 1
/// second history needs: its requests follow the exchange's sessions.
pub(super) async fn get_history(
    b: &NubraBroker,
    auth: &AuthToken,
    req: &HistoryRequest,
    session: Option<SessionReader>,
) -> Result<Vec<Candle>> {
    let Some((_, resolution)) = TIMEFRAME_MAP.iter().find(|(k, _)| *k == req.interval) else {
        let offered: Vec<&str> = TIMEFRAME_MAP.iter().map(|(k, _)| *k).collect();
        return Err(AppError::Validation(format!(
            "Nubra has no {} candles. Choose one of: {}.",
            req.interval,
            offered.join(", ")
        )));
    };
    let instrument = resolve(b, &req.key).ok_or_else(|| not_in_master(&req.key))?;
    let mut history = History {
        b,
        auth,
        instrument: &instrument,
        resolution,
        // A 1 second history leaves open interest out: it would double
        // requests that are already one an hour.
        has_oi: matches!(req.key.exchange.as_str(), "NFO" | "BFO" | "MCX") && req.interval != "1s",
        sent: 0,
        prices: BTreeMap::new(),
        open_interest: HashMap::new(),
    };
    if req.interval == "1s" {
        let session =
            session.ok_or_else(|| AppError::Internal("1s history without a calendar".into()))?;
        history.read_seconds(req, session).await?;
    } else {
        for window in split_days(&req.interval, req.start, req.end, Utc::now()) {
            history.read_window(window).await?;
        }
    }
    Ok(history.candles())
}

/// One history being read.
struct History<'a> {
    b: &'a NubraBroker,
    auth: &'a AuthToken,
    instrument: &'a Instrument,
    resolution: &'a str,
    has_oi: bool,
    /// Requests sent so far.
    sent: u32,
    /// By candle start, epoch seconds.
    prices: BTreeMap<i64, Candle>,
    open_interest: HashMap<i64, i64>,
}

impl History<'_> {
    /// The 1 second candles of `req`, newest first, until they have ended:
    /// Nubra keeps about a week of them.
    async fn read_seconds(&mut self, req: &HistoryRequest, session: SessionReader) -> Result<()> {
        let now = Utc::now();
        let mut day = req.end.min(now.date_naive());
        let mut empty_days = HashSet::new();
        while day >= req.start {
            let days: Vec<NaiveDate> = std::iter::successors(Some(day), NaiveDate::pred_opt)
                .take_while(|d| *d >= req.start)
                .take(CALENDAR_DAYS)
                .collect();
            day -= Duration::days(CALENDAR_DAYS as i64);
            for hours in sessions_of(days, session.clone()).await? {
                for window in session_hours(hours, now).into_iter().rev() {
                    if self.read_window(window).await? {
                        empty_days.clear();
                    } else {
                        empty_days.insert(window.0.date_naive());
                    }
                    if empty_days.len() > EMPTY_SESSIONS_BEFORE_STOP {
                        return Ok(());
                    }
                }
            }
        }
        Ok(())
    }

    /// Read one window, its open interest in a second request. Answers whether
    /// it held a candle.
    async fn read_window(&mut self, window: Window) -> Result<bool> {
        let mut fields = PRICES.to_vec();
        if matches!(self.instrument.id, InstrumentId::Listed(_)) {
            // Nubra refuses a volume field for an index.
            fields.push("bucketVolumeQuantity");
        }
        let rows = self.rows(window, &fields).await?;
        for row in &rows {
            let (stamp, values) = stamped(row).ok_or_else(unreadable)?;
            self.prices.insert(stamp, candle(stamp, values));
        }
        if self.has_oi {
            for row in self.rows(window, &["openInterest"]).await? {
                let (stamp, values) = stamped(&row).ok_or_else(unreadable)?;
                let oi = values.first().and_then(whole).unwrap_or(0);
                self.open_interest.insert(stamp, oi);
            }
        }
        Ok(!rows.is_empty())
    }

    /// One request's rows, each a candle's start and the fields' values.
    async fn rows(&mut self, window: Window, fields: &[&str]) -> Result<Vec<Value>> {
        let time = |t: DateTime<Utc>| t.format("%Y-%m-%dT%H:%M:%S%:z").to_string();
        let mut body = json!({
            "resolution": self.resolution,
            "fields": fields,
            "startTime": time(window.0),
            // Nubra includes a candle that starts at the end time, which for
            // daily candles would be the day after the last one asked for.
            "endTime": time(window.1 - Duration::seconds(1)),
        });
        match &self.instrument.id {
            InstrumentId::Listed(id) => body["refIds"] = json!([id]),
            InstrumentId::Index(names) => {
                body["exchange"] = json!(self.instrument.exchange());
                body["type"] = json!(self.instrument.index_type());
                body["tickers"] = json!(names);
            }
        }
        turn(&self.b.history_budget, self.sent).await?;
        self.sent += 1;
        match read(&self.b.api, self.auth, TIMESERIES, &body).await? {
            Answer::Body(v) => self.own_rows(v),
            Answer::Invalid(reason) => Err(self.no_history(&reason)),
            Answer::Denied => Err(session_expired()),
        }
    }

    /// The rows of the instrument's own series. An index can be asked for by
    /// several names, of which Nubra may know only some; its first one counts.
    fn own_rows(&self, mut answer: Value) -> Result<Vec<Value>> {
        let mut series = match answer.get_mut("series").map(Value::take) {
            Some(Value::Array(series)) => series,
            _ => Vec::new(),
        };
        let known = |s: &Value| stated_error(s).is_none();
        let named = |name: &String| {
            let is_it = |s: &Value| s.get("ticker").and_then(Value::as_str) == Some(name);
            series.iter().position(|s| known(s) && is_it(s))
        };
        let own = match &self.instrument.id {
            InstrumentId::Listed(_) => None,
            InstrumentId::Index(names) => names.iter().find_map(named),
        };
        let Some(own) = own.or_else(|| series.iter().position(known)) else {
            let reason = series.iter().find_map(stated_error);
            return Err(self.no_history(reason.as_deref().unwrap_or("it sent no answer")));
        };
        match series[own].get_mut("values").map(Value::take) {
            None | Some(Value::Null) => Ok(Vec::new()),
            Some(Value::Array(rows)) => Ok(rows),
            Some(_) => Err(unreadable()),
        }
    }

    fn no_history(&self, reason: &str) -> AppError {
        AppError::Broker(format!(
            "Nubra has no history for {} on {}: {}. Download the master contract again if the symbol is still traded.",
            self.instrument.key.symbol, self.instrument.key.exchange, reason
        ))
    }

    /// The candles with their open interest, oldest first. One without a price
    /// is left out, and an open interest without a candle adds none.
    fn candles(self) -> Vec<Candle> {
        self.prices
            .into_values()
            .filter(|c| c.open != 0.0 && c.high != 0.0 && c.low != 0.0 && c.close != 0.0)
            .map(|c| Candle {
                oi: self.open_interest.get(&c.timestamp).copied().unwrap_or(0),
                ..c
            })
            .collect()
    }
}

/// A row's candle start in epoch seconds and its values.
fn stamped(row: &Value) -> Option<(i64, &[Value])> {
    let (stamp, values) = row.as_array()?.split_first()?;
    Some((whole(stamp)?.div_euclid(1_000_000_000), values))
}

/// The candle of [`PRICES`] and the volume, which an index's row has not.
/// Nubra's volume can be negative (ALUMINI 5m, -1,387,600, web openalgo#2798),
/// and the chart refuses a whole history over one: it is 0 then and the prices
/// stay.
fn candle(timestamp: i64, values: &[Value]) -> Candle {
    let n = |i: usize| values.get(i).and_then(Value::as_f64).unwrap_or(0.0);
    let rupees = |i: usize| n(i) / 100.0;
    Candle {
        timestamp,
        open: rupees(0),
        high: rupees(1),
        low: rupees(2),
        close: rupees(3),
        volume: (n(4) as i64).max(0),
        oi: 0,
    }
}

#[cfg(test)]
mod tests;
