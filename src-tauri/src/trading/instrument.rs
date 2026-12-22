//! The facts an OpenScript run needs about its instrument, from the platform
//! (web `services/openscript_instrument_service.py`).
//!
//! The engine reads one record about the instrument a script runs on: tick
//! size, lot size, what kind of instrument it is, whether it reports volume and
//! open interest, the IANA zone, and its trading session. Every fact is read
//! from the platform's own data: the contract from the symbol master, the zone
//! and the session from the market calendar (admin-editable timings and its
//! holiday table, special sessions included). A fact the platform does not hold
//! is left out, which the engine reads as absent.
//!
//! The record states the exchange's regular window, which every historical bar
//! is read against; today's effective window (a special session, an evening
//! session on a holiday, an index contract's expiry day) travels beside it
//! under `today`.

use crate::brokers::common::symbols::{SymToken, SymbolGeneration};
use crate::db::sqlite::market_calendar::{self as cal, SessionWindow};
use crate::services::contract_session::{terms_session_window, ContractTerms};
use crate::services::market_calendar_service::read_session_window;
use crate::state::AppState;
use chrono::{Datelike, NaiveDate};
use serde_json::{json, Map, Value};
use std::time::{Duration, Instant};

const INDEX_EXCHANGES: &[&str] = &["NSE_INDEX", "BSE_INDEX", "MCX_INDEX", "GLOBAL_INDEX"];
const FNO_EXCHANGES: &[&str] = &["NFO", "BFO", "MCX", "CDS", "BCD", "NCDEX", "NCO", "CRYPTO"];
const CRYPTO_EXCHANGES: &[&str] = &["CRYPTO"];
const MINUTE_MS: i64 = 60_000;
const DAY_MINUTES: i64 = 24 * 60;

/// How long an answer is kept, and how many are kept.
pub const CACHE_TTL: Duration = Duration::from_secs(60);
pub const CACHE_MAX: usize = 256;

/// The exchange whose calendar an instrument trades on: an index is computed
/// while its cash market trades.
pub fn calendar_exchange(exchange: &str) -> &str {
    match exchange {
        "NSE_INDEX" => "NSE",
        "BSE_INDEX" => "BSE",
        other => other,
    }
}

/// A calendar offset from IST midnight as `"HH:MM"`. A close is exclusive and
/// rounded up to the next minute, so a day ending 23:59:59 ends at `"24:00"`.
pub fn clock(offset_ms: i64, closing: bool) -> String {
    let mut minutes = if closing {
        (offset_ms + MINUTE_MS - 1).div_euclid(MINUTE_MS)
    } else {
        offset_ms.div_euclid(MINUTE_MS)
    };
    if closing && minutes == DAY_MINUTES {
        return "24:00".into();
    }
    minutes = minutes.rem_euclid(DAY_MINUTES);
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

/// The record's word for an instrument, from its exchange and contract code.
pub fn instrument_type(exchange: &str, code: Option<&str>) -> Option<&'static str> {
    if INDEX_EXCHANGES.contains(&exchange) {
        return Some("index");
    }
    let kind = code?.trim().to_ascii_uppercase();
    match kind.as_str() {
        "INDEX" | "IDX" | "AMXIDX" => Some("index"),
        "CE" | "PE" => Some("option"),
        k if k.starts_with("OPT") => Some("option"),
        "PERPFUT" => Some("future"),
        k if k.starts_with("FUT") => Some("future"),
        "EQ" | "BE" => Some("equity"),
        "" if exchange == "NSE" || exchange == "BSE" => Some("equity"),
        "CUR" => Some("currency"),
        "COM" => Some("commodity"),
        _ => None,
    }
}

fn has_open_interest(exchange: &str, code: Option<&str>, kind: Option<&str>) -> bool {
    match kind {
        Some("future") | Some("option") => return true,
        Some("equity") | Some("index") => return false,
        _ => {}
    }
    if code.is_some_and(|c| c.trim().eq_ignore_ascii_case("SPOT")) {
        return false;
    }
    FNO_EXCHANGES.contains(&exchange)
}

/// A tick or lot size, or `None`: zero is not a size.
pub(crate) fn positive(value: f64) -> Option<Value> {
    if !value.is_finite() || value <= 0.0 {
        return None;
    }
    if value.fract() == 0.0 && value < 1e15 {
        Some(json!(value as i64))
    } else {
        Some(json!(value))
    }
}

/// Today's effective window for the contract: the calendar's, ended at
/// 15:30 for an NFO or BFO index future or option on its expiry day
/// (`services::contract_session`).
#[derive(Debug, Clone, PartialEq)]
pub struct Today {
    pub date: NaiveDate,
    /// `(start_ms, end_ms)` epoch milliseconds, or `None` when closed.
    pub window: Option<(i64, i64)>,
    pub is_special: bool,
}

impl Today {
    /// The record's today from a session window (`None` when closed).
    pub(crate) fn of(date: NaiveDate, window: Option<SessionWindow>) -> Self {
        Self {
            date,
            window: window.map(|w| (w.start_ms, w.end_ms)),
            is_special: window.is_some_and(|w| w.is_special),
        }
    }
}

/// Every spot market of the coin `symbol` trades (`BTCUSDT`, `BTCINR`), or
/// just `symbol` for any other contract.
pub(crate) fn coin_markets(master: &SymbolGeneration, symbol: &str, exchange: &str) -> Vec<String> {
    let spot = |r: &&SymToken| r.instrument_type == "SPOT";
    let Some(row) = master.by_symbol(exchange, symbol).filter(spot) else {
        return vec![symbol.to_string()];
    };
    master
        .search_prefix(&row.name, Some(exchange), usize::MAX)
        .into_iter()
        .filter(spot)
        .filter(|r| r.name == row.name)
        .map(|r| r.symbol.clone())
        .collect()
}

/// The record, from what the platform holds: the contract's master row and
/// its exact lot. Pure, so the shape is tested without a database.
pub fn facts(
    symbol: &str,
    exchange: &str,
    contract: Option<(&SymToken, f64)>,
    regular: Option<(i64, i64)>,
    today: Option<&Today>,
) -> Value {
    let code = contract.map(|(r, _)| r.instrument_type.as_str());
    let kind = instrument_type(exchange, code);
    let mut instrument = Map::new();
    instrument.insert("exchange".into(), json!(exchange));
    instrument.insert("timezone".into(), json!("Asia/Kolkata"));
    if let Some((r, lot)) = contract {
        if let Some(t) = positive(r.tick_size) {
            instrument.insert("tickSize".into(), t);
        }
        if let Some(l) = positive(lot) {
            instrument.insert("lotSize".into(), l);
        }
    }
    if let Some(k) = kind {
        instrument.insert("instrumentType".into(), json!(k));
    }
    instrument.insert("hasVolume".into(), json!(kind != Some("index")));
    instrument.insert(
        "hasOpenInterest".into(),
        json!(has_open_interest(exchange, code, kind)),
    );
    let cal_ex = calendar_exchange(exchange);
    if let Some((start, end)) = regular {
        let days: Vec<u32> = if CRYPTO_EXCHANGES.contains(&cal_ex) {
            (1..=7).collect()
        } else {
            (1..=5).collect()
        };
        instrument.insert(
            "session".into(),
            json!({"start": clock(start, false), "end": clock(end, true), "days": days}),
        );
    }
    let today_json = match (regular, today) {
        (Some(_), Some(t)) => {
            let mut m = Map::new();
            m.insert("date".into(), json!(t.date.format("%Y-%m-%d").to_string()));
            m.insert("open".into(), json!(t.window.is_some()));
            m.insert(
                "isSpecial".into(),
                json!(t.is_special && t.window.is_some()),
            );
            if let Some((s, e)) = t.window {
                let midnight = cal::ist_midnight_ms(t.date);
                m.insert(
                    "session".into(),
                    json!({
                        "start": clock(s - midnight, false),
                        "end": clock(e - midnight, true),
                        "days": [t.date.weekday().number_from_monday()],
                    }),
                );
            }
            Value::Object(m)
        }
        _ => Value::Null,
    };
    json!({
        "symbol": symbol,
        "contractFound": contract.is_some(),
        "instrument": Value::Object(instrument),
        "today": today_json,
    })
}

type FactsKey = (String, String, NaiveDate);

/// The facts with a short, bounded cache in front of the database reads
/// (KEY-01 cache rules): at most [`CACHE_MAX`] answers for [`CACHE_TTL`],
/// each tagged with the symbol-master generation it was read from, so an
/// answer from a master that was cleared (logout) or replaced is never
/// served, and filled through the generation read before the read, so a
/// `clear` meanwhile keeps it out.
pub struct FactsCache {
    held: crate::cache::TtlCache<FactsKey, (u64, Value)>,
}

impl Default for FactsCache {
    fn default() -> Self {
        Self {
            held: crate::cache::TtlCache::new(CACHE_MAX, CACHE_TTL),
        }
    }
}

impl FactsCache {
    pub fn len(&self) -> usize {
        self.held.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn clear(&self) {
        self.held.clear();
    }

    /// The record for one symbol on one date, read through the cache.
    pub fn get(&self, ctx: &AppState, symbol: &str, exchange: &str, date: NaiveDate) -> Value {
        let key = (symbol.to_string(), exchange.to_string(), date);
        let now = Instant::now();
        let master = ctx.symbols.snapshot().id();
        let (hit, gen) = self.held.get_with_generation(&key, now);
        if let Some((id, v)) = hit {
            if id == master {
                return v;
            }
        }
        let (value, trusted) = read(ctx, symbol, exchange, date);
        if trusted {
            self.held.fill(key, (master, value.clone()), gen, now);
        }
        value
    }
}

/// Read the record from the symbol master and the calendar. The second half
/// says whether every read ran (an answer from a failed read is not cached).
fn read(ctx: &AppState, symbol: &str, exchange: &str, date: NaiveDate) -> (Value, bool) {
    let master = ctx.symbols.snapshot();
    let contract = master
        .by_symbol(exchange, symbol)
        .map(|r| (r, master.exact_lot(r)));
    let cal_ex = calendar_exchange(exchange).to_string();
    let conn = match ctx.sqlite.conn() {
        Ok(c) => c,
        Err(e) => {
            tracing::error!("Could not read the market calendar: {}", e);
            return (facts(symbol, exchange, contract, None, None), false);
        }
    };
    let regular = cal::all_timings(&conn).ok().and_then(|list| {
        list.into_iter()
            .find(|t| t.exchange == cal_ex)
            .map(|t| (t.start_offset, t.end_offset))
    });
    drop(conn);
    let (calendar, trusted) = match read_session_window(ctx, date, &cal_ex) {
        Ok(window) => (window, true),
        Err(e) => {
            tracing::error!("Could not read the market calendar: {}", e);
            (None, false)
        }
    };
    let terms = contract.map(|(r, _)| ContractTerms::from_row(r));
    let today = Today::of(
        date,
        terms_session_window(calendar, &cal_ex, terms.as_ref(), date),
    );
    (
        facts(symbol, exchange, contract, regular, Some(&today)),
        trusted,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(kind: &str, tick: f64, lot: i32) -> SymToken {
        SymToken {
            symbol: "X".into(),
            brsymbol: String::new(),
            name: String::new(),
            exchange: "NFO".into(),
            brexchange: String::new(),
            token: "1".into(),
            expiry: String::new(),
            strike: 0.0,
            lot_size: lot,
            instrument_type: kind.into(),
            tick_size: tick,
        }
    }

    #[test]
    fn clock_rounds_a_close_up_and_spells_midnight() {
        assert_eq!(clock(9 * 3_600_000 + 15 * 60_000, false), "09:15");
        assert_eq!(clock(86_399_000, true), "24:00");
        assert_eq!(clock(15 * 3_600_000 + 30 * 60_000, true), "15:30");
        assert_eq!(clock(24 * 3_600_000 + 15 * 60_000, true), "00:15");
    }

    #[test]
    fn kinds_follow_the_contract_code() {
        assert_eq!(instrument_type("NSE_INDEX", None), Some("index"));
        assert_eq!(instrument_type("NFO", Some("OPTIDX")), Some("option"));
        assert_eq!(instrument_type("NFO", Some("CE")), Some("option"));
        assert_eq!(instrument_type("MCX", Some("FUTCOM")), Some("future"));
        assert_eq!(instrument_type("NSE", Some("")), Some("equity"));
        assert_eq!(instrument_type("NSE", None), None);
        assert_eq!(instrument_type("CRYPTO", Some("PERPFUT")), Some("future"));
    }

    #[test]
    fn record_shape() {
        let r = row("FUTIDX", 0.05, 75);
        let date = NaiveDate::from_ymd_opt(2026, 10, 5).unwrap();
        let midnight = cal::ist_midnight_ms(date);
        let today = Today {
            date,
            window: Some((midnight + 33_300_000, midnight + 55_800_000)),
            is_special: false,
        };
        let v = facts(
            "NIFTYFUT",
            "NFO",
            Some((&r, 75.0)),
            Some((33_300_000, 55_800_000)),
            Some(&today),
        );
        assert_eq!(v["contractFound"], true);
        assert_eq!(v["instrument"]["tickSize"], 0.05);
        assert_eq!(v["instrument"]["lotSize"], 75);
        assert_eq!(v["instrument"]["instrumentType"], "future");
        assert_eq!(v["instrument"]["hasOpenInterest"], true);
        assert_eq!(v["instrument"]["hasVolume"], true);
        assert_eq!(
            v["instrument"]["session"],
            json!({"start": "09:15", "end": "15:30", "days": [1, 2, 3, 4, 5]})
        );
        assert_eq!(v["today"]["open"], true);
        assert_eq!(v["today"]["session"]["days"], json!([1]));

        let v = facts("NIFTY", "NSE_INDEX", None, None, None);
        assert_eq!(v["contractFound"], false);
        assert_eq!(v["instrument"]["hasVolume"], false);
        assert!(v["instrument"].get("session").is_none());
        assert_eq!(v["today"], Value::Null);

        // A coin sold in fractions: the script gets the lot as it is, not
        // the 1 of the master's whole column.
        let coin = row("SPOT", 0.1, 1);
        let v = facts("BTCINR", "CRYPTO", Some((&coin, 0.00001)), None, None);
        assert_eq!(v["instrument"]["lotSize"], 0.00001);
    }

    #[test]
    fn a_coin_is_one_balance_across_its_markets() {
        let spot = |symbol: &str, name: &str| SymToken {
            symbol: symbol.into(),
            brsymbol: symbol.into(),
            exchange: "CRYPTO".into(),
            token: symbol.into(),
            name: name.into(),
            ..row("SPOT", 0.1, 1)
        };
        let mut future = spot("BTCUSDTFUT", "BTC");
        future.instrument_type = "PERPFUT".into();
        let master = SymbolGeneration::build(
            vec![
                spot("BTCINR", "BTC"),
                spot("BTCUSDT", "BTC"),
                spot("BTCDOMUSDT", "BTCDOM"),
                future,
            ],
            1,
        );
        assert_eq!(
            coin_markets(&master, "BTCUSDT", "CRYPTO"),
            ["BTCINR", "BTCUSDT"]
        );
        for only in ["BTCUSDTFUT", "NOSUCH"] {
            assert_eq!(coin_markets(&master, only, "CRYPTO"), [only]);
        }
    }

    /// KEY-01: an answer read from a master that a logout cleared is not
    /// served afterwards, and the cache stays bounded.
    #[tokio::test]
    async fn facts_from_a_cleared_master_are_never_served() {
        use crate::brokers::common::symbols::tests::row as master_row;
        let t = crate::state::testing::build(
            crate::brokers::BrokerRegistry::with(vec![]),
            chrono::Utc::now(),
        );
        let ctx = &t.ctx;
        ctx.load_symbol_cache(vec![master_row("SBIN", "SBIN-EQ", "NSE", "3045")]);
        let date = NaiveDate::from_ymd_opt(2026, 10, 5).unwrap();
        let cache = FactsCache::default();
        assert_eq!(cache.get(ctx, "SBIN", "NSE", date)["contractFound"], true);
        ctx.clear_symbol_cache();
        assert_eq!(
            cache.get(ctx, "SBIN", "NSE", date)["contractFound"],
            false,
            "served from the master the logout cleared"
        );
        for i in 0..(CACHE_MAX * 2) {
            cache.get(ctx, &format!("S{}", i), "NSE", date);
        }
        assert!(cache.len() <= CACHE_MAX);
        cache.clear();
        assert!(cache.is_empty());
    }

    /// A calendar that cannot be read leaves `today` shut, and that answer is
    /// not kept: once the calendar reads again, the next run gets its
    /// session.
    #[tokio::test]
    async fn a_failed_calendar_read_is_not_cached() {
        use crate::brokers::common::symbols::tests::row as master_row;
        let t = crate::state::testing::build(
            crate::brokers::BrokerRegistry::with(vec![]),
            chrono::Utc::now(),
        );
        let ctx = &t.ctx;
        ctx.load_symbol_cache(vec![master_row("SBIN", "SBIN-EQ", "NSE", "3045")]);
        let rename = |from: &str, to: &str| {
            let conn = ctx.sqlite.conn().unwrap();
            conn.execute_batch(&format!("ALTER TABLE {from} RENAME TO {to}"))
                .unwrap();
        };
        // Monday 5 October 2026, a trading day.
        let date = NaiveDate::from_ymd_opt(2026, 10, 5).unwrap();
        let cache = FactsCache::default();
        rename("market_holidays", "market_holidays_gone");
        assert_eq!(cache.get(ctx, "SBIN", "NSE", date)["today"]["open"], false);
        rename("market_holidays_gone", "market_holidays");
        assert_eq!(
            cache.get(ctx, "SBIN", "NSE", date)["today"]["open"],
            true,
            "the answer from the failed read was kept"
        );
    }

    /// Web test_contract_session.py (the OpenScript record): on Tuesday 29
    /// December 2026, a NIFTY expiry and the monthly stock expiry, the
    /// expiring NIFTY option's `today` ends at 15:30 and is special; the next
    /// NIFTY expiry and the expiring stock option run to the 15:45 close.
    #[tokio::test]
    async fn today_is_the_contracts_own_session() {
        use crate::brokers::common::symbols::tests::row as master_row;
        let t = crate::state::testing::build(
            crate::brokers::BrokerRegistry::with(vec![]),
            chrono::Utc::now(),
        );
        let ctx = &t.ctx;
        let contract = |symbol: &str, name: &str, expiry: &str| {
            let mut r = master_row(symbol, symbol, "NFO", symbol);
            r.name = name.into();
            r.expiry = expiry.into();
            r.instrument_type = if symbol.ends_with("FUT") { "FUT" } else { "CE" }.into();
            r
        };
        ctx.load_symbol_cache(vec![
            contract("NIFTY29DEC2625000CE", "NIFTY", "29-DEC-26"),
            contract("NIFTY29DEC26FUT", "NIFTY", "29-DEC-26"),
            contract("NIFTY05JAN2725000CE", "NIFTY", "05-JAN-27"),
            contract("RELIANCE29DEC261400CE", "RELIANCE", "29-DEC-26"),
        ]);
        let date = NaiveDate::from_ymd_opt(2026, 12, 29).unwrap();
        let today = |symbol: &str| read(ctx, symbol, "NFO", date).0["today"].clone();
        for expiring in ["NIFTY29DEC2625000CE", "NIFTY29DEC26FUT"] {
            let v = today(expiring);
            assert_eq!(v["open"], true, "{expiring}");
            assert_eq!(v["isSpecial"], true, "{expiring}");
            assert_eq!(
                v["session"],
                json!({"start": "09:15", "end": "15:30", "days": [2]}),
                "{expiring}"
            );
        }
        for running in ["NIFTY05JAN2725000CE", "RELIANCE29DEC261400CE"] {
            let v = today(running);
            assert_eq!(v["isSpecial"], false, "{running}");
            assert_eq!(v["session"]["end"], "15:45", "{running}");
        }
        // The regular window every bar is read against stays the exchange's.
        let v = read(ctx, "NIFTY29DEC2625000CE", "NFO", date).0;
        assert_eq!(v["instrument"]["session"]["end"], "15:45");
    }

    /// `today` reads the calendar as the web's `get_effective_session_window`
    /// does: a trading holiday that does not list the exchange keeps it open
    /// with its usual hours, and a holiday's own evening window is special.
    #[tokio::test]
    async fn today_follows_the_effective_calendar() {
        let t = crate::state::testing::build(
            crate::brokers::BrokerRegistry::with(vec![]),
            chrono::Utc::now(),
        );
        let ctx = &t.ctx;
        let republic_day = NaiveDate::from_ymd_opt(2026, 1, 26).unwrap();
        let nco = read(ctx, "X", "NCO", republic_day).0["today"].clone();
        assert_eq!(nco["open"], true);
        assert_eq!(nco["isSpecial"], false);
        assert_eq!(nco["session"]["end"], "23:55");
        let makar = NaiveDate::from_ymd_opt(2026, 1, 15).unwrap();
        let mcx = read(ctx, "X", "MCX", makar).0["today"].clone();
        assert_eq!(mcx["open"], true);
        assert_eq!(mcx["isSpecial"], true);
        let nse = read(ctx, "X", "NSE", republic_day).0["today"].clone();
        assert_eq!(nse["open"], false);
    }
}
