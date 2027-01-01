//! When an option stops having time value, and what a leg is worth from then
//! to the close of its session (web `get_exchange_expiry_time`,
//! `session_close`, `expiry_session_is_over`, `option_instrument`,
//! `exercise_delivers_underlying` and `delta_after_cutoff`, openalgo#2766).
//!
//! The Greeks API, the option chain, Gamma Density, the IV chart, the vol
//! surface and the synthetic future all read the cut-off from here, so they
//! agree on the time to expiry. The listings keep their own
//! (`listed_live`): a contract is listed until its session ends.

use super::{expiry_datetime, parse_compact_expiry};
use crate::brokers::catalog::crypto_expiry_time;
use crate::db::sqlite::market_calendar::ist_midnight_ms;
use crate::services::contract_session::INDEX_DERIVATIVE_UNDERLYINGS;
use crate::services::market_calendar_service::{contract_window, session_close};
use crate::services::tools_service::CRYPTO;
use crate::state::AppState;
use chrono::{DateTime, NaiveDate, NaiveTime, Timelike, Utc};
use chrono_tz::Asia::Kolkata;

/// Exchanges whose options are written on a commodity future and settle on
/// its settlement price of the expiry day: the cut-off is the close of that
/// day's session, read from the market calendar (web
/// `SESSION_CLOSE_EXPIRY_EXCHANGES`).
const SESSION_CLOSE_EXPIRY_EXCHANGES: &[&str] = &["MCX", "NCO"];

/// The cut-off where it is a fixed clock time (web `EXCHANGE_EXPIRY_TIMES`):
/// a currency contract stops trading at 12:30 on its expiry day, on NSE (CDS)
/// and BSE (BCD) alike (SEBI Master Circular for Stock Exchanges and Clearing
/// Corporations, chapter 5, clauses 5.1.8 and 7.1.7; BCD since
/// openalgo#2792). A crypto option settles when its broker says
/// ([`crypto_expiry_time`]).
const EXCHANGE_EXPIRY_TIMES: &[(&str, (u32, u32))] = &[("CDS", (12, 30)), ("BCD", (12, 30))];

/// NFO and BFO, and anything else on the equity-derivatives session: the
/// settlement price is the VWAP of the last 30 minutes of cash trading,
/// which ends at 15:30, even where the contract trades on to 15:45 (web
/// `DEFAULT_EXPIRY_TIME`).
const DEFAULT_EXPIRY_TIME: (u32, u32) = (15, 30);

const MCX_INDEX_SYMBOLS: &[&str] = &["MCXBULLDEX", "MCXMETLDEX", "MCXENRGDEX", "MCXCOMPDEX"];
const CURRENCY_SYMBOLS: &[&str] = &["USDINR", "EURINR", "GBPINR", "JPYINR"];
/// The cash indices in the web's `NSE_INDEX_SYMBOLS` that are no derivative
/// underlying: with [`INDEX_DERIVATIVE_UNDERLYINGS`] they make the web's
/// `NSE_INDEX_SYMBOLS`, `BSE_INDEX_SYMBOLS` and
/// `utils.constants.INDEX_DERIVATIVE_UNDERLYINGS` together: an option on one
/// of these is an index option, settled in cash.
const OTHER_INDEX_SYMBOLS: &[&str] = &["NIFTYIT", "NIFTYPHARMA", "NIFTYBANK"];

fn hm(h: u32, m: u32) -> NaiveTime {
    NaiveTime::from_hms_opt(h, m, 0).unwrap_or_default()
}

/// The cut-off time (IST) of a contract expiring on `date` (web
/// `get_exchange_expiry_time` without a custom time).
pub fn expiry_cutoff_time(
    ctx: &AppState,
    exchange: &str,
    base: &str,
    date: NaiveDate,
) -> NaiveTime {
    let ex = exchange.to_ascii_uppercase();
    if ex == CRYPTO {
        return crypto_expiry_time(ctx.symbols.snapshot().broker(), base);
    }
    if SESSION_CLOSE_EXPIRY_EXCHANGES.contains(&ex.as_str()) {
        if let Some(close) = session_close(ctx, date, &ex) {
            let close = close.with_timezone(&Kolkata);
            // A session that runs past midnight is cut at the day's last minute.
            return if close.date_naive() == date {
                hm(close.hour(), close.minute())
            } else {
                hm(23, 59)
            };
        }
    }
    let (h, m) = EXCHANGE_EXPIRY_TIMES
        .iter()
        .find(|(e, _)| *e == ex)
        .map(|(_, t)| *t)
        .unwrap_or(DEFAULT_EXPIRY_TIME);
    hm(h, m)
}

/// A contract's expiry cut-off (web `get_expiry_datetime`): `custom` when
/// the caller names one, else [`expiry_cutoff_time`]. `None` for an
/// unreadable `DDMMMYY`.
pub fn contract_cutoff(
    ctx: &AppState,
    expiry: &str,
    exchange: &str,
    base: &str,
    custom: Option<NaiveTime>,
) -> Option<DateTime<Utc>> {
    let date = parse_compact_expiry(expiry)?;
    let time = custom.unwrap_or_else(|| expiry_cutoff_time(ctx, exchange, base, date));
    expiry_datetime(expiry, exchange, Some(time))
}

/// Whether the session a contract expires in has closed (web
/// `expiry_session_is_over`): from the cut-off to that close a leg is still
/// in the book with its settlement price fixed; after it the contract is
/// gone. An exchange the calendar does not know has no such stretch.
pub fn expiry_session_is_over(ctx: &AppState, exchange: &str, cutoff: DateTime<Utc>) -> bool {
    let date = cutoff.with_timezone(&Kolkata).date_naive();
    session_close(ctx, date, &exchange.to_ascii_uppercase()).is_none_or(|close| ctx.now() > close)
}

/// When a contract that expires on `date` stops trading: the end of its own
/// session, or the clock time its exchange stops it at before that, which a
/// currency contract has (12:30, while the segment trades on to 17:00; the
/// web keeps it until the segment closes). `None` when the calendar has no
/// session for it or cannot be read, so it is never taken for a close.
pub(crate) fn last_trade(
    ctx: &AppState,
    symbol: &str,
    exchange: &str,
    date: NaiveDate,
) -> Option<DateTime<Utc>> {
    let session_end = contract_window(ctx, symbol, exchange, date)?.end_ms;
    let stopped = EXCHANGE_EXPIRY_TIMES
        .iter()
        .find(|(e, _)| *e == exchange)
        .map(|(_, (h, m))| ist_midnight_ms(date) + i64::from(h * 60 + m) * 60_000);
    DateTime::from_timestamp_millis(stopped.map_or(session_end, |at| at.min(session_end)))
}

/// Web `option_instrument`: the kind of underlying an option is written on.
fn option_instrument(base: &str, exchange: &str) -> &'static str {
    match exchange {
        "CRYPTO" => "crypto",
        "MCX" if MCX_INDEX_SYMBOLS.contains(&base) => "index",
        "MCX" => "commodity",
        "CDS" | "BCD" => "currency",
        _ if CURRENCY_SYMBOLS.contains(&base) => "currency",
        _ if INDEX_DERIVATIVE_UNDERLYINGS.contains(&base)
            || OTHER_INDEX_SYMBOLS.contains(&base) =>
        {
            "index"
        }
        _ => "stock",
    }
}

/// Web `exercise_delivers_underlying` over `OPTION_SETTLEMENT`: an
/// in-the-money stock option on NFO or BFO, and a commodity option on MCX,
/// ends as a position in its underlying; everything else (index, currency,
/// crypto, MCX index options, NCO) settles in cash.
pub fn exercise_delivers_underlying(base: &str, exchange: &str) -> bool {
    let ex = exchange.to_ascii_uppercase();
    matches!(
        (ex.as_str(), option_instrument(base, &ex)),
        ("NFO", "stock") | ("BFO", "stock") | ("MCX", "commodity")
    )
}

/// Web `delta_after_cutoff`: the delta of a leg whose settlement price is
/// fixed. In the money and settled by delivery it is a position in its
/// underlying (1 call, -1 put); out of the money, or settled in cash, 0.
pub fn delta_after_cutoff(call: bool, underlying: f64, strike: f64, delivers: bool) -> f64 {
    match (delivers, call) {
        (false, _) => 0.0,
        (true, true) if underlying > strike => 1.0,
        (true, false) if underlying < strike => -1.0,
        _ => 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_delivers_and_the_settled_delta() {
        assert!(exercise_delivers_underlying("RELIANCE", "NFO"));
        assert!(exercise_delivers_underlying("SBIN", "bfo"));
        assert!(exercise_delivers_underlying("CRUDEOIL", "MCX"));
        for (base, ex) in [
            ("NIFTY", "NFO"),
            ("NIFTYFPI", "NFO"),
            ("SENSEX50", "BFO"),
            ("MCXBULLDEX", "MCX"),
            ("USDINR", "CDS"),
            ("EURINR", "NFO"),
            ("BTC", "CRYPTO"),
            ("GUARSEED10", "NCO"),
        ] {
            assert!(!exercise_delivers_underlying(base, ex), "{} {}", base, ex);
        }
        // The web's NSE and BSE index lists and its derivative underlyings:
        // every one an index, settled in cash.
        for base in [
            "NIFTY",
            "BANKNIFTY",
            "FINNIFTY",
            "MIDCPNIFTY",
            "NIFTYNXT50",
            "NIFTYIT",
            "NIFTYPHARMA",
            "NIFTYBANK",
            "NIFTYFPI",
            "SENSEX",
            "BANKEX",
            "SENSEX50",
        ] {
            assert_eq!(option_instrument(base, "NFO"), "index", "{}", base);
            assert!(!exercise_delivers_underlying(base, "BFO"), "{}", base);
        }
        assert_eq!(delta_after_cutoff(true, 1410.0, 1400.0, true), 1.0);
        assert_eq!(delta_after_cutoff(true, 1400.0, 1400.0, true), 0.0);
        assert_eq!(delta_after_cutoff(false, 1390.0, 1400.0, true), -1.0);
        assert_eq!(delta_after_cutoff(false, 1400.0, 1400.0, true), 0.0);
        assert_eq!(delta_after_cutoff(true, 24_100.0, 24_000.0, false), 0.0);
    }
}
