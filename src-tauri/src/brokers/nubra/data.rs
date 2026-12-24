//! Quotes, depth and history (web `api/data.py`).
//!
//! * Instruments: `GET /orderbooks/{ref_id}?levels=1` (quote) and
//!   `?levels=5` (depth); prices in paise. The web tries its market socket
//!   first and falls back to these; here the REST path is primary (the live
//!   socket is the streaming feed). `/orderbooks` carries no open/high/low
//!   or OI for a quote, exactly as on the web's REST path. An option's open
//!   interest comes from Nubra's option chain, one request per expiry
//!   ([`super::option_chains`], openalgo#2902); a leg the chain did not
//!   answer is reported as missing (`ChainQuotes::oi_missing`), never as a
//!   zero.
//! * Indices have no order book: a one-shot market socket subscription to
//!   the `index_bucket` channel (1-minute candles, the open) and the
//!   `index` channel (value and previous close), both under the index's
//!   short broker symbol, until the previous close arrives or the snapshot
//!   wait ends, like the web's index path (openalgo#2798, #2810). The feed
//!   sends nothing after the close; the last value and the previous close
//!   are then read from the index's price endpoint (openalgo#2902), and
//!   only an index neither answers is zeros.
//! * History: `POST /charts/timeseries`, chunked per interval (web
//!   `chunk_limits`: 1s a day at a time, D ten years), whole UTC days
//!   clipped to now, 1 request a second, timestamps in nanoseconds, prices
//!   in paise; D/W/M candles normalised to midnight UTC. Futures and
//!   options carry `cumulative_oi` as OI; a window Nubra rejects as "not
//!   found in data" has no candles; a negative volume is 0. Intraday
//!   candles outside the session are trimmed by the history service
//!   (`Broker::history_session_bar_seconds`).

use super::mapping;
use super::option_chains::{self, OptionChains};
use super::proto::{self, MarketFrame};
use super::{refused, NubraBroker, DEVICE_ID};
use crate::brokers::common::history;
use crate::brokers::types::*;
use crate::error::{AppError, Result};
use futures_util::{SinkExt, StreamExt};
use reqwest::Method;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;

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

/// History chunk size in days per interval (web `chunk_limits`). Nubra
/// refuses a query below 1m whose start and end fall on different dates,
/// and serves daily candles up to ten years in one query (openalgo#2798).
pub fn chunk_days(interval: &str) -> i64 {
    match interval {
        "1s" => 1,
        "1m" | "2m" => 30,
        "3m" | "5m" | "15m" => 60,
        "30m" | "1h" => 90,
        "D" => 3650,
        "W" => 1000,
        "M" => 1500,
        _ => 30,
    }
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

/// What Nubra's timeseries rejection says for a window with no candles
/// (web `_NO_CANDLES_REJECTION`): "Field tick_volume not found in data"
/// before a contract's first trading day.
const NO_CANDLES_REJECTION: &str = "not found in data";

/// `(exchange, type)` for the timeseries query (web `get_history`).
pub fn history_query_target(symbol: &str, exchange: &str) -> Option<(&'static str, &'static str)> {
    let deriv = || {
        if symbol.ends_with("CE") || symbol.ends_with("PE") {
            "OPT"
        } else {
            "FUT"
        }
    };
    Some(match exchange {
        "NSE_INDEX" => ("NSE", "INDEX"),
        "BSE_INDEX" => ("BSE", "INDEX"),
        "NFO" => ("NSE", deriv()),
        "BFO" => ("BSE", deriv()),
        "MCX" => ("MCX", deriv()),
        "NSE" => ("NSE", "STOCK"),
        "BSE" => ("BSE", "STOCK"),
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

fn level(v: &Value) -> DepthLevel {
    let n = |k: &str| v.get(k).and_then(Value::as_f64).unwrap_or(0.0);
    DepthLevel {
        price: n("p") / 100.0,
        quantity: n("q") as i64,
        orders: n("o") as i64,
    }
}

pub(super) fn num(v: &Value, k: &str) -> f64 {
    match v.get(k) {
        Some(Value::Number(n)) => n.as_f64().unwrap_or(0.0),
        Some(Value::String(s)) => s.trim().parse().unwrap_or(0.0),
        _ => 0.0,
    }
}

/// The change from the previous close, once both prices are known.
pub(super) fn set_change(q: &mut Quote) {
    if q.close > 0.0 && q.ltp > 0.0 {
        q.change = ((q.ltp - q.close) * 100.0).round() / 100.0;
        q.change_percent = ((q.ltp - q.close) / q.close * 10000.0).round() / 100.0;
    }
}

/// `/orderbooks` answer -> quote (web `_get_quotes_via_rest`).
pub fn quote_from_orderbook(key: &QuoteKey, resp: &Value) -> Option<Quote> {
    let ob = resp.get("orderBook").filter(|o| o.is_object())?;
    let bid = ob.get("bid").and_then(|a| a.get(0)).map(level);
    let ask = ob.get("ask").and_then(|a| a.get(0)).map(level);
    let mut q = Quote {
        symbol: key.symbol.clone(),
        exchange: key.exchange.clone(),
        ltp: num(ob, "ltp") / 100.0,
        close: num(ob, "prev_close") / 100.0,
        volume: num(ob, "volume") as i64,
        bid: bid.map(|l| l.price).unwrap_or(0.0),
        bid_qty: bid.map(|l| l.quantity).unwrap_or(0),
        ask: ask.map(|l| l.price).unwrap_or(0.0),
        ask_qty: ask.map(|l| l.quantity).unwrap_or(0),
        ..Default::default()
    };
    set_change(&mut q);
    Some(q)
}

/// `/orderbooks?levels=5` answer -> depth (web `_get_depth_via_rest`).
pub fn depth_from_orderbook(key: &QuoteKey, resp: &Value) -> Option<MarketDepth> {
    let ob = resp.get("orderBook").filter(|o| o.is_object())?;
    let side = |k: &str| -> (Vec<DepthLevel>, i64) {
        let all: Vec<DepthLevel> = ob
            .get(k)
            .and_then(Value::as_array)
            .map(|a| a.iter().map(level).collect())
            .unwrap_or_default();
        let total = all.iter().map(|l| l.quantity).sum();
        let mut five: Vec<DepthLevel> = all.into_iter().take(5).collect();
        five.resize(5, DepthLevel::default());
        (five, total)
    };
    let (bids, tb) = side("bid");
    let (asks, ts) = side("ask");
    Some(MarketDepth {
        symbol: key.symbol.clone(),
        exchange: key.exchange.clone(),
        bids,
        asks,
        ltp: num(ob, "ltp") / 100.0,
        ltq: num(ob, "ltq") as i64,
        open: num(ob, "open") / 100.0,
        high: num(ob, "high") / 100.0,
        low: num(ob, "low") / 100.0,
        prev_close: num(ob, "prev_close") / 100.0,
        volume: num(ob, "volume") as i64,
        oi: num(ob, "oi") as i64,
        total_buy_qty: tb,
        total_sell_qty: ts,
    })
}

fn zero_quote(key: &QuoteKey) -> Quote {
    Quote {
        symbol: key.symbol.clone(),
        exchange: key.exchange.clone(),
        ..Default::default()
    }
}

fn zero_depth(key: &QuoteKey) -> MarketDepth {
    MarketDepth {
        symbol: key.symbol.clone(),
        exchange: key.exchange.clone(),
        bids: vec![DepthLevel::default(); 5],
        asks: vec![DepthLevel::default(); 5],
        ..Default::default()
    }
}

fn instrument_ref(b: &NubraBroker, key: &QuoteKey) -> Result<i64> {
    let token = b
        .resolver()
        .token(&key.symbol, &key.exchange)
        .ok_or_else(|| {
            AppError::Validation(format!(
                "Symbol {} was not found on {}. Check the symbol, or download the master contract again from the broker page.",
                key.symbol, key.exchange
            ))
        })?;
    mapping::ref_id(&token).ok_or_else(|| {
        AppError::Validation(format!(
            "{} on {} has no Nubra instrument id. Download the master contract again.",
            key.symbol, key.exchange
        ))
    })
}

async fn orderbook(b: &NubraBroker, auth: &AuthToken, rid: i64, levels: u8) -> Result<Value> {
    let path = format!("/orderbooks/{}?levels={}", rid, levels);
    let (status, v) = b.call(Method::GET, &path, auth, None).await?;
    if status == 401 || status == 403 {
        return Err(super::session_expired());
    }
    if status >= 400 {
        tracing::warn!(status, "Nubra order book request refused");
        return Err(refused(&v, status));
    }
    Ok(v)
}

/// An index's quote from the feed, its value or previous close from the
/// price endpoint where the feed sent none (web `_get_quotes_via_websocket`,
/// then `_get_index_quote_via_rest` and `_with_prev_close`).
async fn index_quote(b: &NubraBroker, auth: &AuthToken, key: &QuoteKey) -> Result<Quote> {
    let name = b
        .resolver()
        .br_symbol(&key.symbol, &key.exchange)
        .unwrap_or_else(|| key.symbol.clone());
    let snap = index_snapshot(b, auth, &key.symbol, &name, ws_exchange(&key.exchange)).await;
    let mut q = match snap {
        Some(q) if q.close > 0.0 => q,
        snap => {
            let rest = option_chains::index_price(b, auth, key, &name, snap.is_some()).await?;
            match (snap, rest) {
                (Some(mut fed), Some(rest)) => {
                    fed.close = rest.close;
                    set_change(&mut fed);
                    fed
                }
                (fed, rest) => fed.or(rest).unwrap_or_default(),
            }
        }
    };
    q.symbol = key.symbol.clone();
    q.exchange = key.exchange.clone();
    Ok(q)
}

/// A quote without the option chain, which a batch reads once per expiry
/// (web `_read_quote`).
async fn read_quote(b: &NubraBroker, auth: &AuthToken, key: &QuoteKey) -> Result<Quote> {
    if key.exchange.ends_with("_INDEX") {
        return index_quote(b, auth, key).await;
    }
    let rid = instrument_ref(b, key)?;
    let v = orderbook(b, auth, rid, 1).await?;
    Ok(quote_from_orderbook(key, &v).unwrap_or_else(|| {
        tracing::info!("Nubra returned an empty order book for a quote");
        zero_quote(key)
    }))
}

/// `key`'s quote with what the option chain adds, and whether its open
/// interest was read.
async fn quote_with_oi(
    b: &NubraBroker,
    auth: &AuthToken,
    key: &QuoteKey,
    chains: &mut OptionChains,
) -> Result<(Quote, bool)> {
    let mut q = read_quote(b, auth, key).await?;
    let leg = chains.leg(b, auth, key).await?;
    if let Some(leg) = &leg {
        leg.fill_quote(&mut q);
    }
    Ok((q, leg.is_some_and(|l| l.has_oi())))
}

pub async fn get_quote(b: &NubraBroker, auth: &AuthToken, key: &QuoteKey) -> Result<Quote> {
    let (q, _) = quote_with_oi(b, auth, key, &mut OptionChains::default()).await?;
    Ok(q)
}

pub async fn get_multiquotes(
    b: &NubraBroker,
    auth: &AuthToken,
    keys: &[QuoteKey],
) -> Result<Vec<QuoteResult>> {
    Ok(get_chain_quotes(b, auth, keys).await?.quotes)
}

/// One quote per key, in request order, each expiry's option chain read
/// once, and the symbols whose open interest was not obtained. An expired
/// session ends the batch: every other key would fail alike.
pub async fn get_chain_quotes(
    b: &NubraBroker,
    auth: &AuthToken,
    keys: &[QuoteKey],
) -> Result<ChainQuotes> {
    let mut chains = OptionChains::default();
    let mut quotes = Vec::with_capacity(keys.len());
    let mut oi_missing = HashSet::new();
    for key in keys {
        let (data, error, has_oi) = match quote_with_oi(b, auth, key, &mut chains).await {
            Ok((q, has_oi)) => (Some(q), None, has_oi),
            Err(e @ AppError::Auth(_)) => return Err(e),
            Err(e) => (None, Some(e.client_message()), false),
        };
        if !has_oi {
            oi_missing.insert(key.symbol.clone());
        }
        quotes.push(QuoteResult {
            symbol: key.symbol.clone(),
            exchange: key.exchange.clone(),
            data,
            error,
        });
    }
    Ok(ChainQuotes { quotes, oi_missing })
}

pub async fn get_market_depth(
    b: &NubraBroker,
    auth: &AuthToken,
    key: &QuoteKey,
) -> Result<MarketDepth> {
    if key.exchange.ends_with("_INDEX") {
        return Ok(zero_depth(key));
    }
    let rid = instrument_ref(b, key)?;
    let v = orderbook(b, auth, rid, 5).await?;
    let mut d = depth_from_orderbook(key, &v).unwrap_or_else(|| zero_depth(key));
    if d.oi == 0 {
        if let Some(leg) = OptionChains::default().leg(b, auth, key).await? {
            leg.fill_depth(&mut d);
        }
    }
    Ok(d)
}

/// One index as the two channels of a quote snapshot have told it (web
/// `_cache_index_data` / `_cache_ohlcv_data`): the `index` channel gives the
/// value, high, low, volume and previous close and, once it has spoken,
/// is authoritative for them; the `index_bucket` candle always gives the
/// open, and the rest only until then.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(crate) struct IndexSnapshot {
    ltp: f64,
    open: f64,
    high: f64,
    low: f64,
    prev_close: f64,
    volume: i64,
    oi: i64,
    has_index: bool,
}

impl IndexSnapshot {
    /// Fold in one market frame's entries for the names in `wanted`
    /// (already passed through [`feed_name`]).
    pub(crate) fn apply(&mut self, frame: &MarketFrame, wanted: &[String]) {
        let ours = |name: &str| wanted.contains(&feed_name(name));
        match frame {
            MarketFrame::Index(m) => {
                for x in m.indexes.iter().chain(m.instruments.iter()) {
                    if ours(&x.indexname) {
                        self.ltp = x.index_value as f64 / 100.0;
                        self.high = x.high_index_value as f64 / 100.0;
                        self.low = x.low_index_value as f64 / 100.0;
                        self.volume = x.volume;
                        self.prev_close = x.prev_close as f64 / 100.0;
                        self.oi = x.volume_oi;
                        self.has_index = true;
                    }
                }
            }
            MarketFrame::Bucket(m) => {
                for x in m.indexes.iter().chain(m.instruments.iter()) {
                    if ours(&x.indexname) {
                        self.on_bucket(x);
                    }
                }
            }
            MarketFrame::Orderbook(_) | MarketFrame::Greeks(_) => {}
        }
    }

    fn on_bucket(&mut self, x: &proto::WebSocketMsgIndexBucket) {
        if x.open != 0 {
            self.open = x.open as f64 / 100.0;
        }
        if self.has_index {
            return;
        }
        if x.close != 0 {
            self.ltp = x.close as f64 / 100.0;
        }
        if x.high != 0 {
            self.high = x.high as f64 / 100.0;
        }
        if x.low != 0 {
            self.low = x.low as f64 / 100.0;
        }
        self.volume = if x.cumulative_volume != 0 {
            x.cumulative_volume
        } else {
            x.bucket_volume
        };
    }

    /// Whether the wait can end (web `index_quote_arrived`): a value, and
    /// the previous close when the index channel was asked for it.
    pub(crate) fn complete(&self, index_asked: bool) -> bool {
        self.ltp > 0.0 && (!index_asked || self.prev_close > 0.0)
    }

    /// The quote, `None` before any value arrived.
    pub(crate) fn quote(&self) -> Option<Quote> {
        if self.ltp <= 0.0 {
            return None;
        }
        let mut q = Quote {
            ltp: self.ltp,
            open: self.open,
            high: self.high,
            low: self.low,
            close: self.prev_close,
            volume: self.volume,
            oi: self.oi,
            ..Default::default()
        };
        set_change(&mut q);
        Some(q)
    }
}

/// The text frames of an index snapshot: the 1-minute candle channel, then
/// the index channel, both naming the index by its broker symbol (web
/// `_get_quotes_via_websocket`, openalgo#2798 and #2810). `verb` is
/// `batch_subscribe` or `batch_unsubscribe`.
pub(crate) fn index_snapshot_frames(
    verb: &str,
    token: &str,
    name: &str,
    ws_ex: &str,
) -> [String; 2] {
    let payload = super::streaming::batch_payload(&[], &[name.to_string()]);
    [
        format!("{} {} index_bucket {} 1m {}", verb, token, payload, ws_ex),
        format!("{} {} index {} {}", verb, token, payload, ws_ex),
    ]
}

/// One-shot index snapshot over the market socket (web
/// `_get_quotes_via_websocket` index branch). `None` when the socket is
/// unreachable or nothing arrived.
async fn index_snapshot(
    b: &NubraBroker,
    auth: &AuthToken,
    oa_symbol: &str,
    name: &str,
    ws_ex: &str,
) -> Option<Quote> {
    let mut req = b.market_ws_url.as_str().into_client_request().ok()?;
    let h = req.headers_mut();
    h.insert(
        "Authorization",
        format!("Bearer {}", auth.raw()).parse().ok()?,
    );
    h.insert("x-device-id", DEVICE_ID.parse().ok()?);
    let connect = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        tokio_tungstenite::connect_async(req),
    )
    .await;
    let mut ws = match connect {
        Ok(Ok((ws, _))) => ws,
        _ => {
            tracing::debug!("Nubra market socket unavailable for an index quote");
            return None;
        }
    };
    let [bucket_sub, index_sub] = index_snapshot_frames("batch_subscribe", auth.raw(), name, ws_ex);
    if ws.send(Message::Text(bucket_sub)).await.is_err() {
        return None;
    }
    // The candle channel carries no previous close (openalgo#2798).
    let index_asked = ws.send(Message::Text(index_sub)).await.is_ok();
    let wanted = [feed_name(name), feed_name(oa_symbol)];
    let mut snap = IndexSnapshot::default();
    let deadline = tokio::time::Instant::now() + b.snapshot_wait;
    while !snap.complete(index_asked) {
        let msg = match tokio::time::timeout_at(deadline, ws.next()).await {
            Ok(Some(Ok(m))) => m,
            _ => break,
        };
        match msg {
            Message::Text(t) if t.trim() == "Invalid Token" => break,
            Message::Binary(raw) => {
                if let Some(frame) = proto::decode_market(&raw) {
                    snap.apply(&frame, &wanted);
                }
            }
            _ => {}
        }
    }
    let unsubs = index_snapshot_frames("batch_unsubscribe", auth.raw(), name, ws_ex);
    let _ = tokio::time::timeout(std::time::Duration::from_secs(2), async {
        for (unsub, sent) in unsubs.into_iter().zip([true, index_asked]) {
            if sent {
                let _ = ws.send(Message::Text(unsub)).await;
            }
        }
        let _ = ws.close(None).await;
    })
    .await;
    snap.quote()
}

/// Timeseries request body for one chunk.
pub fn history_body(
    api_exchange: &str,
    kind: &str,
    brsymbol: &str,
    start_iso: &str,
    end_iso: &str,
    interval: &str,
) -> Value {
    let mut fields = vec!["open", "high", "low", "close"];
    if kind != "INDEX" {
        // INDEX rejects the whole query for tick_volume.
        fields.push("tick_volume");
    }
    if matches!(kind, "FUT" | "OPT") {
        // A plain count, not paise, on NSE, BSE and MCX (openalgo#2798).
        fields.push("cumulative_oi");
    }
    json!({"query": [{
        "exchange": api_exchange,
        "type": kind,
        "values": [brsymbol],
        "fields": fields,
        "startDate": start_iso,
        "endDate": end_iso,
        "interval": interval,
        "intraDay": false,
        "realTime": false
    }]})
}

/// Merge one `charts` answer into `candles` (keyed by nanosecond `ts`).
/// Returns `Err(reason)` for a rejection. A rejection naming a field "not
/// found in data" is a window with no candles (web openalgo#2798), so a
/// chart's request for history from before a contract listed is empty,
/// not an error.
pub fn merge_chart(
    resp: &Value,
    brsymbol: &str,
    candles: &mut BTreeMap<i64, Candle>,
) -> std::result::Result<(), String> {
    if let Some(e) = resp.get("error").filter(|e| !e.is_null()) {
        let why = match e {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        };
        if why.to_ascii_lowercase().contains(NO_CANDLES_REJECTION) {
            tracing::debug!("Nubra has no candles for a history window");
            return Ok(());
        }
        return Err(why);
    }
    if resp.get("message").and_then(Value::as_str) != Some("charts") {
        return Ok(());
    }
    let Some(values) = resp
        .get("result")
        .and_then(|r| r.get(0))
        .and_then(|r| r.get("values"))
        .and_then(Value::as_array)
    else {
        return Ok(());
    };
    let Some(data) = values.iter().find_map(|v| v.get(brsymbol)) else {
        return Ok(());
    };
    let series = |k: &str| -> Vec<(i64, f64)> {
        data.get(k)
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .map(|p| {
                        (
                            p.get("ts").and_then(Value::as_i64).unwrap_or(0),
                            p.get("v").and_then(Value::as_f64).unwrap_or(0.0),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    for (field, apply) in [("open", 0usize), ("high", 1), ("low", 2), ("close", 3)] {
        for (ts, v) in series(field) {
            let c = candles.entry(ts).or_insert(Candle {
                timestamp: ts,
                ..Default::default()
            });
            let p = v / 100.0;
            match apply {
                0 => c.open = p,
                1 => c.high = p,
                2 => c.low = p,
                _ => c.close = p,
            }
        }
    }
    let mut vol = series("tick_volume");
    if vol.is_empty() {
        vol = series("cumulative_volume");
    }
    for (ts, v) in vol {
        if let Some(c) = candles.get_mut(&ts) {
            c.volume = v as i64;
        }
    }
    for (ts, v) in series("cumulative_oi") {
        if let Some(c) = candles.get_mut(&ts) {
            c.oi = v as i64;
        }
    }
    Ok(())
}

/// Nanosecond candles -> epoch seconds (D/W/M at midnight UTC), sorted. A
/// negative tick volume (ALUMINI 5m, -1,387,600) is 0 with its prices
/// kept: the chart refuses a whole series over one (web openalgo#2798,
/// `clip(lower=0)`).
pub fn finish_candles(candles: BTreeMap<i64, Candle>, interval: &str) -> Vec<Candle> {
    let daily = matches!(interval, "D" | "W" | "M");
    let out: Vec<Candle> = candles
        .into_values()
        .map(|mut c| {
            let mut secs = c.timestamp.div_euclid(1_000_000_000);
            if daily {
                secs -= secs.rem_euclid(86_400);
            }
            c.timestamp = secs;
            c.volume = c.volume.max(0);
            c
        })
        .collect();
    history::sort_dedupe(out)
}

pub async fn get_history(
    b: &NubraBroker,
    auth: &AuthToken,
    req: &HistoryRequest,
) -> Result<Vec<Candle>> {
    let interval = super::TIMEFRAME_MAP
        .iter()
        .find(|(k, _)| *k == req.interval)
        .map(|(_, v)| *v)
        .ok_or_else(|| {
            let supported: Vec<&str> = super::TIMEFRAME_MAP.iter().map(|(k, _)| *k).collect();
            AppError::Validation(format!(
                "Timeframe '{}' is not supported by Nubra. Supported timeframes are: {}",
                req.interval,
                supported.join(", ")
            ))
        })?;
    let (api_exchange, kind) = history_query_target(&req.key.symbol, &req.key.exchange)
        .ok_or_else(|| {
            AppError::Validation(format!(
                "Exchange '{}' is not supported by Nubra. Supported exchanges: NSE, BSE, NFO, BFO, MCX, NSE_INDEX, BSE_INDEX",
                req.key.exchange
            ))
        })?;
    let brsymbol = b
        .resolver()
        .br_symbol(&req.key.symbol, &req.key.exchange)
        .ok_or_else(|| {
            AppError::Validation(format!(
                "Symbol {} was not found on {}. Check the symbol, or download the master contract again from the broker page.",
                req.key.symbol, req.key.exchange
            ))
        })?;
    let now = chrono::Utc::now().naive_utc();
    let mut candles: BTreeMap<i64, Candle> = BTreeMap::new();
    let mut last_failure: Option<String> = None;
    for (from, to) in history::chunks(req.start, req.end, chunk_days(&req.interval)) {
        let start = from.and_hms_opt(0, 0, 0).unwrap_or_default();
        let mut end = to.and_hms_opt(23, 59, 59).unwrap_or_default();
        if end > now {
            end = now;
        }
        if end <= start {
            break;
        }
        let body = history_body(
            api_exchange,
            kind,
            &brsymbol,
            &start.format("%Y-%m-%dT%H:%M:%S.000Z").to_string(),
            &end.format("%Y-%m-%dT%H:%M:%S.000Z").to_string(),
            interval,
        );
        b.history_pacer.acquire().await?;
        match b
            .call(Method::POST, "/charts/timeseries", auth, Some(&body))
            .await
        {
            Ok((status, v)) => {
                if status == 403 {
                    return Err(super::session_expired());
                }
                if let Err(why) = merge_chart(&v, &brsymbol, &mut candles) {
                    tracing::warn!("Nubra refused a history chunk: {}", why);
                    last_failure = Some(why);
                }
            }
            Err(e @ AppError::Auth(_)) => return Err(e),
            Err(e) => {
                tracing::warn!("Nubra history chunk failed: {}", e.code());
                last_failure = Some(e.client_message());
            }
        }
    }
    if candles.is_empty() {
        if let Some(why) = last_failure {
            return Err(AppError::Broker(format!(
                "Nubra rejected the historical data request for {} ({}, {}): {}",
                req.key.symbol, req.key.exchange, req.interval, why
            )));
        }
        return Ok(Vec::new());
    }
    Ok(finish_candles(candles, &req.interval))
}
