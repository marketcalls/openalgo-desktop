//! Intraday bars stamped at or after the session close folded into the
//! session's last bar, for a broker whose `Broker::history_folds_after_close`
//! says its bars need it (web tradesmart `_fit_to_session`).
//!
//! TradeSmart's TPSeries stamps bars the market calendar puts at or after
//! the close: a CDS 15m, 1h and 2h bar at 15:30 (session 09:00 to 15:30) and
//! a BFO 1m bar at 15:41 (session to 15:40). The `/trading` chart builds
//! 45m, 3h and 4h (and 2m from 1m) out of the broker's bars and refuses a
//! whole history when one of them lies outside the session ("crosses
//! timeframe boundaries"). Those bars hold the session's last trades, so
//! they are folded into the day's last bar before the close rather than
//! dropped; a day with no bar before the close leaves them out, since
//! stamping them at the open would show after-hours trades as the opening.
//! The close comes from the market calendar, special sessions
//! included; a day the calendar has no session for, or a calendar that
//! cannot be read, keeps every bar as sent.

use crate::brokers::common::history::{ist_day, session_exchange};
use crate::brokers::types::{Candle, HistoryRequest};
use crate::db::sqlite::market_calendar as cal;
use crate::error::Result;
use crate::state::AppState;
use chrono::NaiveDate;
use std::collections::{BTreeSet, HashMap};

/// `candles` (the broker's bars for `req`, oldest first) with the bars at
/// or after each session's close folded into it, the sessions read from the
/// market calendar.
pub(crate) async fn fold_sessions(
    ctx: &AppState,
    req: &HistoryRequest,
    candles: Vec<Candle>,
) -> Vec<Candle> {
    let days: BTreeSet<NaiveDate> = candles
        .iter()
        .filter_map(|c| ist_day(c.timestamp))
        .collect();
    if days.is_empty() {
        return candles;
    }
    let closes = session_closes(ctx, session_exchange(&req.key.exchange), days).await;
    fold_after_close(candles, &closes)
}

/// `candles` (oldest first) with each bar at or after its day's close (in
/// `closes`, epoch seconds) merged into the day's last bar before it, or left out when
/// the day has none; other days as sent.
fn fold_after_close(candles: Vec<Candle>, closes: &HashMap<NaiveDate, i64>) -> Vec<Candle> {
    let mut out: Vec<Candle> = Vec::with_capacity(candles.len());
    // Where each day's session bars end in `out`.
    let mut last_in_session: HashMap<NaiveDate, usize> = HashMap::new();
    let mut after_close = 0usize;
    for c in candles {
        let day_close = ist_day(c.timestamp).and_then(|d| closes.get(&d).map(|&close| (d, close)));
        let Some((day, close)) = day_close else {
            out.push(c);
            continue;
        };
        if c.timestamp < close {
            out.push(c);
            last_in_session.insert(day, out.len() - 1);
            continue;
        }
        after_close += 1;
        if let Some(last) = last_in_session.get(&day).and_then(|&i| out.get_mut(i)) {
            absorb(last, &c);
        }
    }
    if after_close > 0 {
        tracing::info!(
            "Folded {} history bar(s) at or after the session close into the session",
            after_close
        );
    }
    out
}

/// `later` (traded after `bar`) merged into `bar`.
fn absorb(bar: &mut Candle, later: &Candle) {
    bar.high = bar.high.max(later.high);
    bar.low = bar.low.min(later.low);
    bar.close = later.close;
    bar.volume = bar.volume.saturating_add(later.volume);
    bar.oi = later.oi;
}

/// The latest close of `exchange`'s sessions on each of `days`, epoch
/// seconds, from the market calendar (read off the runtime). A day the calendar has no
/// session for is left out, and a calendar that cannot be read leaves out
/// every day, so the bars stay as the broker sent them.
async fn session_closes(
    ctx: &AppState,
    exchange: &str,
    days: BTreeSet<NaiveDate>,
) -> HashMap<NaiveDate, i64> {
    let db = ctx.sqlite.clone();
    let exchange = exchange.to_string();
    let read = tokio::task::spawn_blocking(move || -> Result<HashMap<NaiveDate, i64>> {
        let conn = db.conn()?;
        let mut out = HashMap::new();
        for day in days {
            let close = cal::timings_for_date(&conn, day)?
                .into_iter()
                .filter(|w| w.exchange == exchange)
                .map(|w| w.end_time)
                .max();
            if let Some(ms) = close {
                out.insert(day, ms / 1000);
            }
        }
        Ok(out)
    })
    .await;
    match read {
        Ok(Ok(closes)) => closes,
        Ok(Err(e)) => {
            tracing::warn!(
                "Market calendar could not be read; history bars after the close are kept: {}",
                e.code()
            );
            HashMap::new()
        }
        Err(_) => HashMap::new(),
    }
}

#[cfg(test)]
mod tests;
