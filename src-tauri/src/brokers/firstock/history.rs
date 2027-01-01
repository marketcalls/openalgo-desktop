//! Candles from Firstock's `/timePriceSeries` (web `api/candle_history.py`,
//! openalgo#3009). Seconds candles have rules of their own: [`seconds`].
//!
//! What Firstock sends, as the web saw it on live replies in December 2026,
//! and what is done with it so that a chart can draw it:
//!
//! * each interval has a longest date range, and a wider request is refused;
//! * a daily candle is stamped at IST midnight, the day before in UTC, and a
//!   daily request leaves out its own first date;
//! * a daily volume is in lots on NFO and in units everywhere else;
//! * the open interest of a candle longer than a minute is the sum of its
//!   minutes', so contracts are asked for in minutes and built here;
//! * today's daily candle is missing until the day is over: it is made from the
//!   live quote once the session has opened;
//! * a day a contract did not trade has a close but no open, high or low;
//! * a volume is the change in the day's running total, which falls back in the
//!   closing session, so some are negative;
//! * a few candles start before the open or at the close, and on a session that
//!   opens off the interval's clock (Muhurat 2026, 14:20) each comes twice.
//!
//! A request that fails fails the whole history: the gap would look like a time
//! without trades.

mod seconds;

use super::TIMEFRAME_MAP;
use super::{data, error_detail, firstock_error, is_success, session, FirstockBroker, Session};
use crate::brokers::common::book_read::whole;
use crate::brokers::common::history::{self, chunks, ist_day, read_sessions, SessionReader};
use crate::brokers::common::symbols::SymToken;
use crate::brokers::families::noren::mapping::{f, noren_exchange};
use crate::brokers::types::*;
use crate::clock::IST_OFFSET_SECS;
use crate::error::{AppError, Result};
use chrono::{DateTime, Days, NaiveDate, NaiveTime, Utc};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};

const DAILY: &str = "D";
const MINUTE: &str = "1m";
const DAY_SECONDS: i64 = 86_400;

/// Each day's session as `(open, close)` epoch seconds, where it has one.
type Sessions = HashMap<NaiveDate, (i64, i64)>;

/// The longest range of one request in days: a day inside the limit Firstock
/// names when it refuses one, since 2mi, 10mi and 30mi already refuse the full
/// number of days.
fn longest_range(interval: &str) -> i64 {
    match interval {
        MINUTE | "2m" => 30,
        "3m" => 61,
        "5m" | "10m" => 99,
        "15m" | "30m" => 199,
        DAILY => 1999,
        _ => 399,
    }
}

/// The length of one candle.
fn candle_seconds(interval: &str) -> i64 {
    let (count, unit) = interval.split_at(interval.len().saturating_sub(1));
    let count: i64 = count.parse().unwrap_or(1);
    match unit {
        "s" => count,
        "m" => count * 60,
        "h" => count * 3600,
        _ => DAY_SECONDS,
    }
}

/// The candles of `req`, oldest first. `session` reads the market calendar.
pub(super) async fn get_history(
    b: &FirstockBroker,
    auth: &AuthToken,
    req: &HistoryRequest,
    session: SessionReader,
) -> Result<Vec<Candle>> {
    history_at(b, auth, req, session, Utc::now()).await
}

async fn history_at(
    b: &FirstockBroker,
    auth: &AuthToken,
    req: &HistoryRequest,
    calendar: SessionReader,
    now: DateTime<Utc>,
) -> Result<Vec<Candle>> {
    let now = now.timestamp();
    let reader = Reader {
        b,
        s: session(auth)?,
        req,
        api_interval: api_interval(&req.interval)?,
        row: data::lookup(b, &req.key)?,
        exchange: noren_exchange(&req.key.exchange),
        calendar,
        now,
        today: ist_day(now).unwrap_or(req.end),
    };
    if req.interval.ends_with('s') {
        reader.seconds().await
    } else if req.interval == DAILY {
        reader.daily().await
    } else {
        reader.intraday().await
    }
}

fn api_interval(interval: &str) -> Result<&'static str> {
    let known = TIMEFRAME_MAP.iter().find(|(k, _)| *k == interval);
    known.map(|(_, api)| *api).ok_or_else(|| {
        let offered: Vec<&str> = TIMEFRAME_MAP.iter().map(|(k, _)| *k).collect();
        AppError::Validation(format!(
            "Firstock has no {} candles. Use one of: {}.",
            interval,
            offered.join(", ")
        ))
    })
}

/// One history being read.
struct Reader<'a> {
    b: &'a FirstockBroker,
    s: Session,
    req: &'a HistoryRequest,
    api_interval: &'static str,
    row: SymToken,
    /// Firstock's exchange code.
    exchange: &'a str,
    calendar: SessionReader,
    now: i64,
    /// The IST day of `now`.
    today: NaiveDate,
}

impl Reader<'_> {
    async fn daily(&self) -> Result<Vec<Candle>> {
        let lot = if self.exchange == "NFO" {
            i64::from(self.row.lot_size)
        } else {
            1
        };
        if lot < 1 {
            return Err(AppError::Validation(
                "The lot size of this contract is not known. Download the master contract again."
                    .into(),
            ));
        }
        let mut candles = self.read(DAILY, self.api_interval).await?;
        for candle in &mut candles {
            candle.volume = candle.volume.saturating_mul(lot);
        }
        if (self.req.start..=self.req.end).contains(&self.today) {
            let last = candles.last().map_or(i64::MIN, |c| c.timestamp);
            let today = self.today_from_quote().await;
            candles.extend(today.filter(|c| c.timestamp > last));
        }
        Ok(candles)
    }

    async fn intraday(&self) -> Result<Vec<Candle>> {
        let seconds = candle_seconds(&self.req.interval);
        // Only a contract's minute candles carry a usable open interest.
        let from_minutes = matches!(self.exchange, "NFO" | "BFO");
        let (interval, api_interval) = if from_minutes {
            (MINUTE, "1mi")
        } else {
            (self.req.interval.as_str(), self.api_interval)
        };
        let candles = self.read(interval, api_interval).await?;
        let sessions = self.sessions_of(&candles).await;
        let candles = fit_to_sessions(candles, candle_seconds(interval), &sessions);
        Ok(if from_minutes {
            built_from_minutes(candles, seconds, &sessions)
        } else {
            candles
        })
    }

    /// Every candle Firstock has of the days asked for, up to today.
    async fn read(&self, interval: &str, api_interval: &str) -> Result<Vec<Candle>> {
        let daily = interval == DAILY;
        let end = self.req.end.min(self.today);
        let mut by_time = BTreeMap::new();
        for (first, last) in chunks(self.req.start, end, longest_range(interval)) {
            // A daily request leaves out its own first date.
            let from = if daily {
                first.checked_sub_days(Days::new(1)).unwrap_or(first)
            } else {
                first
            };
            let start_time = format!("00:00:00 {}", from.format("%d-%m-%Y"));
            let until = if daily { "00:00:00" } else { "23:59:59" };
            let end_time = format!("{} {}", until, last.format("%d-%m-%Y"));
            let answer = self.ask(api_interval, &start_time, &end_time).await?;
            if is_success(&answer) {
                for row in self.rows(&answer)? {
                    if let Some(c) = self.candle(row, daily)? {
                        by_time.insert(c.timestamp, c);
                    }
                }
            } else if !holds_no_trading(&answer) {
                return Err(self.refused(&answer));
            }
        }
        Ok(by_time.into_values().collect())
    }

    /// One request, no closer to the last than Firstock allows. Its answer is
    /// read whatever its HTTP status: a failure names its reason in the body.
    async fn ask(&self, api_interval: &str, start_time: &str, end_time: &str) -> Result<Value> {
        self.b.history_pacer.acquire().await?;
        let body = json!({
            "exchange": self.exchange,
            "tradingSymbol": self.row.br_symbol(),
            "startTime": start_time,
            "endTime": end_time,
            "interval": api_interval,
        });
        let (_, answer) = self.b.answer("/timePriceSeries", body, &self.s).await?;
        Ok(answer)
    }

    fn rows<'v>(&self, answer: &'v Value) -> Result<&'v [Value]> {
        match answer.get("data") {
            Some(Value::Array(rows)) => Ok(rows),
            None | Some(Value::Null) => Ok(&[]),
            Some(_) => Err(self.unreadable()),
        }
    }

    /// A row's candle, `None` when it has no price for part of it. A daily one
    /// carries its IST date at midnight UTC, as every broker's here does.
    fn candle(&self, row: &Value, daily: bool) -> Result<Option<Candle>> {
        if !row.is_object() {
            return Err(self.unreadable());
        }
        let Some(candle) = priced(Candle {
            timestamp: 0,
            open: f(row, "open"),
            high: f(row, "high"),
            low: f(row, "low"),
            close: f(row, "close"),
            volume: f(row, "volume") as i64,
            oi: f(row, "oi") as i64,
        }) else {
            return Ok(None);
        };
        let started = row.get("epochTime").and_then(whole);
        let started = started.ok_or_else(|| self.unreadable())?;
        let timestamp = started + if daily { IST_OFFSET_SECS } else { 0 };
        Ok(Some(Candle {
            timestamp,
            ..candle
        }))
    }

    fn refused(&self, answer: &Value) -> AppError {
        let (_, reason) = error_detail(answer);
        tracing::warn!(
            broker = "firstock",
            "Firstock refused a history: {}",
            reason
        );
        match firstock_error(answer) {
            expired @ AppError::Auth(_) => expired,
            _ => AppError::Broker(format!(
                "Firstock did not return {} candles: {}",
                self.req.interval,
                if reason.is_empty() {
                    "no reason was given"
                } else {
                    &reason
                }
            )),
        }
    }

    fn unreadable(&self) -> AppError {
        AppError::Broker(format!(
            "Firstock sent {} candles OpenAlgo could not read. Try again in a moment.",
            self.req.interval
        ))
    }

    /// The sessions of the days `candles` fall on. Without the calendar the
    /// candles are shown as Firstock sent them.
    async fn sessions_of(&self, candles: &[Candle]) -> Sessions {
        let days: BTreeSet<NaiveDate> = candles
            .iter()
            .filter_map(|c| ist_day(c.timestamp))
            .collect();
        match read_sessions(days.into_iter().collect(), self.calendar.clone()).await {
            Ok(sessions) => sessions.into_iter().collect(),
            Err(e) => {
                tracing::warn!(
                    "Market calendar could not be read; Firstock candles are kept as sent: {}",
                    e.code()
                );
                Sessions::new()
            }
        }
    }

    /// Today's daily candle while Firstock has none. Only once today's session
    /// has opened: before that, and on a holiday, the quote still holds the
    /// previous day's prices. The finished days are complete without it, so a
    /// quote that cannot be read leaves it out.
    async fn today_from_quote(&self) -> Option<Candle> {
        let (_, (open, _)) = match read_sessions(vec![self.today], self.calendar.clone()).await {
            Ok(session) => session.into_iter().next()?,
            Err(e) => {
                tracing::warn!("Today's session could not be read: {}", e.code());
                return None;
            }
        };
        if self.now < open {
            return None;
        }
        let quoted = data::quote_data(self.b, &self.s, self.exchange, self.row.br_symbol()).await;
        let quote = match quoted {
            Ok(v) => data::to_quote(&self.req.key, &v),
            Err(e) => {
                tracing::warn!("Today's daily candle is left out: {}", e.code());
                return None;
            }
        };
        priced(Candle {
            timestamp: self.today.and_time(NaiveTime::MIN).and_utc().timestamp(),
            open: quote.open,
            high: quote.high,
            low: quote.low,
            close: quote.ltp,
            volume: quote.volume,
            oi: quote.oi,
        })
    }
}

/// An intraday range made of closed days is answered with Firstock's own
/// database error rather than an empty list.
fn holds_no_trading(answer: &Value) -> bool {
    let (field, reason) = error_detail(answer);
    field == "internal" && reason.contains("$facet")
}

/// `candle` when every price is there, its high and low covering its open and
/// close, a negative volume or open interest as 0.
fn priced(candle: Candle) -> Option<Candle> {
    let prices = [candle.open, candle.high, candle.low, candle.close];
    if !prices.iter().all(|p| p.is_finite() && *p > 0.0) {
        return None;
    }
    Some(Candle {
        high: prices.into_iter().fold(candle.high, f64::max),
        low: prices.into_iter().fold(candle.low, f64::min),
        volume: candle.volume.max(0),
        oi: candle.oi.max(0),
        ..candle
    })
}

/// `candles` without those that repeat the one they start inside of.
fn without_copies(candles: Vec<Candle>, seconds: i64) -> Vec<Candle> {
    let prices = |c: &Candle| (c.open, c.high, c.low, c.close);
    let mut kept: Vec<Candle> = Vec::with_capacity(candles.len());
    for candle in candles {
        let copy = kept.last().is_some_and(|last| {
            candle.timestamp < last.timestamp + seconds && prices(&candle) == prices(last)
        });
        if !copy {
            kept.push(candle);
        }
    }
    kept
}

/// Every candle inside its day's session, since the chart builds 45m and 4h
/// from shorter candles by session and refuses the whole history over one
/// outside it. One that runs across the open is moved to the open, one that
/// ends before it is left out, and one at or after the close joins the day's
/// last candle, because it holds trades: first, before a candle outside the
/// session is left out. A day without a session is passed on as received.
fn fit_to_sessions(candles: Vec<Candle>, seconds: i64, sessions: &Sessions) -> Vec<Candle> {
    let candles = without_copies(candles, seconds);
    let candles = history::fold_bars_after_close(candles, |day| {
        sessions.get(&day).map(|(_, close)| close * 1000)
    });
    history::keep_session_candles(candles, seconds, |day| sessions.get(&day).copied())
}

/// Longer candles from minutes already fitted to the session, counted from the
/// day's open, or from its first minute on a day without a session.
fn built_from_minutes(minutes: Vec<Candle>, seconds: i64, sessions: &Sessions) -> Vec<Candle> {
    let mut opens: HashMap<NaiveDate, i64> = HashMap::new();
    for minute in &minutes {
        if let Some(day) = ist_day(minute.timestamp) {
            let open = sessions
                .get(&day)
                .map_or(minute.timestamp, |(open, _)| *open);
            opens.entry(day).or_insert(open);
        }
    }
    history::merge_bars(minutes, |at| {
        let open = opens.get(&ist_day(at)?)?;
        Some(at - (at - open).rem_euclid(seconds))
    })
}

#[cfg(test)]
mod tests;
