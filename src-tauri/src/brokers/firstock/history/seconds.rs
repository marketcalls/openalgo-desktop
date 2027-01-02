//! Seconds candles from Firstock's `/timePriceSeries` (web
//! `api/seconds_history.py`, openalgo#3009), as Firstock's 1-second historical
//! data document of December 2026 describes them:
//!
//! * only the last two market days are served, and an older start is refused on
//!   `startTime`. Days are read newest first until then, so Firstock's own
//!   answer decides how far back the data goes;
//! * a `1s` request may span at most 1000 candles of market time. The limit is
//!   documented for `1s` alone and kept for every seconds interval: a request
//!   inside it is valid either way.
//!
//! A second without a trade comes as a copy of the candle before it, volume
//! included. It is passed on as received, since a real candle can equal the one
//! before it.

use super::{candle_seconds, Reader};
use crate::brokers::common::book_read::whole;
use crate::brokers::common::history::{read_sessions, sort_dedupe};
use crate::brokers::firstock::mapping::number;
use crate::brokers::firstock::{error_detail, is_success};
use crate::brokers::types::Candle;
use crate::clock::ist_offset;
use crate::error::Result;
use chrono::{DateTime, Days, NaiveDate};
use serde_json::Value;

const CANDLES_PER_REQUEST: i64 = 1000;
/// Days whose sessions are read from the market calendar at a time: the two
/// Firstock serves lie within them, a long weekend included.
const CALENDAR_DAYS: usize = 7;

/// Requests over a session (epoch seconds, the end not included), as `(start,
/// end)` in the words Firstock takes, whose end is included.
fn windows((open, end): (i64, i64), seconds: i64) -> Vec<(String, String)> {
    let span = seconds * CANDLES_PER_REQUEST;
    (open..end)
        .step_by(span as usize)
        .map(|start| (clock(start), clock((start + span).min(end) - 1)))
        .collect()
}

/// `HH:MM:SS dd-mm-YYYY` in IST.
fn clock(at: i64) -> String {
    DateTime::from_timestamp(at, 0)
        .map(|t| t.with_timezone(&ist_offset()))
        .map(|t| t.format("%H:%M:%S %d-%m-%Y").to_string())
        .unwrap_or_default()
}

/// Whether Firstock refused a day for being older than it serves.
fn too_old(answer: &Value) -> bool {
    let (field, reason) = error_detail(answer);
    field == "startTime" && reason.to_lowercase().contains("market days")
}

/// A row's candle, `None` when part of it cannot be read.
fn candle(row: &Value) -> Option<Candle> {
    Some(Candle {
        timestamp: row.get("epochTime").and_then(whole)?,
        open: number(row, "open")?,
        high: number(row, "high")?,
        low: number(row, "low")?,
        close: number(row, "close")?,
        // Below zero in the closing session, as on the minute candles.
        volume: (number(row, "volume")? as i64).max(0),
        oi: number(row, "oi").unwrap_or(0.0) as i64,
    })
}

impl Reader<'_> {
    pub(super) async fn seconds(&self) -> Result<Vec<Candle>> {
        let mut candles = Vec::new();
        let mut next = Some(self.req.end.min(self.today));
        while let Some(day) = next.filter(|day| *day >= self.req.start) {
            let days: Vec<NaiveDate> = std::iter::successors(Some(day), NaiveDate::pred_opt)
                .take_while(|d| *d >= self.req.start)
                .take(CALENDAR_DAYS)
                .collect();
            next = day.checked_sub_days(Days::new(CALENDAR_DAYS as u64));
            for (_, (open, close)) in read_sessions(days, self.calendar.clone()).await? {
                match self.day((open, close.min(self.now))).await? {
                    Some(of_day) => candles.extend(of_day),
                    None => return Ok(sort_dedupe(candles)),
                }
            }
        }
        Ok(sort_dedupe(candles))
    }

    /// A session's candles, `None` when it is older than Firstock serves.
    async fn day(&self, session: (i64, i64)) -> Result<Option<Vec<Candle>>> {
        let mut candles = Vec::new();
        for (start, end) in windows(session, candle_seconds(&self.req.interval)) {
            let answer = self.ask(self.api_interval, &start, &end).await?;
            if is_success(&answer) {
                for row in self.rows(&answer)? {
                    candles.push(candle(row).ok_or_else(|| self.unreadable())?);
                }
            } else if too_old(&answer) {
                return Ok(None);
            } else {
                return Err(self.refused(&answer));
            }
        }
        Ok(Some(candles))
    }
}
