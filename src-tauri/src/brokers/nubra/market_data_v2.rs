//! Quotes, depth and open interest from Nubra's Market Data V2 REST API (web
//! `api/market_data_v2.py`, openalgo#2928).
//!
//! * `POST /marketdata/v2/entity/quotes?levels=1|5&dayCandle=true` answers up
//!   to 500 instruments and indices, during the session and after it. A stock
//!   or a contract is asked for by `refId`, an index by `INDEX_SYMBOL`.
//! * It carries no open interest. An option's comes from its expiry's chain
//!   (`/marketdata/v2/entity/optionchain/{name}`), a future's from its last
//!   daily candle (`/marketdata/v2/charts/timeseries`), and both are held for
//!   30 seconds.
//!
//! Prices are paise. Nubra leaves out a field whose value is zero, so a key
//! missing from an item it answered reads as 0, an option nobody holds
//! included. An item it does not know is an error instead, and an open interest
//! that was not read is missing (`ChainQuotes::oi_missing`), never a zero.
//!
//! Open interest only adds to prices already read, so a read that fails is
//! logged and leaves them as they are. That includes a refusal (401, 403): the
//! quotes call has just answered with the same session. An expired session
//! (440) is raised.

use super::mapping::{num, round2};
use super::{mapping, master_contract, refused, session_expired, Api, NubraBroker};
use crate::brokers::common::book_read::whole;
use crate::brokers::common::master_contract::parse_oa_expiry;
use crate::brokers::common::outcome;
use crate::brokers::types::*;
use crate::cache::TtlCache;
use crate::error::{AppError, Result};
use reqwest::Method;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::time::Duration;

const QUOTES: &str = "/marketdata/v2/entity/quotes";
const OPTION_CHAIN: &str = "/marketdata/v2/entity/optionchain";

/// Instruments and index names one quotes request may hold.
const QUOTES_MAX_ENTRIES: usize = 500;
/// Contracts one timeseries request may hold.
const TIMESERIES_MAX_ENTRIES: usize = 10;
/// Book levels of a depth answer.
pub(super) const DEPTH_LEVELS: usize = 5;
/// Days of daily candles read for a future's open interest: enough to reach
/// the last session over a run of holidays.
const OPEN_INTEREST_LOOKBACK_DAYS: i64 = 10;

/// Open interest by `refId`, held briefly: a future's counts towards the 60
/// history requests a minute the charts need, and quotes are polled. So does
/// the answer that a future has none.
pub(super) fn open_interest_cache() -> TtlCache<i64, Option<i64>> {
    TtlCache::new(20_000, Duration::from_secs(30))
}

/// One symbol to ask Nubra about.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Instrument {
    pub key: QuoteKey,
    pub id: InstrumentId,
}

/// What Nubra knows an instrument by.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum InstrumentId {
    /// A stock or a contract: its `refId`.
    Listed(i64),
    /// An index: the names it may be listed under, the likeliest first.
    Index(Vec<String>),
}

impl Instrument {
    /// The exchange as Nubra writes it for an index: NSE for NSE_INDEX.
    pub(super) fn exchange(&self) -> &str {
        self.key.exchange.trim_end_matches("_INDEX")
    }

    /// The type Nubra files an index under.
    pub(super) fn index_type(&self) -> &'static str {
        if self.exchange() == "MCX" {
            "COM_INDEX"
        } else {
            "INDEX"
        }
    }

    /// How many of a request's entries it takes.
    fn entries(&self) -> usize {
        match &self.id {
            InstrumentId::Listed(_) => 1,
            InstrumentId::Index(names) => names.len(),
        }
    }
}

/// What to ask Nubra for, `None` when the symbol is not in the master.
pub(super) fn resolve(b: &NubraBroker, key: &QuoteKey) -> Option<Instrument> {
    identified(key, &b.resolver().token(&key.symbol, &key.exchange)?)
}

/// What to ask Nubra for, from a symbol's master token.
///
/// An index's token is its `INDEX_SYMBOL`, and one that OpenAlgo does not
/// rename has that name for its symbol too. A table downloaded by an earlier
/// version holds another name as the token, which V2 knows for some indices
/// only and which for NIFTY100LOWVOL30 is another index's. So a renamed index
/// is asked for by the name its symbol stands for, whatever the table says: no
/// index waits for the next download.
pub(super) fn identified(key: &QuoteKey, token: &str) -> Option<Instrument> {
    let id = if key.exchange.ends_with("_INDEX") {
        let listed = master_contract::renamed_index(&key.symbol).unwrap_or(token);
        let mut names = vec![listed.to_string(), key.symbol.clone()];
        names.retain(|name| !name.is_empty());
        names.dedup();
        InstrumentId::Index(names)
    } else {
        InstrumentId::Listed(mapping::ref_id(token)?)
    };
    Some(Instrument {
        key: key.clone(),
        id,
    })
}

/// The refusal for a symbol [`resolve`] does not find.
pub(super) fn not_in_master(key: &QuoteKey) -> AppError {
    AppError::Validation(format!(
        "{} on {} is not in the symbol list. Check the symbol, or download the master contract again.",
        key.symbol, key.exchange
    ))
}

/// The refusal for an instrument Nubra does not know.
pub(super) fn not_known(key: &QuoteKey) -> AppError {
    AppError::Broker(format!(
        "Nubra has no market data for {} on {}. Download the master contract again if the symbol is still traded.",
        key.symbol, key.exchange
    ))
}

/// The error for an answer that is not in Nubra's shape.
pub(super) fn unreadable() -> AppError {
    tracing::warn!("A Nubra market data answer was not in the expected shape");
    AppError::Broker("Nubra's answer could not be read. Try again in a moment.".into())
}

/// What Nubra answered a market data read with.
pub(super) enum Answer {
    Body(Value),
    /// Refused as invalid (400) for this reason; asking again cannot help.
    Invalid(String),
    /// Refused to this session or account (401, 403).
    Denied,
}

/// One market data read, sent once more when its answer is lost on the way
/// back (web `_post_read`). The shared client repeats a lost GET but never a
/// POST, which can be an order. Nubra reads its market data by POST, and
/// nothing that places an order comes through here.
async fn read(api: &Api, auth: &AuthToken, path: &str, body: &Value) -> Result<Answer> {
    let mut answer = api.call(Method::POST, path, auth, Some(body)).await;
    if is_lost(&answer) {
        answer = api.call(Method::POST, path, auth, Some(body)).await;
    }
    let (status, v) = answer?;
    answer_to(status, v)
}

/// Whether the answer to a read was lost on the way back.
pub(super) fn is_lost(answer: &Result<(u16, Value)>) -> bool {
    let lost =
        matches!(answer, Err(AppError::Http(e)) if !e.is_timeout() && outcome::after_send(e));
    if lost {
        tracing::warn!("Nubra's answer to a market data read was lost; asking again");
    }
    lost
}

/// What the status and body of an answer say.
pub(super) fn answer_to(status: u16, v: Value) -> Result<Answer> {
    let reason = stated_error(&v);
    match status {
        401 | 403 => Ok(Answer::Denied),
        400 => Ok(Answer::Invalid(
            reason.unwrap_or_else(|| "the request is invalid".into()),
        )),
        200..=299 if reason.is_none() => Ok(Answer::Body(v)),
        _ => {
            tracing::warn!(status, "Nubra did not answer a market data read");
            Err(match reason {
                Some(why) => AppError::Broker(format!("Nubra did not answer the request: {}", why)),
                None => refused(&v, status),
            })
        }
    }
}

/// The `error` an answer states, if any.
pub(super) fn stated_error(v: &Value) -> Option<String> {
    match v.get("error")? {
        Value::Null | Value::Bool(false) => None,
        Value::String(s) => Some(s.trim().to_string()).filter(|s| !s.is_empty()),
        other => Some(other.to_string()),
    }
}

/// `instruments` without repeats, split so that no request holds more entries
/// than Nubra accepts.
fn batches(instruments: &[Instrument]) -> Vec<Vec<&Instrument>> {
    let mut asked = HashSet::new();
    let mut out: Vec<Vec<&Instrument>> = Vec::new();
    let mut room = 0;
    for i in instruments.iter().filter(|i| asked.insert(&i.key)) {
        if i.entries() > room {
            out.push(Vec::new());
            room = QUOTES_MAX_ENTRIES;
        }
        if let Some(batch) = out.last_mut() {
            batch.push(i);
            room -= i.entries();
        }
    }
    out
}

/// The raw V2 quote of each instrument; one Nubra does not know is left out.
pub(super) async fn read_items(
    api: &Api,
    auth: &AuthToken,
    instruments: &[Instrument],
    levels: usize,
) -> Result<HashMap<QuoteKey, Value>> {
    let path = format!("{}?levels={}&dayCandle=true", QUOTES, levels);
    let mut found = HashMap::new();
    for batch in batches(instruments) {
        let answer = match read(api, auth, &path, &quotes_body(&batch)).await? {
            Answer::Body(v) => v,
            Answer::Denied => return Err(session_expired()),
            // Nubra refuses a well-formed quotes request only when it knows
            // none of the entries, so each of them is unknown.
            Answer::Invalid(reason) => {
                tracing::warn!("Nubra knows none of the quoted symbols: {}", reason);
                continue;
            }
        };
        let items = answer
            .get("quotes")
            .and_then(Value::as_array)
            .ok_or_else(unreadable)?;
        found.extend(matched(&batch, items));
    }
    Ok(found)
}

fn quotes_body(batch: &[&Instrument]) -> Value {
    let mut ref_ids = Vec::new();
    let mut tickers = Vec::new();
    for i in batch {
        match &i.id {
            InstrumentId::Listed(id) => ref_ids.push(*id),
            InstrumentId::Index(names) => tickers.extend(names.iter().map(|name| {
                json!({"ticker": name, "exchange": i.exchange(), "assetType": i.index_type()})
            })),
        }
    }
    json!({"refIds": ref_ids, "tickers": tickers})
}

/// Each instrument's item. Nubra promises no order, so an item is found by its
/// `refId`, or, an index having none, by its ticker and exchange.
fn matched(batch: &[&Instrument], items: &[Value]) -> Vec<(QuoteKey, Value)> {
    let mut by_ref: HashMap<i64, &Value> = HashMap::new();
    let mut by_ticker: HashMap<(&str, &str), &Value> = HashMap::new();
    for item in items {
        if item.get("invalid").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        let text = |k: &str| item.get(k).and_then(Value::as_str).unwrap_or("");
        match item.get("refId").and_then(whole).filter(|id| *id != 0) {
            Some(id) => by_ref.insert(id, item),
            None => by_ticker.insert((text("ticker"), text("exchange")), item),
        };
    }
    batch
        .iter()
        .filter_map(|i| {
            let item = match &i.id {
                InstrumentId::Listed(id) => by_ref.get(id),
                InstrumentId::Index(names) => names
                    .iter()
                    .find_map(|name| by_ticker.get(&(name.as_str(), i.exchange()))),
            }?;
            Some((i.key.clone(), (*item).clone()))
        })
        .collect()
}

/// The open interest of every future and option among the quoted `items`; one
/// that could not be read is left out.
pub(super) async fn read_open_interest(
    b: &NubraBroker,
    auth: &AuthToken,
    instruments: &[Instrument],
    items: &HashMap<QuoteKey, Value>,
) -> Result<HashMap<QuoteKey, i64>> {
    let now = std::time::Instant::now();
    let generation = b.open_interest.generation();
    let mut contracts: Vec<(&QuoteKey, i64)> = Vec::new();
    let mut known: HashMap<i64, i64> = HashMap::new();
    let mut chains: Vec<String> = Vec::new();
    let mut futures: Vec<i64> = Vec::new();
    for i in instruments {
        let (InstrumentId::Listed(id), Some(item)) = (&i.id, items.get(&i.key)) else {
            continue;
        };
        let asset_type = item.get("assetType").and_then(Value::as_str).unwrap_or("");
        if !asset_type.ends_with("_FO") {
            continue;
        }
        contracts.push((&i.key, *id));
        if let Some(held) = b.open_interest.get(id, now) {
            known.extend(held.map(|value| (*id, value)));
        } else if let Some(chain) = option_chain_path(b, &i.key, item) {
            if !chains.contains(&chain) {
                chains.push(chain);
            }
        } else if !futures.contains(id) {
            futures.push(*id);
        }
    }

    let mut fresh: HashMap<i64, Option<i64>> = HashMap::new();
    for chain in &chains {
        let read = chain_open_interest(b, auth, chain).await?;
        fresh.extend(read.into_iter().map(|(id, value)| (id, Some(value))));
    }
    for some in futures.chunks(TIMESERIES_MAX_ENTRIES) {
        fresh.extend(candle_open_interest(b, auth, some).await?);
    }
    let now = std::time::Instant::now();
    for (id, value) in fresh {
        b.open_interest.fill(id, value, generation, now);
        known.extend(value.map(|value| (id, value)));
    }
    Ok(contracts
        .into_iter()
        .filter_map(|(key, id)| Some((key.clone(), *known.get(&id)?)))
        .collect())
}

/// The chain request that holds a quoted option; `None` for a future.
fn option_chain_path(b: &NubraBroker, key: &QuoteKey, item: &Value) -> Option<String> {
    let row = b.resolver().by_symbol(&key.exchange, &key.symbol)?;
    if !matches!(row.instrument_type.as_str(), "CE" | "PE") || row.name.is_empty() {
        return None;
    }
    let text = |k: &str| item.get(k).and_then(Value::as_str);
    Some(format!(
        "{}/{}?exchange={}&assetType={}&expiry={}",
        OPTION_CHAIN,
        urlencoding::encode(&row.name),
        urlencoding::encode(text("exchange")?),
        urlencoding::encode(text("assetType")?),
        parse_oa_expiry(&row.expiry)?.format("%Y%m%d")
    ))
}

/// What an open interest read gave, `None` for nothing. Only an expired
/// session is an error (module doc).
fn given(answer: Result<Answer>) -> Result<Option<Value>> {
    let why = match answer {
        Ok(Answer::Body(v)) => return Ok(Some(v)),
        Ok(Answer::Denied) => "refused to this session".to_string(),
        Ok(Answer::Invalid(reason)) => reason,
        Err(e @ AppError::Auth(_)) => return Err(e),
        Err(e) => e.client_message(),
    };
    tracing::warn!("Nubra open interest could not be read: {}", why);
    Ok(None)
}

/// The open interest of every option of one expiry, by `refId`.
async fn chain_open_interest(
    b: &NubraBroker,
    auth: &AuthToken,
    path: &str,
) -> Result<HashMap<i64, i64>> {
    let body = json!({"strikeFields": ["openInterest"]});
    let chain = given(read(&b.api, auth, path, &body).await)?;
    Ok(chain
        .iter()
        .filter_map(|v| v.get("strikes")?.as_array())
        .flatten()
        .flat_map(|strike| [strike.get("CE"), strike.get("PE")])
        .flatten()
        .filter_map(|leg| {
            let value = match leg.get("openInterest") {
                None | Some(Value::Null) => 0,
                Some(v) => whole(v)?,
            };
            Some((whole(leg.get("refId")?)?, value))
        })
        .collect())
}

/// The latest open interest of up to ten contracts, by `refId`, from their
/// daily candles, `None` for one that has none. Nothing is known of any of them
/// when no history request was left for it.
async fn candle_open_interest(
    b: &NubraBroker,
    auth: &AuthToken,
    ref_ids: &[i64],
) -> Result<HashMap<i64, Option<i64>>> {
    let now = chrono::Utc::now().with_timezone(&crate::clock::ist_offset());
    let time = |days: i64| {
        (now + chrono::Duration::days(days))
            .format("%Y-%m-%dT%H:%M:%S%:z")
            .to_string()
    };
    let body = json!({
        "refIds": ref_ids,
        "resolution": "1d",
        "fields": ["openInterest"],
        "startTime": time(-OPEN_INTEREST_LOOKBACK_DAYS),
        "endTime": time(1),
    });
    let answer = b.timeseries.open_interest(&b.api, auth, &body).await;
    let Some(answer) = answer.transpose() else {
        tracing::info!("Nubra open interest left out: this minute's history requests are used");
        return Ok(HashMap::new());
    };
    let candles = given(answer)?;
    let mut latest: HashMap<i64, Option<i64>> = ref_ids.iter().map(|id| (*id, None)).collect();
    let read = candles
        .iter()
        .filter_map(|v| v.get("series")?.as_array())
        .flatten()
        .filter_map(|series| {
            let latest = series
                .get("values")?
                .as_array()?
                .iter()
                .filter_map(|row| row.get(1).filter(|v| !v.is_null()))
                .next_back()?;
            Some((whole(series.get("refId")?)?, Some(whole(latest)?)))
        });
    latest.extend(read);
    Ok(latest)
}

fn rupees(v: &Value, k: &str) -> f64 {
    num(v, k) / 100.0
}

/// A quoted item's previous close, `None` when Nubra has none for it.
pub(super) fn previous_close(item: &Value) -> Option<f64> {
    Some(rupees(item, "prevClosePrice")).filter(|close| *close > 0.0)
}

/// One side of the book, padded with empty levels to the five OpenAlgo shows.
fn book_side(item: &Value, side: &str) -> Vec<DepthLevel> {
    let mut levels: Vec<DepthLevel> = item
        .get(side)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .take(DEPTH_LEVELS)
        .map(|l| DepthLevel {
            price: rupees(l, "price"),
            quantity: num(l, "quantity") as i64,
            orders: num(l, "orders") as i64,
        })
        .collect();
    levels.resize(DEPTH_LEVELS, DepthLevel::default());
    levels
}

/// A V2 quote as an OpenAlgo quote.
pub(super) fn to_quote(key: &QuoteKey, item: &Value, open_interest: i64) -> Quote {
    let day = item.get("dayCandle").unwrap_or(&Value::Null);
    let (bid, ask) = (book_side(item, "bids")[0], book_side(item, "asks")[0]);
    let mut q = Quote {
        symbol: key.symbol.clone(),
        exchange: key.exchange.clone(),
        ltp: rupees(item, "lastTradedPrice"),
        open: rupees(day, "openPrice"),
        high: rupees(day, "highPrice"),
        low: rupees(day, "lowPrice"),
        close: previous_close(item).unwrap_or_default(),
        volume: num(day, "bucketVolumeQuantity") as i64,
        bid: bid.price,
        bid_qty: bid.quantity,
        ask: ask.price,
        ask_qty: ask.quantity,
        oi: open_interest,
        ..Default::default()
    };
    if q.close > 0.0 && q.ltp > 0.0 {
        q.change = round2(q.ltp - q.close);
        q.change_percent = round2((q.ltp - q.close) / q.close * 100.0);
    }
    q
}

/// A V2 quote read with five levels as an OpenAlgo depth answer. An index has
/// its prices and an empty book.
pub(super) fn to_depth(key: &QuoteKey, item: &Value, open_interest: i64) -> MarketDepth {
    let q = to_quote(key, item, open_interest);
    MarketDepth {
        symbol: q.symbol,
        exchange: q.exchange,
        bids: book_side(item, "bids"),
        asks: book_side(item, "asks"),
        ltp: q.ltp,
        ltq: num(item, "lastTradedQuantity") as i64,
        open: q.open,
        high: q.high,
        low: q.low,
        prev_close: q.close,
        volume: q.volume,
        oi: q.oi,
        total_buy_qty: num(item, "totalBuyQuantity") as i64,
        total_sell_qty: num(item, "totalSellQuantity") as i64,
    }
}
