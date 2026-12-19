//! CoinDCX master contract (web `database/master_contract_db.py`), from
//! three public sources, no authentication:
//!
//! * spot: `GET /exchange/v1/markets_details`, every market in one call;
//! * futures: `GET .../futures/data/active_instruments`, then one
//!   `GET .../futures/data/instrument?pair=` per pair;
//! * options: `GET public.coindcx.com/api/v1/options/instruments`.
//!
//! OpenAlgo symbols, exchange `CRYPTO` (web
//! `docs/prompt/crypto-symbol-format.md`): spot `BTCINR` (the market name),
//! perpetual `BTCUSDFUT` (the underlying plus `USDFUT`, the name the option
//! tools look an underlying's perpetual up by), option `BTC17DEC2644250CE`.
//! Tokens: a futures token is its pair (`B-BTC_USDT`), a spot token `S:`
//! plus the pair (the pair alone names the futures contract too), an
//! option's its CoinDCX symbol. A segment that comes back empty fails the
//! download, so the stored master is kept.

use super::mapping::{to_number, EXCHANGE, MARGIN_CURRENCY, SPOT_TOKEN_PREFIX};
use super::CoinDcxBroker;
use crate::brokers::common::symbols::SymToken;
use crate::brokers::types::MasterContract;
use crate::error::{AppError, Result};
use chrono::{TimeZone, Utc};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::time::Duration;

/// `brexchange` of every row.
pub const BREXCHANGE: &str = "COINDCX";
/// A refresh that loses more than this share of futures detail calls fails
/// (web `MAX_FAILED_INSTRUMENT_SHARE`).
const MAX_FAILED_INSTRUMENT_SHARE: f64 = 0.02;
const MASTER_TIMEOUT: Duration = Duration::from_secs(60);

/// One master row with the exact sizes the shared row cannot carry.
#[derive(Debug, Clone, PartialEq)]
pub struct MasterRow {
    pub row: SymToken,
    /// The lot size as CoinDCX gives it (`0.0001` BTC), when known.
    pub lot: Option<f64>,
    /// The futures contract multiplier (`unit_contract_value`).
    pub contract_value: f64,
}

/// `BTC-INR` / `B-BTC_USDT` market names -> `BTCINR` (web `spot_symbol`).
pub fn spot_symbol(name: &str) -> String {
    name.replace(['-', '_'], "").to_ascii_uppercase()
}

/// `B-BTC_USDT` -> `BTC` (web `futures_underlying`).
pub fn futures_underlying(pair: &str) -> String {
    let body = pair.split_once('-').map(|(_, b)| b).unwrap_or(pair);
    body.split('_').next().unwrap_or("").to_ascii_uppercase()
}

/// `B-BTC_USDT` -> `BTCUSDFUT` (web `futures_symbol`).
pub fn futures_symbol(pair: &str) -> String {
    format!("{}USDFUT", futures_underlying(pair))
}

fn s<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

/// The larger of the step and the minimum quantity (web `max(step, min_qty,
/// 0.0) or None`).
fn lot_of(step: Option<f64>, min_qty: Option<f64>) -> Option<f64> {
    let lot = [step, min_qty, Some(0.0)]
        .into_iter()
        .flatten()
        .fold(0.0_f64, f64::max);
    (lot > 0.0).then_some(lot)
}

fn row(
    token: String,
    symbol: String,
    brsymbol: String,
    name: String,
    instrument_type: &str,
) -> SymToken {
    SymToken {
        symbol,
        brsymbol,
        name,
        exchange: EXCHANGE.into(),
        brexchange: BREXCHANGE.into(),
        token,
        expiry: String::new(),
        strike: 0.0,
        lot_size: 1,
        instrument_type: instrument_type.into(),
        tick_size: 0.0,
    }
}

/// Active spot markets -> rows (web `process_spot_markets`).
pub fn spot_rows(markets: &[Value]) -> Vec<MasterRow> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for m in markets {
        if s(m, "status") != "active" {
            continue;
        }
        let (name, pair) = (s(m, "coindcx_name"), s(m, "pair"));
        if name.is_empty() || pair.is_empty() || !seen.insert(name.to_string()) {
            continue;
        }
        let coin = match s(m, "target_currency_short_name") {
            "" => name,
            c => c,
        };
        let mut r = row(
            format!("{}{}", SPOT_TOKEN_PREFIX, pair),
            spot_symbol(name),
            name.into(),
            coin.to_ascii_uppercase(),
            "SPOT",
        );
        r.tick_size = to_number(m.get("base_currency_precision"))
            .map(|p| 10f64.powi(-(p as i32)))
            .unwrap_or(0.0);
        out.push(MasterRow {
            row: r,
            lot: lot_of(to_number(m.get("step")), to_number(m.get("min_quantity"))),
            contract_value: 1.0,
        });
    }
    out
}

/// Active futures instruments that are not exit-only -> rows (web
/// `process_futures_instruments`).
pub fn futures_rows(instruments: &[Value]) -> Vec<MasterRow> {
    let mut out = Vec::new();
    for i in instruments {
        let exit_only = i
            .get("exit_only")
            .is_some_and(|v| v.as_bool() == Some(true));
        let pair = s(i, "pair");
        if s(i, "status") != "active" || exit_only || pair.is_empty() {
            continue;
        }
        let mut r = row(
            pair.into(),
            futures_symbol(pair),
            pair.into(),
            futures_underlying(pair),
            "PERPFUT",
        );
        r.tick_size = to_number(i.get("price_increment")).unwrap_or(0.0);
        out.push(MasterRow {
            row: r,
            lot: lot_of(
                to_number(i.get("quantity_increment")),
                to_number(i.get("min_quantity")),
            ),
            contract_value: to_number(i.get("unit_contract_value"))
                .filter(|v| *v != 0.0)
                .unwrap_or(1.0),
        });
    }
    out
}

/// `44250` for a whole strike, else Python's `str(float)` (`0.5`).
fn strike_text(strike: f64) -> String {
    if strike.fract() == 0.0 && strike.abs() < 1e15 {
        format!("{}", strike as i64)
    } else {
        format!("{}", strike)
    }
}

/// Active option contracts -> rows (web `process_option_instruments`): the
/// expiry is `expiryTime` (ms) in IST.
pub fn option_rows(instruments: &[Value]) -> Vec<MasterRow> {
    let mut out = Vec::new();
    for i in instruments {
        if i.get("isActive") != Some(&Value::Bool(true)) {
            continue;
        }
        let kind = match s(i, "optionsType") {
            "Call" => "CE",
            "Put" => "PE",
            _ => continue,
        };
        let (symbol, base) = (s(i, "symbol"), s(i, "baseCoin"));
        let strike = to_number(i.get("strikePrice")).unwrap_or(0.0);
        let expiry = to_number(i.get("expiryTime"))
            .filter(|ms| *ms > 0.0)
            .and_then(|ms| Utc.timestamp_millis_opt(ms as i64).single())
            .map(|t| t.with_timezone(&crate::clock::ist_offset()));
        let (Some(expiry), false, false, true) =
            (expiry, symbol.is_empty(), base.is_empty(), strike != 0.0)
        else {
            continue;
        };
        let underlying = base.to_ascii_uppercase();
        let mut r = row(
            symbol.into(),
            format!(
                "{}{}{}{}",
                underlying,
                expiry.format("%d%b%y").to_string().to_ascii_uppercase(),
                strike_text(strike),
                kind
            ),
            symbol.into(),
            underlying,
            kind,
        );
        r.expiry = expiry.format("%d-%b-%y").to_string().to_ascii_uppercase();
        r.strike = strike;
        r.tick_size =
            to_number(i.get("priceFilter").and_then(|f| f.get("tickSize"))).unwrap_or(0.0);
        out.push(MasterRow {
            row: r,
            lot: to_number(i.get("lotSizeFilter").and_then(|f| f.get("qtyStep"))),
            contract_value: 1.0,
        });
    }
    out
}

/// The three segments as one master; a token seen twice keeps its first
/// row (web `replace_symtoken_table`). A whole lot size goes in the row; a
/// fractional one is kept beside it with the row at 1, so the symbol API
/// serves the exact size as the web does (as Delta Exchange's master).
pub fn assemble(segments: [Vec<MasterRow>; 3]) -> MasterContract {
    let mut seen = HashSet::new();
    let mut rows = Vec::new();
    let mut contract_values = HashMap::new();
    let mut lot_sizes = HashMap::new();
    for mut m in segments.into_iter().flatten() {
        if !seen.insert(m.row.token.clone()) {
            continue;
        }
        match m.lot {
            Some(l) if l >= 1.0 && l.fract() == 0.0 && l <= f64::from(i32::MAX) => {
                m.row.lot_size = l as i32;
            }
            Some(l) if l.is_finite() && l > 0.0 => {
                lot_sizes.insert(m.row.token.clone(), l);
            }
            _ => {}
        }
        contract_values.insert(m.row.token.clone(), m.contract_value);
        rows.push(m.row);
    }
    MasterContract {
        rows,
        contract_values,
        lot_sizes,
    }
}

fn download_failed(what: &str, status: u16) -> AppError {
    AppError::Broker(format!(
        "CoinDCX {} failed (HTTP {}). Try the download again shortly.",
        what, status
    ))
}

async fn spot_markets(b: &CoinDcxBroker) -> Result<Vec<Value>> {
    let r = b
        .rest()
        .api_get("/exchange/v1/markets_details", &[], Some(MASTER_TIMEOUT))
        .await?;
    match r.list() {
        Some(l) if r.ok() && !l.is_empty() => Ok(l.clone()),
        _ => Err(download_failed("markets_details", r.status)),
    }
}

async fn futures_instruments(b: &CoinDcxBroker) -> Result<Vec<Value>> {
    let r = b
        .rest()
        .api_get(
            "/exchange/v1/derivatives/futures/data/active_instruments",
            &[("margin_currency_short_name[]", MARGIN_CURRENCY.into())],
            Some(MASTER_TIMEOUT),
        )
        .await?;
    let pairs: Vec<String> = match r.list() {
        Some(l) if r.ok() && !l.is_empty() => l
            .iter()
            .filter_map(|p| p.as_str().map(str::to_string))
            .collect(),
        _ => return Err(download_failed("active_instruments", r.status)),
    };
    let mut instruments = Vec::new();
    let mut failed = Vec::new();
    for pair in &pairs {
        let detail = b
            .rest()
            .api_get(
                "/exchange/v1/derivatives/futures/data/instrument",
                &[
                    ("pair", pair.clone()),
                    ("margin_currency_short_name", MARGIN_CURRENCY.into()),
                ],
                None,
            )
            .await;
        match detail {
            Ok(d) if d.ok() => match d.data.as_ref().and_then(|v| v.get("instrument")) {
                Some(i @ Value::Object(_)) => instruments.push(i.clone()),
                _ => failed.push(pair.clone()),
            },
            Err(e @ AppError::Busy(_)) => return Err(e),
            _ => failed.push(pair.clone()),
        }
    }
    let allowed = ((pairs.len() as f64 * MAX_FAILED_INSTRUMENT_SHARE) as usize).max(1);
    if failed.len() > allowed {
        return Err(AppError::Broker(format!(
            "CoinDCX futures download incomplete: {} of {} instrument calls failed",
            failed.len(),
            pairs.len()
        )));
    }
    if !failed.is_empty() {
        tracing::warn!(
            "CoinDCX futures instruments skipped (detail call failed): {}",
            failed.join(", ")
        );
    }
    Ok(instruments)
}

async fn option_instruments(b: &CoinDcxBroker) -> Result<Vec<Value>> {
    let r = b
        .rest()
        .public_get("/api/v1/options/instruments", &[], Some(MASTER_TIMEOUT))
        .await?;
    match r
        .data
        .as_ref()
        .and_then(|v| v.get("data"))
        .and_then(Value::as_array)
    {
        Some(l) if r.ok() && !l.is_empty() => Ok(l.clone()),
        _ => Err(download_failed("options instruments", r.status)),
    }
}

fn require(rows: Vec<MasterRow>, what: &str) -> Result<Vec<MasterRow>> {
    if rows.is_empty() {
        return Err(AppError::Broker(format!(
            "CoinDCX returned no active {}",
            what
        )));
    }
    Ok(rows)
}

/// Download spot markets, futures instruments and options (web
/// `master_contract_download`).
pub async fn download(b: &CoinDcxBroker) -> Result<MasterContract> {
    let spot = require(spot_rows(&spot_markets(b).await?), "spot markets")?;
    let futures = require(
        futures_rows(&futures_instruments(b).await?),
        "futures instruments",
    )?;
    let options = require(
        option_rows(&option_instruments(b).await?),
        "option contracts",
    )?;
    tracing::info!(
        "CoinDCX master: {} spot, {} futures, {} options",
        spot.len(),
        futures.len(),
        options.len()
    );
    Ok(assemble([spot, futures, options]))
}
