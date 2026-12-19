//! The master rules of a member whose instrument files are checked
//! (`XtsHooks::checked_master`: RMoney, web `master_contract_db.py`,
//! openalgo#2849), measured against RMoney's live files:
//!
//! - calendar spreads (`InstrumentType` 4) are dropped: listed as a future
//!   of the same underlying and expiry, a spread took the real future's
//!   OpenAlgo symbol (826 NFO and 20 BFO duplicates);
//! - cash and index rows are typed `EQ`, not the raw BSE series, `INDEX`
//!   or `SPOT`;
//! - one row per symbol and exchange, the newest listing (highest token);
//! - a segment with no usable rows stops the refresh, which keeps the
//!   stored master;
//! - when an index list fails, the stored index rows are carried forward
//!   (`Broker::carries_stored`).
//!
//! Rows the same token takes on two exchanges are two instruments (26135
//! is an NSE and a BSE index); the store keys rows by exchange and token,
//! and replaces the master in one swap only once the download is whole.

use super::{field, rows};
use crate::brokers::common::symbols::SymToken;
use crate::error::{AppError, Result};
use std::collections::{HashMap, HashSet};

/// XTS `InstrumentType` of a calendar spread.
const SPREAD: &str = "4";
/// The instrument type cash and index rows carry.
const CASH_TYPE: &str = "EQ";
/// The exchanges whose stored rows a failed index list carries.
const INDEX_EXCHANGES: [&str; 2] = ["NSE_INDEX", "BSE_INDEX"];

/// One parsed segment under the checked rules; `body` is the file the
/// rows were read from, `broker` the member's name for the trader.
pub(super) fn segment(
    broker: &str,
    segment: &str,
    body: &str,
    parsed: Vec<SymToken>,
) -> Result<Vec<SymToken>> {
    let spreads: HashSet<&str> = rows(body)
        .filter(|r| field(r, 2) == SPREAD)
        .map(|r| field(&r, 1))
        .collect();
    let cash = matches!(segment, "NSECM" | "BSECM");
    let kept: Vec<SymToken> = parsed
        .into_iter()
        .filter(|r| cash || !spreads.contains(r.token.as_str()))
        .map(|mut r| {
            if cash {
                r.instrument_type = CASH_TYPE.into();
            }
            r
        })
        .collect();
    let kept = newest_listing(kept);
    if kept.is_empty() {
        return Err(AppError::Broker(format!(
            "The {} {} symbol file had no usable rows. Your existing symbols were kept; try the download again.",
            broker,
            segment_name(segment)
        )));
    }
    Ok(kept)
}

/// The index rows to store: the lists' (typed `EQ`) when both answered,
/// else the stored index rows.
pub(super) fn indices(
    broker: &'static str,
    listed: Vec<SymToken>,
    failed: bool,
    stored: Vec<SymToken>,
) -> Vec<SymToken> {
    if failed || listed.is_empty() {
        tracing::warn!(
            broker,
            "Index list unavailable; keeping the stored index rows"
        );
        return stored
            .into_iter()
            .filter(|r| INDEX_EXCHANGES.contains(&r.exchange.as_str()))
            .collect();
    }
    newest_listing(
        listed
            .into_iter()
            .map(|mut r| {
                r.instrument_type = CASH_TYPE.into();
                r
            })
            .collect(),
    )
}

/// One row per (symbol, exchange), the one with the highest numeric token
/// (web `dedupe_symbols`); a token that is not a number counts lowest.
/// The order of first appearance is kept.
fn newest_listing(rows: Vec<SymToken>) -> Vec<SymToken> {
    let token = |r: &SymToken| r.token.trim().parse::<i64>().unwrap_or(-1);
    let mut best: HashMap<(String, String), usize> = HashMap::new();
    let mut out: Vec<SymToken> = Vec::with_capacity(rows.len());
    for r in rows {
        let key = (r.symbol.clone(), r.exchange.clone());
        match best.get(&key) {
            Some(&i) if token(&out[i]) <= token(&r) => out[i] = r,
            Some(_) => {}
            None => {
                best.insert(key, out.len());
                out.push(r);
            }
        }
    }
    out
}

/// A segment as the trader knows it (web's processor names).
fn segment_name(segment: &str) -> &str {
    match segment {
        "NSECM" => "NSE Cash",
        "BSECM" => "BSE Cash",
        "NSEFO" => "NSE F&O",
        "BSEFO" => "BSE F&O",
        other => other,
    }
}
