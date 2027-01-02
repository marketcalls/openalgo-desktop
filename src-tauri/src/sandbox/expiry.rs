//! Contract expiry (web `sandbox/position_manager.py` expiry handling): the
//! expiry read from the symbol or the master contract, when a contract stops
//! trading on its expiry day, the settlement price, and settling and
//! clearing expired positions.

use super::clock::{ist_to_utc, ts};
use super::config::{ExpiryTiming, OptionSettlement, SandboxConfig};
use super::contract_size::contract_size;
use super::core::Core;
use super::db::PositionRow;
use super::funds;
use super::positions::{claim_for_settlement, get_by_id, list_open, realized_pnl, save};
use crate::brokers::common::underlying::extract_underlying;
use crate::db::sqlite::market_calendar::SessionWindow;
use crate::quantity::Quantity;
use crate::services::contract_session::{
    terms_session_window, ContractTerms, EXPIRY_DAY_RULE_EXCHANGES,
};
use chrono::{NaiveDate, NaiveDateTime, NaiveTime};
use rusqlite::Connection;
use rust_decimal::Decimal;

const MONTHS: [&str; 12] = [
    "JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC",
];

/// First `DDMMMYY` in an F&O symbol (web `parse_expiry_from_symbol`).
pub fn parse_expiry_from_symbol(symbol: &str, exchange: &str) -> Option<NaiveDate> {
    if !["NFO", "BFO", "MCX", "CDS", "BCD", "NCDEX", "CRYPTO"].contains(&exchange) {
        return None;
    }
    let b = symbol.as_bytes();
    if b.len() < 7 {
        return None;
    }
    for i in 0..=b.len() - 7 {
        let w = &b[i..i + 7];
        if w[0].is_ascii_digit()
            && w[1].is_ascii_digit()
            && w[2].is_ascii_uppercase()
            && w[3].is_ascii_uppercase()
            && w[4].is_ascii_uppercase()
            && w[5].is_ascii_digit()
            && w[6].is_ascii_digit()
        {
            let day: u32 = ((w[0] - b'0') * 10 + (w[1] - b'0')) as u32;
            let mon = std::str::from_utf8(&w[2..5]).ok()?;
            let year: i32 = 2000 + ((w[5] - b'0') * 10 + (w[6] - b'0')) as i32;
            let month = MONTHS.iter().position(|m| *m == mon)? as u32 + 1;
            return NaiveDate::from_ymd_opt(year, month, day);
        }
    }
    None
}

/// Contract expiry: from the symbol, else from the symbol master.
pub(crate) fn contract_expiry(core: &Core, symbol: &str, exchange: &str) -> Option<NaiveDate> {
    parse_expiry_from_symbol(symbol, exchange)
        .or_else(|| core.symbol(symbol, exchange).and_then(|m| m.expiry))
}

/// Expiry-day settlement time (IST) on the exchanges outside the expiry-day
/// rule (web `EXCHANGE_CLOSE_TIMES`). Distinct from the MIS square-off
/// times, which are deliberately before the close: an expiring contract
/// trades right up to the closing bell. NFO and BFO settle when the
/// contract's own session ends ([`contract_session`]), a crypto contract
/// when its broker settles it (`SymbolMeta::settles_at`). The crypto time
/// below, Delta Exchange's 12:00 UTC, is for a contract the broker no longer
/// lists; the web settles all crypto then, four hours after CoinDCX's options
/// end.
pub fn exchange_close(exchange: &str) -> NaiveTime {
    let (h, m) = match exchange {
        "CDS" | "BCD" => (17, 0),
        "MCX" => (23, 30),
        "NCDEX" => (17, 0),
        "CRYPTO" => (17, 30),
        _ => (15, 30),
    };
    NaiveTime::from_hms_opt(h, m, 0).unwrap_or(NaiveTime::MIN)
}

/// Web `is_contract_expired_now`: whether a contract is to be treated as
/// expired at `now`. Timing follows `expiry_settlement_timing`: with
/// `expiry_day_close` (the default) a contract expires when it stops trading
/// on its expiry day, on NFO and BFO when its own session ends (15:30 for an
/// index future or option, the exchange close for a stock one); with
/// `next_day` only from the day after. Any date past expiry is expired under
/// both, which is what makes the catch-up after days away work. A contract
/// with no session on its expiry day settles from the day after.
pub(crate) fn is_contract_expired_now(
    core: &Core,
    symbol: &str,
    exchange: &str,
    now: NaiveDateTime,
    cfg: &SandboxConfig,
) -> bool {
    let expiry = contract_expiry(core, symbol, exchange);
    let close = || {
        core.symbol(symbol, exchange)
            .and_then(|m| m.settles_at)
            .unwrap_or_else(|| exchange_close(exchange))
    };
    expired_at(expiry, exchange, now, cfg, close, |day| {
        contract_session(core, symbol, exchange, expiry, day)
    })
}

/// The timing rule of [`is_contract_expired_now`], with the time its
/// exchange settles it asked of `close`, and the contract's session on its
/// expiry day of `session`, only when that decides.
pub(crate) fn expired_at(
    expiry: Option<NaiveDate>,
    exchange: &str,
    now: NaiveDateTime,
    cfg: &SandboxConfig,
    close: impl FnOnce() -> NaiveTime,
    session: impl FnOnce(NaiveDate) -> Option<SessionWindow>,
) -> bool {
    let Some(expiry) = expiry else {
        return false;
    };
    let today = now.date();
    if today > expiry {
        return true;
    }
    if today < expiry {
        return false;
    }
    if cfg.expiry_settlement_timing != ExpiryTiming::ExpiryDayClose {
        return false;
    }
    if EXPIRY_DAY_RULE_EXCHANGES.contains(&exchange) {
        let now_ms = ist_to_utc(now).timestamp_millis();
        return session(today).is_some_and(|w| now_ms >= w.end_ms);
    }
    now.time() >= close()
}

/// Web `contract_session_window`: the window a contract trades in on a date,
/// from the market calendar's window for its exchange and the contract's
/// terms. The master's underlying and type are used when it holds the
/// contract; otherwise the underlying its canonical symbol names, so an
/// expiring index contract still stops at 15:30 while no master is loaded.
fn contract_session(
    core: &Core,
    symbol: &str,
    exchange: &str,
    expiry: Option<NaiveDate>,
    on_date: NaiveDate,
) -> Option<SessionWindow> {
    let meta = core.symbol(symbol, exchange).unwrap_or_default();
    let terms = ContractTerms {
        underlying: meta
            .underlying
            .or_else(|| extract_underlying(symbol, exchange))
            .unwrap_or_default(),
        instrument_type: meta.instrument_type,
        expiry,
    };
    let calendar = (core.opts.session_window)(on_date, exchange);
    terms_session_window(calendar, exchange, Some(&terms), on_date)
}

/// Web `get_expiry_settlement_price`.
pub fn expiry_settlement_price(p: &PositionRow, cfg: &SandboxConfig) -> Decimal {
    let ltp = p.ltp.unwrap_or(Decimal::ZERO);
    if p.symbol.ends_with("CE") || p.symbol.ends_with("PE") {
        if cfg.option_expiry_settlement == OptionSettlement::Ltp && ltp > Decimal::ZERO {
            return ltp;
        }
        return Decimal::ZERO;
    }
    if ltp > Decimal::ZERO {
        ltp
    } else {
        p.average_price
    }
}

/// Settle one expired position in the caller's transaction (web
/// `sandbox/expiry_settlement.py`). The row is hidden from the session view
/// by stamping `updated_at` with the expiry date. `false` when it stays open:
/// something else settled or changed it, its margin could not be released, or
/// its contract size is not known.
pub(crate) fn settle_expired(
    conn: &Connection,
    core: &Core,
    cfg: &SandboxConfig,
    p: &PositionRow,
    now: &str,
) -> rusqlite::Result<bool> {
    if !claim_for_settlement(conn, p.id, p.quantity)? {
        return Ok(false);
    }
    let Some(mut p) = get_by_id(conn, p.id)? else {
        return Ok(false);
    };
    if p.quantity == 0 {
        return Ok(false);
    }
    let Some(size) = contract_size(core, &p) else {
        tracing::debug!(
            "Expired {} waits: the size of its contract is not known",
            p.symbol
        );
        return Ok(false);
    };
    let settle = expiry_settlement_price(&p, cfg);
    let close_pnl = realized_pnl(p.quantity, p.average_price, p.quantity.abs(), settle, size);
    let margin = p.margin_blocked;
    let outcome = funds::apply(conn, &p.user_id, cfg.starting_capital, now, |f| {
        funds::release(f, margin.min(f.used_margin), close_pnl, true)
    })?;
    if let Err(r) = outcome {
        tracing::warn!("Expired {} not settled yet: {}", p.symbol, r.0);
        return Ok(false);
    }
    let total = p.accumulated_realized_pnl + close_pnl;
    p.quantity = Quantity::ZERO;
    p.ltp = Some(settle);
    p.pnl = total;
    p.accumulated_realized_pnl = total;
    p.margin_blocked = Decimal::ZERO;
    p.updated_at = match contract_expiry(core, &p.symbol, &p.exchange) {
        Some(d) => ts(d.and_hms_opt(0, 0, 0).unwrap_or_default()),
        None => now.to_string(),
    };
    save(conn, &p)?;
    tracing::info!(
        "Settled expired sandbox position {} {} at {} (P&L {})",
        p.symbol,
        p.exchange,
        settle,
        close_pnl
    );
    Ok(true)
}

/// Settle every expired F&O position (all users). Returns how many.
pub(crate) fn cleanup_expired_contracts(
    conn: &Connection,
    core: &Core,
    cfg: &SandboxConfig,
    now: NaiveDateTime,
) -> rusqlite::Result<usize> {
    let now_s = ts(now);
    let mut n = 0;
    for p in list_open(conn, None)? {
        if !["NFO", "BFO", "MCX", "CDS", "BCD", "NCDEX", "CRYPTO"].contains(&p.exchange.as_str()) {
            continue;
        }
        if is_contract_expired_now(core, &p.symbol, &p.exchange, now, cfg)
            && settle_expired(conn, core, cfg, &p, &now_s)?
        {
            n += 1;
        }
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::sqlite::market_calendar::{ist_midnight_ms, parse_hhmm};

    #[test]
    fn expiry_is_parsed_from_the_symbol() {
        assert_eq!(
            parse_expiry_from_symbol("NIFTY06OCT2622400CE", "NFO"),
            NaiveDate::from_ymd_opt(2026, 10, 6)
        );
        assert_eq!(
            parse_expiry_from_symbol("CRUDEOIL19OCT26FUT", "MCX"),
            NaiveDate::from_ymd_opt(2026, 10, 19)
        );
        assert_eq!(parse_expiry_from_symbol("RELIANCE", "NSE"), None);
        assert_eq!(parse_expiry_from_symbol("NIFTY31XYZ26FUT", "NFO"), None);
    }

    /// A session from 09:15 to `close` (`HH:MM`) on whatever day is asked.
    fn closing_at(close: &'static str) -> impl FnOnce(NaiveDate) -> Option<SessionWindow> {
        move |day| {
            let midnight = ist_midnight_ms(day);
            Some(SessionWindow {
                start_ms: midnight + parse_hhmm("09:15").unwrap(),
                end_ms: midnight + parse_hhmm(close).unwrap(),
                is_special: false,
            })
        }
    }

    fn never_asked(_: NaiveDate) -> Option<SessionWindow> {
        panic!("the session decides nothing here")
    }

    /// [`expired_at`] with the exchange's own closing time.
    fn expires(
        expiry: Option<NaiveDate>,
        exchange: &str,
        now: NaiveDateTime,
        cfg: &SandboxConfig,
        session: impl FnOnce(NaiveDate) -> Option<SessionWindow>,
    ) -> bool {
        expired_at(
            expiry,
            exchange,
            now,
            cfg,
            || exchange_close(exchange),
            session,
        )
    }

    /// NFO and BFO expire when the contract's own session ends; the rest at
    /// their exchange close, without reading a session.
    #[test]
    fn expiry_day_close_timing() {
        let cfg = SandboxConfig::default();
        let d = NaiveDate::from_ymd_opt(2026, 12, 15);
        let at = |h, m| d.unwrap().and_hms_opt(h, m, 0).unwrap();
        assert!(!expires(d, "NFO", at(15, 29), &cfg, closing_at("15:30")));
        assert!(expires(d, "NFO", at(15, 30), &cfg, closing_at("15:30")));
        assert!(!expires(d, "BFO", at(15, 44), &cfg, closing_at("15:45")));
        assert!(expires(d, "BFO", at(15, 45), &cfg, closing_at("15:45")));
        assert!(!expires(d, "MCX", at(23, 29), &cfg, never_asked));
        assert!(expires(d, "MCX", at(23, 30), &cfg, never_asked));
        assert!(expires(d, "CDS", at(17, 0), &cfg, never_asked));
        // A crypto contract the broker no longer lists, at Delta's 12:00 UTC.
        assert!(!expires(d, "CRYPTO", at(17, 29), &cfg, never_asked));
        assert!(expires(d, "CRYPTO", at(17, 30), &cfg, never_asked));
        // Before and after the expiry day, the date alone decides.
        let eve = NaiveDate::from_ymd_opt(2026, 12, 14).unwrap();
        assert!(!expires(
            d,
            "NFO",
            eve.and_hms_opt(23, 59, 0).unwrap(),
            &cfg,
            never_asked
        ));
        let tomorrow = NaiveDate::from_ymd_opt(2026, 12, 16)
            .unwrap()
            .and_hms_opt(0, 0, 1)
            .unwrap();
        assert!(expires(d, "NFO", tomorrow, &cfg, never_asked));
        assert!(!expires(None, "NFO", tomorrow, &cfg, never_asked));
        let mut next_day = cfg.clone();
        next_day.expiry_settlement_timing = ExpiryTiming::NextDay;
        assert!(!expires(d, "NFO", at(23, 59), &next_day, never_asked));
        assert!(expires(d, "NFO", tomorrow, &next_day, never_asked));
    }

    /// Web position_manager: a contract with no session on its expiry day
    /// (the exchange shut, or an index contract whose day starts after
    /// 15:30) settles from the day after, never at a time of a session it
    /// did not have.
    #[test]
    fn no_session_on_the_expiry_day_settles_the_day_after() {
        let cfg = SandboxConfig::default();
        let d = NaiveDate::from_ymd_opt(2026, 12, 15);
        let late = d.unwrap().and_hms_opt(23, 59, 0).unwrap();
        assert!(!expires(d, "NFO", late, &cfg, |_| None));
        let next = NaiveDate::from_ymd_opt(2026, 12, 16)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap();
        assert!(expires(d, "NFO", next, &cfg, |_| None));
    }
}
