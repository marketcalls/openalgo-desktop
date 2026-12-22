//! CoinDCX quotes, depth and multiquotes (web `api/data.py`). All public,
//! unsigned:
//!
//! * spot: `GET api/exchange/ticker` (every market in one call),
//!   `GET api/market_data/orderbook?pair=&depth=` (1, 5, 10, 20, 50, 100,
//!   200 levels);
//! * futures: `GET public/market_data/v3/current_prices/futures/rt` (every
//!   pair in one call), `GET public/market_data/v3/orderbook/{pair}-futures/
//!   {10|20|50}`;
//! * options: `GET public/api/v1/options/ticker?symbol=` (one contract),
//!   `GET public/api/v1/options/orderbook/{symbol}`.
//!
//! A snapshot serves every symbol of its product, so it is shared for a
//! second; an option ticker for five seconds (a chain asks for every
//! contract, of a host that blocks bursts). Every failure is an error: a
//! quote or depth never answers with zeros.
//!
//! Quantities are coin units, fractions of a coin included (`0.25` BTC).
//! The shared quote and book rows hold their whole part; the exact sizes go
//! beside them (`common::sizes`), and every answer carries those.

use super::client::Rest;
use super::client::{error_message, Reply};
use super::mapping::{text, to_number, EXCHANGE, SPOT_TOKEN_PREFIX};
use crate::brokers::common::sizes::{whole, BookSizes, Sizes};
use crate::brokers::common::symbols::SymToken;
use crate::brokers::common::symbols::SymbolResolver;
use crate::brokers::types::{DepthLevel, MarketDepth, Quote, QuoteKey, QuoteResult};
use crate::cache::TtlCache;
use crate::error::{AppError, Result};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The live prices of one product, keyed by market (spot) or pair.
pub type Snapshot = Arc<HashMap<String, Value>>;

pub const SNAPSHOT_TTL: Duration = Duration::from_secs(1);
pub const OPTION_TICKER_TTL: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Product {
    Spot,
    Futures,
}

/// The product an instrument trades as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Instrument {
    Spot,
    Perpetual,
    Option,
}

impl Instrument {
    pub fn of(row: &SymToken) -> Option<Self> {
        match row.instrument_type.as_str() {
            "SPOT" => Some(Self::Spot),
            "PERPFUT" => Some(Self::Perpetual),
            "CE" | "PE" => Some(Self::Option),
            _ => None,
        }
    }
}

fn data_error(m: impl Into<String>) -> AppError {
    AppError::Broker(m.into())
}

/// The options service nests its message under `error` (web
/// `_option_error`).
pub(crate) fn option_error_text(r: &Reply) -> String {
    match r.data.as_ref().and_then(|d| d.get("error")) {
        Some(Value::Object(e)) => e
            .get("details")
            .filter(|v| !v.is_null() && v.as_str() != Some(""))
            .or_else(|| {
                e.get("message")
                    .filter(|v| !v.is_null() && v.as_str() != Some(""))
            })
            .map(|v| text(Some(v)))
            .unwrap_or_else(|| r.status.to_string()),
        _ => r.message(),
    }
}

/// A spot token less its `S:` prefix: the pair the order book takes.
pub fn spot_pair(row: &SymToken) -> &str {
    row.token
        .strip_prefix(SPOT_TOKEN_PREFIX)
        .unwrap_or(&row.token)
}

/// The fields a quote reads from a snapshot row: (ltp, high, low,
/// change %, bid, ask). Missing ones are `None`.
pub type PriceFields = (
    Option<f64>,
    Option<f64>,
    Option<f64>,
    Option<f64>,
    Option<f64>,
    Option<f64>,
);

/// A side of a book as CoinDCX sends it (`{price: quantity}`), best first,
/// at most `levels` long (web `_fetch_book.side`).
pub fn book_side(raw: Option<&Value>, best_high: bool, levels: usize) -> Vec<(f64, f64)> {
    let mut rows: Vec<(f64, f64)> = raw
        .and_then(Value::as_object)
        .map(|m| {
            m.iter()
                .filter_map(|(p, q)| Some((p.trim().parse::<f64>().ok()?, to_number(Some(q))?)))
                .filter(|(p, _)| p.is_finite())
                .collect()
        })
        .unwrap_or_default();
    rows.sort_by(|a, b| {
        let o = a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal);
        if best_high {
            o.reverse()
        } else {
            o
        }
    });
    rows.truncate(levels);
    rows
}

/// A Book side: (bids, asks), best first.
pub type Book = (Vec<(f64, f64)>, Vec<(f64, f64)>);

/// A previous price from a last price and a percent change (web `ltp / (1
/// + pct / 100)`); `None` where it cannot be derived.
pub fn price_ago(ltp: Option<f64>, pct: Option<f64>) -> Option<f64> {
    let (l, p) = (ltp?, pct?);
    (p != -100.0).then(|| l / (1.0 + p / 100.0))
}

/// A quote from an option ticker row (web `_option_quote`): the ticker has
/// no open or previous close, so both are the price 24 hours ago, derived
/// from the 24-hour change (a fraction there).
pub fn option_quote(key: &QuoteKey, row: &Value) -> (Quote, Sizes) {
    let sizes = Sizes {
        volume: to_number(row.get("volume24h")),
        oi: to_number(row.get("openInterest")),
        ..Default::default()
    };
    let ltp = to_number(row.get("lastPrice"));
    let pct = to_number(row.get("change24h")).map(|f| f * 100.0);
    let ago = price_ago(ltp, pct).unwrap_or(0.0);
    let quote = Quote {
        symbol: key.symbol.clone(),
        exchange: key.exchange.clone(),
        ltp: ltp.unwrap_or(0.0),
        open: ago,
        high: to_number(row.get("highPrice24h")).unwrap_or(0.0),
        low: to_number(row.get("lowPrice24h")).unwrap_or(0.0),
        close: ago,
        volume: whole(sizes.volume),
        bid: to_number(row.get("bidPrice")).unwrap_or(0.0),
        ask: to_number(row.get("askPrice")).unwrap_or(0.0),
        oi: whole(sizes.oi),
        ..Default::default()
    };
    (quote, sizes)
}

/// The daily figures a spot or perpetual quote takes from the two latest
/// daily candles: (today's open, today's volume, previous close).
pub type DayFigures = (Option<f64>, Option<f64>, Option<f64>);

/// A spot or perpetual quote (web `get_quotes`).
pub fn price_quote(key: &QuoteKey, f: PriceFields, day: DayFigures) -> (Quote, Sizes) {
    let (ltp, high, low, _pct, bid, ask) = f;
    let (open, volume, prev) = day;
    let quote = Quote {
        symbol: key.symbol.clone(),
        exchange: key.exchange.clone(),
        ltp: ltp.unwrap_or(0.0),
        open: open.unwrap_or(0.0),
        high: high.unwrap_or(0.0),
        low: low.unwrap_or(0.0),
        close: prev.unwrap_or(0.0),
        volume: whole(volume),
        bid: bid.unwrap_or(0.0),
        ask: ask.unwrap_or(0.0),
        ..Default::default()
    };
    let sizes = Sizes {
        volume,
        ..Default::default()
    };
    (quote, sizes)
}

/// A multiquotes entry from the snapshot (web `get_multiquotes`): open and
/// previous close are the price 24 hours ago; the snapshots carry no
/// volume.
pub fn snapshot_quote(key: &QuoteKey, f: PriceFields) -> Quote {
    let (ltp, high, low, pct, bid, ask) = f;
    let ago = price_ago(ltp, pct).unwrap_or(0.0);
    Quote {
        symbol: key.symbol.clone(),
        exchange: key.exchange.clone(),
        ltp: ltp.unwrap_or(0.0),
        open: ago,
        high: high.unwrap_or(0.0),
        low: low.unwrap_or(0.0),
        close: ago,
        bid: bid.unwrap_or(0.0),
        ask: ask.unwrap_or(0.0),
        ..Default::default()
    }
}

/// A book's levels as the shared rows hold them.
pub(super) fn levels(side: &[(f64, f64)]) -> Vec<DepthLevel> {
    side.iter()
        .map(|&(price, size)| DepthLevel {
            price,
            quantity: whole(Some(size)),
            orders: 0,
        })
        .collect()
}

/// Five-level depth with the quote's prices (web `get_depth`), and the
/// book's exact sizes.
pub fn depth_of(key: &QuoteKey, book: &Book, q: &Quote) -> (MarketDepth, BookSizes) {
    let sizes = BookSizes::of(&book.0, &book.1);
    let depth = MarketDepth {
        symbol: key.symbol.clone(),
        exchange: key.exchange.clone(),
        bids: levels(&book.0),
        asks: levels(&book.1),
        ltp: q.ltp,
        ltq: 0,
        open: q.open,
        high: q.high,
        low: q.low,
        prev_close: q.close,
        volume: q.volume,
        oi: q.oi,
        total_buy_qty: whole(sizes.total_buy),
        total_sell_qty: whole(sizes.total_sell),
    };
    (depth, sizes)
}

/// What market data needs, shared with the stream relay (which seeds a new
/// subscription from it): the transport, the master and the snapshot
/// caches.
pub struct Market {
    pub(crate) rest: Rest,
    pub(crate) symbols: SymbolResolver,
    snapshots: TtlCache<Product, Snapshot>,
    option_tickers: TtlCache<String, Value>,
}

impl Market {
    pub fn new(rest: Rest, symbols: SymbolResolver) -> Self {
        Self {
            rest,
            symbols,
            snapshots: TtlCache::new(4, SNAPSHOT_TTL),
            option_tickers: TtlCache::new(1024, OPTION_TICKER_TTL),
        }
    }

    /// The master row of a CoinDCX instrument (web `_resolve`).
    pub(crate) fn instrument(&self, key: &QuoteKey) -> Result<(SymToken, Instrument)> {
        if !key.exchange.eq_ignore_ascii_case(EXCHANGE) {
            return Err(data_error(format!(
                "CoinDCX serves only the {} exchange, not '{}'",
                EXCHANGE, key.exchange
            )));
        }
        self.symbols
            .by_symbol(EXCHANGE, &key.symbol)
            .and_then(|r| Instrument::of(&r).map(|i| (r, i)))
            .ok_or_else(|| data_error(format!("Symbol '{}' not found on {}", key.symbol, EXCHANGE)))
    }

    /// Spot: `{market: ticker row}`; futures: `{pair: price row}` (web
    /// `_snapshot`).
    pub(crate) async fn snapshot(&self, product: Product) -> Result<Snapshot> {
        let (cached, gen) = self.snapshots.get_with_generation(&product, Instant::now());
        if let Some(s) = cached {
            return Ok(s);
        }
        let snap: HashMap<String, Value> = match product {
            Product::Spot => {
                let r = self.rest.api_get("/exchange/ticker", &[], None).await?;
                match r.list() {
                    Some(l) if r.ok() => l
                        .iter()
                        .filter_map(|row| {
                            let m = row.get("market")?.as_str()?;
                            (!m.is_empty()).then(|| (m.to_string(), row.clone()))
                        })
                        .collect(),
                    _ => return Err(data_error(format!("Spot ticker failed: {}", r.message()))),
                }
            }
            Product::Futures => {
                let r = self
                    .rest
                    .public_get("/market_data/v3/current_prices/futures/rt", &[], None)
                    .await?;
                match r
                    .data
                    .as_ref()
                    .and_then(|d| d.get("prices"))
                    .and_then(Value::as_object)
                {
                    Some(p) if r.ok() => p.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
                    _ => {
                        return Err(data_error(format!(
                            "Futures prices failed: {}",
                            r.message()
                        )))
                    }
                }
            }
        };
        let snap = Arc::new(snap);
        self.snapshots
            .fill(product, snap.clone(), gen, Instant::now());
        Ok(snap)
    }

    /// (ltp, high, low, change %, bid, ask) of a spot or perpetual
    /// instrument from the shared snapshot (web `_price_fields`).
    pub(crate) async fn price_fields(
        &self,
        row: &SymToken,
        kind: Instrument,
    ) -> Result<PriceFields> {
        if kind == Instrument::Spot {
            let snap = self.snapshot(Product::Spot).await?;
            let r = snap
                .get(&row.brsymbol)
                .ok_or_else(|| data_error(format!("No ticker for {}", row.brsymbol)))?;
            let n = |k: &str| to_number(r.get(k));
            return Ok((
                n("last_price"),
                n("high"),
                n("low"),
                n("change_24_hour"),
                n("bid"),
                n("ask"),
            ));
        }
        let snap = self.snapshot(Product::Futures).await?;
        let r = snap
            .get(&row.brsymbol)
            .ok_or_else(|| data_error(format!("No price for {}", row.brsymbol)))?;
        let n = |k: &str| to_number(r.get(k));
        Ok((n("ls"), n("h"), n("l"), n("pc"), None, None))
    }

    /// The ticker row of one option contract (web `_option_ticker`).
    pub(crate) async fn option_ticker(&self, brsymbol: &str) -> Result<Value> {
        let key = brsymbol.to_string();
        let (cached, gen) = self
            .option_tickers
            .get_with_generation(&key, Instant::now());
        if let Some(v) = cached {
            return Ok(v);
        }
        let r = self
            .rest
            .public_get("/api/v1/options/ticker", &[("symbol", key.clone())], None)
            .await?;
        let ok = r.ok()
            && r.data
                .as_ref()
                .and_then(|d| d.get("status"))
                .and_then(Value::as_str)
                == Some("success");
        let row = r
            .data
            .as_ref()
            .and_then(|d| d.get("data"))
            .and_then(Value::as_array)
            .and_then(|a| a.first())
            .filter(|v| v.is_object())
            .cloned();
        match row {
            Some(row) if ok => {
                self.option_tickers
                    .fill(key, row.clone(), gen, Instant::now());
                Ok(row)
            }
            _ => Err(data_error(format!(
                "Option ticker failed for {}: {}",
                brsymbol,
                option_error_text(&r)
            ))),
        }
    }

    /// (bids, asks), best first, at most `levels` long (web `_fetch_book`).
    pub(crate) async fn fetch_book(
        &self,
        row: &SymToken,
        kind: Instrument,
        levels: usize,
    ) -> Result<Book> {
        let (r, body) = match kind {
            Instrument::Option => {
                let r = self
                    .rest
                    .public_get(
                        &format!("/api/v1/options/orderbook/{}", row.brsymbol),
                        &[],
                        None,
                    )
                    .await?;
                let book = r.data.as_ref().and_then(|d| d.get("data")).cloned();
                match book {
                    Some(b @ Value::Object(_)) if r.ok() => (r, b),
                    _ => {
                        return Err(data_error(format!(
                            "Order book failed: {}",
                            option_error_text(&r)
                        )))
                    }
                }
            }
            Instrument::Spot => {
                let depth = [1, 5, 10, 20, 50, 100, 200]
                    .into_iter()
                    .find(|d| *d >= levels)
                    .unwrap_or(200);
                let r = self
                    .rest
                    .api_get(
                        "/market_data/orderbook",
                        &[
                            ("pair", spot_pair(row).into()),
                            ("depth", depth.to_string()),
                        ],
                        None,
                    )
                    .await?;
                let b = r.data.clone().unwrap_or_default();
                (r, b)
            }
            Instrument::Perpetual => {
                let depth = [10, 20, 50]
                    .into_iter()
                    .find(|d| *d >= levels)
                    .unwrap_or(50);
                let r = self
                    .rest
                    .public_get(
                        &format!(
                            "/market_data/v3/orderbook/{}-futures/{}",
                            row.brsymbol, depth
                        ),
                        &[],
                        None,
                    )
                    .await?;
                let b = r.data.clone().unwrap_or_default();
                (r, b)
            }
        };
        if !r.ok() || body.get("bids").is_none() || body.get("asks").is_none() {
            return Err(data_error(format!(
                "Order book failed: {}",
                error_message(r.data.as_ref(), Some(r.status), &r.text)
            )));
        }
        Ok((
            book_side(body.get("bids"), true, levels),
            book_side(body.get("asks"), false, levels),
        ))
    }

    pub(crate) async fn quote(&self, key: &QuoteKey) -> Result<(Quote, Sizes)> {
        let (row, kind) = self.instrument(key)?;
        if kind == Instrument::Option {
            return Ok(option_quote(key, &self.option_ticker(&row.brsymbol).await?));
        }
        let (ltp, high, low, pct, mut bid, mut ask) = self.price_fields(&row, kind).await?;
        if kind == Instrument::Perpetual {
            let (bids, asks) = self.fetch_book(&row, kind, 1).await?;
            bid = bids.first().map(|l| l.0);
            ask = asks.first().map(|l| l.0);
        }
        let day = self.day_figures(&row, kind).await?;
        Ok(price_quote(key, (ltp, high, low, pct, bid, ask), day))
    }

    pub(crate) async fn depth(&self, key: &QuoteKey) -> Result<(MarketDepth, Sizes, BookSizes)> {
        let (row, kind) = self.instrument(key)?;
        let book = self.fetch_book(&row, kind, 5).await?;
        let (q, sizes) = self.quote(key).await?;
        let (depth, book_sizes) = depth_of(key, &book, &q);
        Ok((depth, sizes, book_sizes))
    }

    /// Quotes for many symbols from the shared snapshots, one call per
    /// product (web `get_multiquotes`). A symbol that fails carries its
    /// error; a throttle refusal fails the whole call.
    pub(crate) async fn multiquotes(&self, keys: &[QuoteKey]) -> Result<Vec<(QuoteResult, Sizes)>> {
        let mut out = Vec::with_capacity(keys.len());
        for key in keys {
            let one = async {
                let (row, kind) = self.instrument(key)?;
                if kind == Instrument::Option {
                    let ticker = self.option_ticker(&row.brsymbol).await?;
                    let (mut q, mut sizes) = option_quote(key, &ticker);
                    (q.volume, sizes.volume) = (0, None);
                    return Ok((q, sizes));
                }
                let prices = self.price_fields(&row, kind).await?;
                Ok((snapshot_quote(key, prices), Sizes::default()))
            };
            let (data, error, sizes) = match one.await {
                Ok((q, sizes)) => (Some(q), None, sizes),
                Err(e @ AppError::Busy(_)) => return Err(e),
                Err(e) => (None, Some(e.client_message()), Sizes::default()),
            };
            let row = QuoteResult {
                symbol: key.symbol.clone(),
                exchange: key.exchange.clone(),
                data,
                error,
            };
            out.push((row, sizes));
        }
        Ok(out)
    }

    /// The last price of a spot market; an error when CoinDCX has none, so
    /// a conversion never runs on a guessed rate (web `spot_last_price`).
    pub(crate) async fn spot_last_price(&self, market: &str) -> Result<f64> {
        let snap = self.snapshot(Product::Spot).await?;
        snap.get(market)
            .and_then(|r| to_number(r.get("last_price")))
            .filter(|p| *p > 0.0)
            .ok_or_else(|| {
                data_error(format!(
                    "No price for {}, so the balance cannot be valued",
                    market
                ))
            })
    }
}
