//! Quotes, depth and history as the `Broker` trait asks for them (web
//! `api/data.py`), read through [`super::market_data_v2`] and
//! [`super::history_v2`]. The names of the V1 market socket
//! ([`super::streaming`]) are here too until the feed moves to V2.

use super::market_data_v2::{
    not_in_master, not_known, read_items, read_open_interest, resolve, to_depth, to_quote,
    Instrument, DEPTH_LEVELS,
};
use super::NubraBroker;
use crate::brokers::types::*;
use crate::error::Result;
use serde_json::Value;

/// web `INDEX_NAME_MAP`: feed `indexname` (upper) -> OpenAlgo symbol.
pub const INDEX_NAME_MAP: &[(&str, &str)] = &[
    ("NIFTY 50", "NIFTY"),
    ("NIFTY BANK", "BANKNIFTY"),
    ("NIFTY FINANCIAL SERVICES", "FINNIFTY"),
    ("BSE SENSEX", "SENSEX"),
    ("BSE SENSEX 50", "SENSEX50"),
];

/// Feed name -> the name it is cached under (upper case, mapped).
pub fn feed_name(name: &str) -> String {
    let up = name.trim().to_ascii_uppercase();
    INDEX_NAME_MAP
        .iter()
        .find(|(k, _)| *k == up)
        .map(|(_, v)| v.to_string())
        .unwrap_or(up)
}

/// The length of one intraday candle in seconds (web
/// `_INTRADAY_SECONDS`); `None` for D, W and M.
pub(crate) fn intraday_seconds(interval: &str) -> Option<i64> {
    Some(match interval {
        "1s" => 1,
        "1m" => 60,
        "2m" => 120,
        "3m" => 180,
        "5m" => 300,
        "15m" => 900,
        "30m" => 1800,
        "1h" => 3600,
        _ => return None,
    })
}

/// Market-socket exchange for an OpenAlgo exchange (web
/// `NubraExchangeMapper`).
pub fn ws_exchange(exchange: &str) -> &'static str {
    match exchange {
        "BSE" | "BFO" | "BSE_INDEX" => "BSE",
        "MCX" => "MCX",
        _ => "NSE",
    }
}

/// One symbol's raw V2 quote and its open interest, or the refusal saying what
/// to do.
async fn read_one(
    b: &NubraBroker,
    auth: &AuthToken,
    key: &QuoteKey,
    levels: usize,
) -> Result<(Value, i64)> {
    let instrument = [resolve(b, key).ok_or_else(|| not_in_master(key))?];
    let mut items = read_items(&b.api, auth, &instrument, levels).await?;
    let open_interest = read_open_interest(b, auth, &instrument, &items).await?;
    let item = items.remove(key).ok_or_else(|| not_known(key))?;
    Ok((item, open_interest.get(key).copied().unwrap_or(0)))
}

pub async fn get_quote(b: &NubraBroker, auth: &AuthToken, key: &QuoteKey) -> Result<Quote> {
    let (item, open_interest) = read_one(b, auth, key, 1).await?;
    Ok(to_quote(key, &item, open_interest))
}

pub async fn get_market_depth(
    b: &NubraBroker,
    auth: &AuthToken,
    key: &QuoteKey,
) -> Result<MarketDepth> {
    let (item, open_interest) = read_one(b, auth, key, DEPTH_LEVELS).await?;
    Ok(to_depth(key, &item, open_interest))
}

pub async fn get_multiquotes(
    b: &NubraBroker,
    auth: &AuthToken,
    keys: &[QuoteKey],
) -> Result<Vec<QuoteResult>> {
    Ok(get_chain_quotes(b, auth, keys).await?.quotes)
}

/// One quote or error per key, in the order asked, and the symbols whose open
/// interest was not read.
pub async fn get_chain_quotes(
    b: &NubraBroker,
    auth: &AuthToken,
    keys: &[QuoteKey],
) -> Result<ChainQuotes> {
    let instruments: Vec<Instrument> = keys.iter().filter_map(|key| resolve(b, key)).collect();
    let items = read_items(&b.api, auth, &instruments, 1).await?;
    let open_interest = read_open_interest(b, auth, &instruments, &items).await?;
    let mut out = ChainQuotes::default();
    for key in keys {
        let oi = open_interest.get(key).copied();
        if oi.is_none() {
            out.oi_missing.insert(key.symbol.clone());
        }
        let (data, error) = match items.get(key) {
            Some(item) => (Some(to_quote(key, item, oi.unwrap_or(0))), None),
            None if instruments.iter().any(|i| i.key == *key) => (None, Some(not_known(key))),
            None => (None, Some(not_in_master(key))),
        };
        out.quotes.push(QuoteResult {
            symbol: key.symbol.clone(),
            exchange: key.exchange.clone(),
            data,
            error: error.map(|e| e.client_message()),
        });
    }
    Ok(out)
}
