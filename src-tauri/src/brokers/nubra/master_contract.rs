//! Nubra master contract (web `database/master_contract_db.py`).
//!
//! * Instruments: `GET /refdata/refdata/{YYYY-MM-DD}?exchange={NSE,BSE,MCX}`
//!   with the session headers; rows under `refdata`. An exchange that fails
//!   or sends nothing fails the whole download (the web skips it), so the
//!   stored master is kept rather than replaced by a partial one.
//! * Indices: `GET /public/indexes?format=csv` (no authentication), columns
//!   `EXCHANGE, INDEX_SYMBOL, ZANSKAR_INDEX_SYMBOL, INDEX_NAME`.
//!
//! `token` is Nubra's `ref_id` (what the order API takes); an index has none,
//! and its token is `INDEX_SYMBOL`, the one name Market Data V2 knows every
//! index by (web openalgo#2928). A table downloaded by 1.0.14 or earlier holds
//! `ZANSKAR_INDEX_SYMBOL` there ([`renamed_index`]). NSE / BSE rows
//! that are not `STOCK` live under NFO / BFO. Expiry (`YYYYMMDD` int) is
//! stored `DD-MMM-YY`; strike and tick size are paise. F&O symbols follow
//! the OpenAlgo format `[asset][DDMMMYY]FUT` / `[asset][DDMMMYY][strike][CE|PE]`.
//! A stock drops only its `-EQ` series suffix, never into a duplicate;
//! indices are typed `EQ` (their `_INDEX` exchange marks them); a segment
//! that parses to no rows fails the download; the newest listing wins a
//! symbol listed twice (web openalgo#2798).

use super::{refused, NubraBroker, DEVICE_ID};
use crate::brokers::common::http::DOWNLOAD_TIMEOUT;
use crate::brokers::common::master_contract::{
    format_expiry, future_symbol, option_symbol, part_missing, rename, split_csv_line, CsvHeader,
};
use crate::brokers::types::*;
use crate::error::{AppError, Result};
use chrono::NaiveDate;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// web `nubra_to_openalgo_index`. The web lists NIFTYLOWVOL, Nubra's Nifty Low
/// Volatility 50, as NIFTY100LOWVOL30, and leaves the real Nifty100 Low
/// Volatility 30, NT100LOW30, without its OpenAlgo symbol.
pub const INDEX_RENAMES: &[(&str, &str)] = &[
    ("INDIA_VIX", "INDIAVIX"),
    ("NIFTYALPHA", "NIFTYALPHA50"),
    ("NIFTYCDTY", "NIFTYCOMMODITIES"),
    ("NIFTYCONSUMP", "NIFTYCONSUMPTION"),
    ("NIFTYDIVOPPT", "NIFTYDIVOPPS50"),
    ("NIFTYGSCOMP", "NIFTYGSCOMPSITE"),
    ("NIFTYINFRAST", "NIFTYINFRA"),
    ("LIX15MIDCAP", "NIFTYMIDLIQ15"),
    ("NIFTYMIDCAP", "NIFTYMIDCAP100"),
    ("NIFTYSMALL", "NIFTYSMLCAP100"),
    ("NIFTYSMALLCAP250", "NIFTYSMLCAP250"),
    ("NIFTYSMALLCAP50", "NIFTYSMLCAP50"),
    ("NIFTYMIDSMALL400", "NIFTYMIDSML400"),
    ("NIFTYEQWGT", "NIFTY50EQLWGT"),
    ("NIFTY100WEIGHT", "NIFTY100EQLWGT"),
    ("LIQ15", "NIFTY100LIQ15"),
    ("NT100LOW30", "NIFTY100LOWVOL30"),
    ("NIFTYLOWVOL", "NIFTYLOWVOL50"),
    ("NSEQ30", "NIFTY100QUALTY30"),
    ("NIFTY200QLTY30", "NIFTY200QUALTY30"),
    ("NIFTYPR1X", "NIFTY50PR1XINV"),
    ("NIFTYPR2X", "NIFTY50PR2XLEV"),
    ("NIFTYTR1X", "NIFTY50TR1XINV"),
    ("NIFTYTR2X", "NIFTY50TR2XLEV"),
    ("NIFTYV20", "NIFTY50VALUE20"),
    ("NIFTY10YRBMGSEC", "NIFTYGS10YR"),
    ("NIFTY10YRBMSECCP", "NIFTYGS10YRCLN"),
    ("NIFTY11-15YRGSEC", "NIFTYGS1115YR"),
    ("NIFTY15YRABOVEGSEC", "NIFTYGS15YRPLUS"),
    ("NIFTY4-8YRGESC", "NIFTYGS48YR"),
    ("NIFTY8-13YRGSEC", "NIFTYGS813YR"),
    ("NIFTYSERVICE", "NIFTYSERVSECTOR"),
    ("NIFTYPTBNK", "NIFTYPVTBANK"),
    ("NIFTY50DIVPOINT", "NIFTY50DIVPOINT"),
    ("SNXT50", "BSESENSEXNEXT50"),
    ("MID150", "BSE150MIDCAPINDEX"),
    ("LMI250", "BSE250LARGEMIDCAPINDEX"),
    ("MSL400", "BSE400MIDSMALLCAPINDEX"),
    ("AUTO", "BSEAUTO"),
    ("BSECG", "BSECAPITALGOODS"),
    ("BSECD", "BSECONSUMERDURABLES"),
    ("CPSE", "BSECPSE"),
    ("DOL100", "BSEDOLLEX100"),
    ("DOL200", "BSEDOLLEX200"),
    ("DOL30", "BSEDOLLEX30"),
    ("ENERGY", "BSEENERGY"),
    ("BSEFMC", "BSEFASTMOVINGCONSUMERGOODS"),
    ("FINSER", "BSEFINANCIALSERVICES"),
    ("BSEHC", "BSEHEALTHCARE"),
    ("INDSTR", "BSEINDUSTRIALS"),
    ("BSEIT", "BSEINFORMATIONTECHNOLOGY"),
    ("BSEIPO", "BSEIPO"),
    ("LRGCAP", "BSELARGECAP"),
    ("METAL", "BSEMETAL"),
    ("MIDCAP", "BSEMIDCAP"),
    ("MIDSEL", "BSEMIDCAPSELECTINDEX"),
    ("OILGAS", "BSEOIL&GAS"),
    ("POWER", "BSEPOWER"),
    ("BSEPSU", "BSEPSU"),
    ("REALTY", "BSEREALTY"),
    ("SMLCAP", "BSESMALLCAP"),
    ("SMLSEL", "BSESMALLCAPSELECTINDEX"),
    ("SMEIPO", "BSESMEIPO"),
    ("TECK", "BSETECK"),
    ("TELCOM", "BSETELECOM"),
];

/// Nubra's `INDEX_SYMBOL` for the OpenAlgo symbol of an index that is renamed:
/// [`INDEX_RENAMES`] read backwards.
pub(super) fn renamed_index(symbol: &str) -> Option<&'static str> {
    INDEX_RENAMES
        .iter()
        .find(|(_, renamed)| *renamed == symbol)
        .map(|(listed, _)| *listed)
}

/// Exchanges whose refdata is downloaded.
pub const REFDATA_EXCHANGES: &[&str] = &["NSE", "BSE", "MCX"];

/// Segments a download must come out of with rows (web
/// `REQUIRED_EXCHANGES`). BFO is left out: Nubra may list no BSE
/// derivatives on a given day.
pub const REQUIRED_EXCHANGES: &[&str] = &["NSE", "NFO", "BSE", "MCX", "NSE_INDEX", "BSE_INDEX"];

fn text(v: &Value, k: &str) -> String {
    match v.get(k) {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Number(n)) => match n.as_i64() {
            Some(i) => i.to_string(),
            None => n.to_string(),
        },
        _ => String::new(),
    }
}

fn number(v: &Value, k: &str) -> f64 {
    match v.get(k) {
        Some(Value::Number(n)) => n.as_f64().unwrap_or(0.0),
        Some(Value::String(s)) => s.trim().parse().unwrap_or(0.0),
        _ => 0.0,
    }
}

/// `YYYYMMDD` (int or string) -> date.
fn expiry_date(v: &Value) -> Option<NaiveDate> {
    let raw = match v.get("expiry")? {
        Value::Number(n) => n.as_i64()?.to_string(),
        Value::String(s) => s.trim().to_string(),
        _ => return None,
    };
    NaiveDate::parse_from_str(&raw, "%Y%m%d").ok()
}

/// One refdata row (web `process_nubra_json`).
pub fn parse_refdata_row(r: &Value) -> Option<SymbolData> {
    let token = text(r, "ref_id");
    if token.is_empty() {
        return None;
    }
    let brexchange = text(r, "exchange");
    let dt = text(r, "derivative_type");
    let opt = text(r, "option_type");
    let exchange = match brexchange.as_str() {
        "NSE" if dt != "STOCK" => "NFO".to_string(),
        "BSE" if dt != "STOCK" => "BFO".to_string(),
        other => other.to_string(),
    };
    let mut kind = String::new();
    if dt == "FUT" {
        kind = "FUT".into();
    }
    if opt == "CE" || opt == "PE" {
        kind = opt.clone();
    }
    if dt == "STOCK" {
        kind = "EQ".into();
    }
    let asset = text(r, "asset");
    let brsymbol = text(r, "stock_name");
    let strike = number(r, "strike_price") / 100.0;
    let fo = matches!(kind.as_str(), "FUT" | "CE" | "PE");
    let expiry = if fo {
        expiry_date(r).map(format_expiry).unwrap_or_default()
    } else {
        String::new()
    };
    let symbol = if fo && !expiry.is_empty() {
        if kind == "FUT" {
            future_symbol(&asset, &expiry)
        } else {
            option_symbol(&asset, &expiry, strike, &kind)
        }
    } else {
        brsymbol.clone()
    };
    Some(SymbolData {
        symbol,
        brsymbol,
        name: asset,
        exchange,
        brexchange,
        token,
        expiry,
        strike,
        lot_size: number(r, "lot_size") as i32,
        instrument_type: kind,
        tick_size: number(r, "tick_size") / 100.0,
    })
}

/// Every refdata row, each stock without its `-EQ` suffix where that
/// makes no duplicate, and a blank name filled in (web
/// `process_nubra_json`).
pub fn parse_refdata(rows: &[Value]) -> Vec<SymbolData> {
    let mut out: Vec<SymbolData> = rows.iter().filter_map(parse_refdata_row).collect();
    strip_eq_series(&mut out);
    for r in &mut out {
        if r.name.trim().is_empty() {
            // The web falls back before it builds F&O symbols, so a
            // derivative takes its broker symbol and a stock its own.
            r.name = if r.instrument_type == "EQ" {
                r.symbol.clone()
            } else {
                r.brsymbol.clone()
            };
        }
    }
    out
}

/// A stock's symbol without the `-EQ` series suffix, unless the bare name
/// is already a stock on that exchange (`ABC` beside `ABC-EQ`). Other
/// series (`-BE`) keep theirs, and `brsymbol` keeps the broker's
/// tradingsymbol for orders.
fn strip_eq_series(rows: &mut [SymbolData]) {
    let bare: HashSet<(String, String)> = rows
        .iter()
        .filter(|r| r.instrument_type == "EQ" && !r.symbol.ends_with("-EQ"))
        .map(|r| (r.symbol.clone(), r.exchange.clone()))
        .collect();
    for r in rows.iter_mut().filter(|r| r.instrument_type == "EQ") {
        let Some(stripped) = r.symbol.strip_suffix("-EQ") else {
            continue;
        };
        if !stripped.is_empty() && !bare.contains(&(stripped.to_string(), r.exchange.clone())) {
            r.symbol = stripped.to_string();
        }
    }
}

/// The segments of [`REQUIRED_EXCHANGES`] with no rows: a file that
/// arrived but yielded nothing for one would replace the master without
/// it (web `check_required_exchanges`).
pub(crate) fn missing_segments(rows: &[SymbolData]) -> Vec<&'static str> {
    REQUIRED_EXCHANGES
        .iter()
        .copied()
        .filter(|ex| !rows.iter().any(|r| r.exchange == *ex))
        .collect()
}

/// One row per `(symbol, exchange)`: the newest listing, the highest token
/// compared as text (later in the file on a tie), in the file's order (web
/// `replace_symtoken_table`). The shared master keeps the first of a
/// duplicate symbol, so the choice is made here.
pub(crate) fn newest_listing_wins(rows: Vec<SymbolData>) -> Vec<SymbolData> {
    let mut winner: HashMap<(&str, &str), usize> = HashMap::with_capacity(rows.len());
    for (i, r) in rows.iter().enumerate() {
        let slot = winner
            .entry((r.symbol.as_str(), r.exchange.as_str()))
            .or_insert(i);
        if r.token >= rows[*slot].token {
            *slot = i;
        }
    }
    let keep: HashSet<usize> = winner.into_values().collect();
    rows.into_iter()
        .enumerate()
        .filter_map(|(i, r)| keep.contains(&i).then_some(r))
        .collect()
}

/// The index CSV (web `process_nubra_indexes`).
pub fn parse_indexes(csv: &str) -> Vec<SymbolData> {
    let mut lines = csv.lines();
    let Some(head) = lines.next() else {
        return Vec::new();
    };
    let h = CsvHeader::parse(head);
    let (Some(ie), Some(is), Some(iz), Some(iname)) = (
        h.index("EXCHANGE"),
        h.index("INDEX_SYMBOL"),
        h.index("ZANSKAR_INDEX_SYMBOL"),
        h.index("INDEX_NAME"),
    ) else {
        tracing::warn!("Nubra index list is missing expected columns");
        return Vec::new();
    };
    lines
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| {
            let c = split_csv_line(l);
            let get = |i: usize| c.get(i).map(|s| s.trim().to_string()).unwrap_or_default();
            let brexchange = get(ie);
            let raw = get(is);
            let zanskar = get(iz);
            if raw.is_empty() || zanskar.is_empty() {
                return None;
            }
            let symbol = rename(INDEX_RENAMES, &raw).unwrap_or(&raw).to_string();
            Some(SymbolData {
                symbol,
                brsymbol: zanskar,
                name: get(iname),
                exchange: format!("{}_INDEX", brexchange),
                brexchange,
                token: raw,
                expiry: String::new(),
                strike: 0.0,
                lot_size: 0,
                // web openalgo#2798: indices are typed EQ; the
                // NSE_INDEX / BSE_INDEX exchange marks them.
                instrument_type: "EQ".into(),
                tick_size: 0.05,
            })
        })
        .collect()
}

/// Today's date in IST (the refdata snapshot date).
fn today_ist() -> NaiveDate {
    (chrono::Utc::now() + chrono::Duration::seconds(crate::clock::IST_OFFSET_SECS)).date_naive()
}

pub async fn download(b: &NubraBroker, auth: &AuthToken) -> Result<Vec<SymbolData>> {
    if auth.raw().trim().is_empty() {
        return Err(super::session_expired());
    }
    let date = today_ist().format("%Y-%m-%d").to_string();
    let mut rows: Vec<Value> = Vec::new();
    for ex in REFDATA_EXCHANGES {
        let url = b
            .api
            .url(&format!("/refdata/refdata/{}?exchange={}", date, ex));
        let resp = b
            .api
            .http
            .get(&url)
            .timeout(DOWNLOAD_TIMEOUT)
            .header("Authorization", format!("Bearer {}", auth.raw()))
            .header("Accept", "application/json")
            .header("x-device-id", DEVICE_ID)
            .send()
            .await?;
        let status = resp.status().as_u16();
        if status == super::SESSION_EXPIRED_STATUS {
            return Err(super::session_expired());
        }
        let bytes = resp.bytes().await?;
        if status != 200 {
            let v: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
            tracing::warn!(
                status,
                "Nubra instrument list for {} failed: {}",
                ex,
                refused(&v, status)
            );
            return Err(part_missing("Nubra", ex));
        }
        // All or nothing (MC-02, a hardening over the web, which keeps the
        // exchanges it got): an exchange with no instruments fails the
        // download, so the stored master is kept.
        let v: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        match v.get("refdata").and_then(Value::as_array) {
            Some(a) if !a.is_empty() => rows.extend(a.iter().cloned()),
            _ => {
                tracing::warn!("Nubra instrument list for {} had no instruments", ex);
                return Err(part_missing("Nubra", ex));
            }
        }
    }
    let mut out = parse_refdata(&rows);
    drop(rows);
    let idx = b
        .api
        .http
        .get(b.api.url("/public/indexes?format=csv"))
        .timeout(DOWNLOAD_TIMEOUT)
        .send()
        .await?;
    let status = idx.status().as_u16();
    if status != 200 {
        tracing::warn!(status, "Nubra index list download failed");
        return Err(AppError::Broker(
            "Nubra's index list could not be downloaded. Try again shortly.".into(),
        ));
    }
    let csv = idx.text().await?;
    out.extend(parse_indexes(&csv));
    let missing = missing_segments(&out);
    if !missing.is_empty() {
        tracing::warn!("Nubra symbol files had no rows for {}", missing.join(", "));
        return Err(AppError::Broker(format!(
            "The Nubra symbol files had no usable rows for {}. Your existing symbols were kept; try the download again.",
            missing.join(", ")
        )));
    }
    let out = newest_listing_wins(out);
    tracing::info!("Nubra master contract parsed: {} rows", out.len());
    Ok(out)
}
