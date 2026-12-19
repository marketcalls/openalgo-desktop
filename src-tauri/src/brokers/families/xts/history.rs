//! History rules of a member whose bars are checked (`XtsHooks::checked_history`:
//! RMoney, web `broker/rmoney/api/data.py`, openalgo#2849).
//!
//! - A daily series is asked in one window (RMoney answers 30 years of
//!   daily bars in one call), intraday in the member's long windows
//!   (`history_window_days`).
//! - An intraday bar is labelled with its start on the grid the session
//!   opens on (`bar_starts`), and one bar is kept per start, the newest.
//! - A candle that cannot be drawn is dropped (`drop_undrawable`).
//! - Bars after the close are folded into the session's last bar by the
//!   history service against the market calendar
//!   (`Broker::history_folds_after_close`), as the web's `_fit_to_session`.

use crate::brokers::common::history::{ist_day, session_open_minute, sort_dedupe};
use crate::brokers::types::Candle;
use crate::clock::IST_OFFSET_SECS;

/// The session's regular open on the IST day of `epoch` (true UTC epoch
/// seconds): 09:15 for NSE, BSE, their indices and derivatives, 09:00 for
/// MCX and currency.
fn session_open(epoch: i64, exchange: &str) -> Option<i64> {
    let day = ist_day(epoch)?;
    let midnight_utc = day.and_hms_opt(0, 0, 0)?.and_utc().timestamp() - IST_OFFSET_SECS;
    Some(midnight_utc + (9 * 60 + session_open_minute(exchange)) * 60)
}

/// The start of a bar stamped `epoch` (web `_bar_starts`). RMoney stamps a
/// finished bar with its last second (11:14:59 for the two-minute bar from
/// 11:13) and the forming bar with its latest tick; rounding both down to
/// the clock put them on one label and put 30m bars at 09:30 rather than
/// on the 09:15 open's grid. A finished bar is placed by its start, the
/// forming one by its stamp, both on the grid anchored at the open; a bar
/// before the open falls back to the clock.
///
/// Deviation: the web anchors on the market calendar's session open for
/// the day; the desktop on the regular open (`session_open`), which is the
/// same on every regular day. On a special session (Muhurat) an intraday
/// bar may sit off that session's own grid.
pub(crate) fn bar_start(epoch: i64, interval: i64, exchange: &str) -> i64 {
    let finished = epoch.rem_euclid(60) == 59;
    let inside = if finished {
        epoch + 1 - interval
    } else {
        epoch
    };
    let anchor = session_open(epoch, exchange)
        .filter(|open| *open <= inside)
        .unwrap_or(0);
    anchor + (inside - anchor).div_euclid(interval) * interval
}

/// Intraday candles as sent (epochs carrying XTS's 5:30 h shift), labelled
/// with their starts in true UTC, one per start (the newest wins).
pub(crate) fn bar_starts(candles: Vec<Candle>, interval: i64, exchange: &str) -> Vec<Candle> {
    let mut out: Vec<Candle> = Vec::with_capacity(candles.len());
    for mut c in sort_dedupe(candles) {
        c.timestamp = bar_start(c.timestamp - IST_OFFSET_SECS, interval, exchange);
        match out.last_mut() {
            Some(last) if last.timestamp == c.timestamp => *last = c,
            _ => out.push(c),
        }
    }
    out
}

/// Drop candles that cannot be drawn (web `invalid`): a price at or below
/// zero or not finite, or a wick that leaves out the open or close. RMoney
/// sends the previous close as the close of some index daily bars (NIFTY
/// 2025-08-18), and one such bar makes /trading refuse the series. `what`
/// names the series in the log.
pub(crate) fn drop_undrawable(candles: Vec<Candle>, what: &str) -> Vec<Candle> {
    let before = candles.len();
    let out: Vec<Candle> = candles
        .into_iter()
        .filter(|c| {
            let prices = [c.open, c.high, c.low, c.close];
            prices.iter().all(|p| p.is_finite() && *p > 0.0)
                && c.high >= c.open.max(c.close)
                && c.low <= c.open.min(c.close)
        })
        .collect();
    if out.len() < before {
        tracing::warn!(
            "History: dropped {} undrawable candle(s) for {}",
            before - out.len(),
            what
        );
    }
    out
}
