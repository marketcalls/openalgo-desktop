//! Intraday bars dated on a day the exchange was closed, for a broker that
//! sends them (`Broker::history_drops_holiday_bars`; web shoonya
//! `_closed_by_calendar`, openalgo#3001).
//!
//! Shoonya's TPSeries has a few BSE bars on 25 Dec 2026, Christmas. The
//! `/charts` chart places every bar in a session and refuses the whole
//! history over one that is in none ("Unknown source candle boundaries").
//! Only a weekday the market calendar lists as a holiday for the exchange
//! counts as closed. A weekend does not: a special session the calendar does
//! not hold yet (a Budget session on a Sunday) looks the same.

use crate::brokers::common::history::ist_day;
use crate::brokers::types::Candle;
use crate::db::sqlite::market_calendar as cal;
use crate::error::Result;
use crate::state::AppState;
use chrono::{Datelike, NaiveDate, Weekday};
use rusqlite::Connection;
use std::collections::BTreeSet;

/// `candles` without those of the days `exchange` was closed. A calendar
/// that cannot be read keeps every bar as sent.
pub(crate) async fn left_out(
    ctx: &AppState,
    exchange: &str,
    mut candles: Vec<Candle>,
) -> Vec<Candle> {
    let days: BTreeSet<NaiveDate> = candles
        .iter()
        .filter_map(|c| ist_day(c.timestamp))
        .collect();
    let db = ctx.sqlite.clone();
    let name = exchange.to_string();
    let read = tokio::task::spawn_blocking(move || -> Result<BTreeSet<NaiveDate>> {
        let conn = db.conn()?;
        let mut closed = BTreeSet::new();
        for day in days {
            if closed_by_calendar(&conn, day, &name)? {
                closed.insert(day);
            }
        }
        Ok(closed)
    })
    .await;
    let closed = match read {
        Ok(Ok(closed)) => closed,
        Ok(Err(e)) => {
            tracing::warn!(
                "Market calendar could not be read; history bars on a holiday are kept: {}",
                e.code()
            );
            return candles;
        }
        Err(_) => return candles,
    };
    let before = candles.len();
    candles.retain(|c| ist_day(c.timestamp).is_none_or(|day| !closed.contains(&day)));
    if candles.len() < before {
        tracing::debug!(
            "Left {} history bar(s) out on {} holidays",
            before - candles.len(),
            exchange
        );
    }
    candles
}

/// Whether `day` is a weekday the calendar lists as a holiday for
/// `exchange`, with no session of its own on it (a settlement holiday
/// trades, and MCX can open for the evening).
fn closed_by_calendar(conn: &Connection, day: NaiveDate, exchange: &str) -> Result<bool> {
    let weekend = matches!(day.weekday(), Weekday::Sat | Weekday::Sun);
    if weekend || !cal::is_market_holiday(conn, day, Some(exchange))? {
        return Ok(false);
    }
    let sessions = cal::timings_for_date(conn, day)?;
    Ok(!sessions.iter().any(|w| w.exchange == exchange))
}
