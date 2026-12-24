//! CoinDCX market data feed (web `streaming/coindcx_adapter.py`,
//! `coindcx_mapping.py`), through the loopback relay that speaks Socket.IO
//! to CoinDCX's two streams (`stream_relay.rs`). Market data is public: no
//! key is sent.
//!
//! Channels per mode (web `CoinDCXChannelMapper`):
//!
//! | product | LTP | Quote | Depth |
//! | --- | --- | --- | --- |
//! | futures | `currentPrices@futures@rt` | same | plus `{pair}@orderbook@10-futures` |
//! | spot | `currentPrices@spot@1s` | plus `priceStats@spot@60s` | prices plus `{pair}@orderbook@20` |
//! | option | `{symbol}.ticker` | same | plus `{symbol}.orderbook.25` |
//!
//! A price channel carries every market of its product in one join, so a
//! channel is joined for its first holder and left after its last. Events:
//!
//! * `currentPrices@futures#...`: `prices{pair: {ls, h, l, pc}}`: last
//!   price, day high and low, change in percent;
//! * `currentPrices@spot#...`: `prices{market: ltp}`;
//! * `priceStats@spot#...`: `stats{market: {pc}}`;
//! * `ticker`: an option's ticker, as the REST ticker (`change24h` a
//!   fraction);
//! * `depth-snapshot` replaces a book, `depth-update` changes levels
//!   (quantity 0 removes one); `s` names the book: the market for spot and
//!   options, `BTCUSDT` for the futures pair `B-BTC_USDT`.
//!
//! Values merge per instrument as on the web: the previous close is
//! derived from the change (`ltp / (1 + pc / 100)`), the change from it,
//! and a price outside the day's range widens it. What the streams never
//! carry (open, average price, last quantity, trade time; volume and OI
//! outside options) is left out, never sent as 0. A book keeps at most five
//! levels a side, as the web publishes; quantities are coin units, and the
//! exact ones go beside the shared rows' whole ones (`common::sizes`). A new
//! subscription is seeded with the REST snapshot (web `_seed`), and so is
//! every instrument again after a reconnect, which starts the merge afresh
//! (the web keeps its merged values and does not seed again). A snapshot
//! that arrives after a live price fills in only what no packet has brought
//! (`Merged::seed`); the web's then replaces the newer price for a moment.

use super::data::levels;
use super::stream_relay::{
    self, event_frame, seed_drop_frame, seed_request_frame, Endpoints, Seeder, StreamKind,
    StreamRelay, SEED_KEY,
};
use crate::brokers::common::relay;
use crate::brokers::common::sizes::{whole, BookSizes, Sizes};
use crate::brokers::common::streaming::{
    now_ms, AbsentFields, BrokerFeed, ExtraField, FeedEvent, FeedMode, FeedSubscription, Message,
    NormalizedDepth, NormalizedTick, QuoteField, WsRequest,
};
use crate::error::{AppError, Result};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

pub const FUTURES_PRICES: &str = "currentPrices@futures@rt";
pub const SPOT_PRICES: &str = "currentPrices@spot@1s";
pub const SPOT_STATS: &str = "priceStats@spot@60s";
/// Levels a side the web publishes (`DEPTH_LEVELS`).
pub const DEPTH_LEVELS: usize = 5;
/// Levels a side kept while updates arrive; the far end is dropped.
const MAX_BOOK_LEVELS: usize = 500;

/// The product a subscription streams as: a spot token starts `S:`, a
/// futures token is its pair (`B-BTC_USDT`), an option's its CoinDCX
/// symbol (`BTC-17DEC26-44250-C-USDT`).
pub fn kind_of(token: &str) -> StreamKind {
    if token.starts_with(super::mapping::SPOT_TOKEN_PREFIX) {
        StreamKind::Spot
    } else if token.starts_with("B-") && token.contains('_') {
        StreamKind::Futures
    } else {
        StreamKind::Options
    }
}

/// The channels a subscription needs (web `CoinDCXChannelMapper`).
pub fn channels(kind: StreamKind, brsymbol: &str, pair: &str, mode: FeedMode) -> Vec<String> {
    let depth = mode == FeedMode::Depth;
    match kind {
        StreamKind::Options => {
            let mut c = vec![format!("{}.ticker", brsymbol)];
            if depth {
                c.push(format!("{}.orderbook.25", brsymbol));
            }
            c
        }
        StreamKind::Spot => match mode {
            FeedMode::Ltp => vec![SPOT_PRICES.into()],
            FeedMode::Quote => vec![SPOT_PRICES.into(), SPOT_STATS.into()],
            FeedMode::Depth => vec![SPOT_PRICES.into(), format!("{}@orderbook@20", pair)],
        },
        StreamKind::Futures => {
            let mut c = vec![FUTURES_PRICES.to_string()];
            if depth {
                c.push(format!("{}@orderbook@10-futures", pair));
            }
            c
        }
    }
}

/// The `s` a book event of this instrument carries: `B-BTC_USDT` ->
/// `BTCUSDT` for futures (web `_futures_depth_name`), the symbol otherwise.
pub fn depth_name(kind: StreamKind, brsymbol: &str) -> String {
    match kind {
        StreamKind::Futures => brsymbol
            .split_once('-')
            .map(|(_, b)| b)
            .unwrap_or(brsymbol)
            .replace('_', ""),
        _ => brsymbol.to_string(),
    }
}

fn num(v: Option<&Value>) -> Option<f64> {
    super::mapping::to_number(v)
}

/// Values one packet carries; `None` is not carried.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Fields {
    pub ltp: Option<f64>,
    pub high: Option<f64>,
    pub low: Option<f64>,
    pub change_percent: Option<f64>,
    pub volume: Option<f64>,
    pub oi: Option<f64>,
    pub bid_price: Option<f64>,
    pub bid_qty: Option<f64>,
    pub ask_price: Option<f64>,
    pub ask_qty: Option<f64>,
}

impl Fields {
    /// An option ticker row, REST or stream (web `_ticker_fields`):
    /// `change24h` is a fraction, 0.07 being +7%.
    pub fn of_ticker(row: &Value) -> Self {
        Self {
            ltp: num(row.get("lastPrice")),
            high: num(row.get("highPrice24h")),
            low: num(row.get("lowPrice24h")),
            change_percent: num(row.get("change24h")).map(|c| c * 100.0),
            volume: num(row.get("volume24h")),
            oi: num(row.get("openInterest")),
            bid_price: num(row.get("bidPrice")),
            bid_qty: num(row.get("bidSize")),
            ask_price: num(row.get("askPrice")),
            ask_qty: num(row.get("askSize")),
        }
    }

    /// The fields of a seed answer, named as the web's merged dict.
    pub fn of_seed(v: &Value) -> Self {
        let g = |k: &str| num(v.get(k));
        Self {
            ltp: g("ltp"),
            high: g("high"),
            low: g("low"),
            change_percent: g("change_percent"),
            volume: g("volume"),
            oi: g("oi"),
            bid_price: g("bid_price"),
            bid_qty: g("bid_qty"),
            ask_price: g("ask_price"),
            ask_qty: g("ask_qty"),
        }
    }

    pub fn to_json(self) -> Value {
        let mut m = serde_json::Map::new();
        for (k, v) in [
            ("ltp", self.ltp),
            ("high", self.high),
            ("low", self.low),
            ("change_percent", self.change_percent),
            ("volume", self.volume),
            ("oi", self.oi),
            ("bid_price", self.bid_price),
            ("bid_qty", self.bid_qty),
            ("ask_price", self.ask_price),
            ("ask_qty", self.ask_qty),
        ] {
            if let Some(x) = v {
                m.insert(k.into(), Value::from(x));
            }
        }
        Value::Object(m)
    }
}

/// An instrument's merged values (web `last_values`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Merged {
    pub f: Fields,
    pub close: Option<f64>,
}

impl Merged {
    /// Merge one live packet (web `_publish_for_ids`): a price outside the
    /// day's range widens it unless the packet names the range; the previous
    /// close follows the change.
    pub fn merge(&mut self, mut p: Fields) {
        if let Some(ltp) = p.ltp {
            if p.high.is_none() {
                p.high = self.f.high.map(|h| h.max(ltp));
            }
            if p.low.is_none() {
                p.low = self.f.low.map(|l| l.min(ltp));
            }
        }
        let o = |new: Option<f64>, old: Option<f64>| new.or(old);
        self.f = Fields {
            ltp: o(p.ltp, self.f.ltp),
            high: o(p.high, self.f.high),
            low: o(p.low, self.f.low),
            change_percent: o(p.change_percent, self.f.change_percent),
            volume: o(p.volume, self.f.volume),
            oi: o(p.oi, self.f.oi),
            bid_price: o(p.bid_price, self.f.bid_price),
            bid_qty: o(p.bid_qty, self.f.bid_qty),
            ask_price: o(p.ask_price, self.f.ask_price),
            ask_qty: o(p.ask_qty, self.f.ask_qty),
        };
        if let (Some(pct), Some(ltp)) = (p.change_percent, self.f.ltp) {
            if pct != -100.0 {
                self.close = Some(ltp / (1.0 + pct / 100.0));
            }
        }
    }

    /// Fill in from the REST snapshot what no live packet has brought. The
    /// snapshot was read before it arrived, so a value the stream sent
    /// meanwhile is the newer one and stays; the snapshot's day range is
    /// widened to it, and the previous close comes from the snapshot's own
    /// price and change.
    pub fn seed(&mut self, p: Fields) {
        let live = self.f;
        let reach = |edge: Option<f64>, out: fn(f64, f64) -> f64| match live.ltp {
            Some(ltp) => edge.map(|e| out(e, ltp)),
            None => edge,
        };
        self.f = Fields {
            ltp: live.ltp.or(p.ltp),
            high: live.high.or(reach(p.high, f64::max)),
            low: live.low.or(reach(p.low, f64::min)),
            change_percent: live.change_percent.or(p.change_percent),
            volume: live.volume.or(p.volume),
            oi: live.oi.or(p.oi),
            bid_price: live.bid_price.or(p.bid_price),
            bid_qty: live.bid_qty.or(p.bid_qty),
            ask_price: live.ask_price.or(p.ask_price),
            ask_qty: live.ask_qty.or(p.ask_qty),
        };
        if self.close.is_none() {
            self.close = match (p.change_percent, p.ltp.or(live.ltp)) {
                (Some(pct), Some(ltp)) if pct != -100.0 => Some(ltp / (1.0 + pct / 100.0)),
                _ => None,
            };
        }
    }

    pub fn change(&self) -> Option<f64> {
        Some(self.f.ltp? - self.close?)
    }
}

/// One side of a book: price -> quantity.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Side(Vec<(f64, f64)>);

impl Side {
    fn apply(&mut self, raw: Option<&Value>) {
        let Some(m) = raw.and_then(Value::as_object) else {
            return;
        };
        for (p, q) in m {
            let (Some(price), Some(qty)) = (p.trim().parse::<f64>().ok(), num(Some(q))) else {
                continue;
            };
            let at = self.0.iter().position(|l| l.0 == price);
            match (at, qty == 0.0) {
                (Some(i), true) => {
                    self.0.remove(i);
                }
                (Some(i), false) => self.0[i].1 = qty,
                (None, false) => self.0.push((price, qty)),
                (None, true) => {}
            }
        }
    }

    /// The best `n` levels: highest first for bids, lowest for asks.
    pub fn best(&self, bids: bool, n: usize) -> Vec<(f64, f64)> {
        let mut v = self.0.clone();
        v.sort_by(|a, b| {
            let o = a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal);
            if bids {
                o.reverse()
            } else {
                o
            }
        });
        v.truncate(n);
        v
    }

    fn bound(&mut self, bids: bool) {
        if self.0.len() > MAX_BOOK_LEVELS {
            self.0 = self.best(bids, MAX_BOOK_LEVELS);
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Book {
    pub bids: Side,
    pub asks: Side,
}

/// A side's levels, best first: (price, quantity).
type Levels = Vec<(f64, f64)>;

impl Book {
    /// The levels a frame shows (bids, asks) and their exact sizes.
    fn shown(&self) -> (Levels, Levels, BookSizes) {
        let bids = self.bids.best(true, DEPTH_LEVELS);
        let asks = self.asks.best(false, DEPTH_LEVELS);
        let sizes = BookSizes::of(&bids, &asks);
        (bids, asks, sizes)
    }
}

#[derive(Debug, Clone)]
struct Sub {
    symbol: String,
    exchange: String,
    mode: FeedMode,
    kind: StreamKind,
    brsymbol: String,
    pair: String,
}

impl Sub {
    fn of(s: &FeedSubscription) -> Self {
        let kind = kind_of(&s.token);
        let pair = s
            .token
            .strip_prefix(super::mapping::SPOT_TOKEN_PREFIX)
            .unwrap_or(&s.token)
            .to_string();
        Self {
            symbol: s.symbol.clone(),
            exchange: s.exchange.clone(),
            mode: s.mode,
            kind,
            brsymbol: s.brsymbol.clone(),
            pair,
        }
    }

    fn channels(&self) -> Vec<String> {
        channels(self.kind, &self.brsymbol, &self.pair, self.mode)
    }

    fn price_key(&self) -> (StreamKind, String) {
        (self.kind, self.brsymbol.clone())
    }

    fn depth_key(&self) -> (StreamKind, String) {
        (self.kind, depth_name(self.kind, &self.brsymbol))
    }
}

/// What the streams never carry.
const NEVER_SENT: AbsentFields = AbsentFields::of(&[
    QuoteField::Open,
    QuoteField::AveragePrice,
    QuoteField::LastQuantity,
    QuoteField::LastTradeTime,
]);

type Key = (StreamKind, String);

pub struct CoinDcxFeed {
    ends: Endpoints,
    seeder: Arc<dyn Seeder>,
    relay: parking_lot::Mutex<Option<StreamRelay>>,
    /// `symbol|exchange` -> subscription.
    subs: HashMap<String, Sub>,
    /// Channel -> holders on this connection.
    channel_users: HashMap<String, usize>,
    cache: HashMap<Key, Merged>,
    books: HashMap<Key, Book>,
    /// Instruments already seeded in this session.
    seeded: HashSet<String>,
    /// Instruments whose snapshot was asked for and has not come.
    unanswered: HashSet<Key>,
}

fn sub_key(symbol: &str, exchange: &str) -> String {
    format!("{}|{}", symbol, exchange)
}

impl CoinDcxFeed {
    pub fn new(ends: Endpoints, seeder: Arc<dyn Seeder>) -> Self {
        Self {
            ends,
            seeder,
            relay: parking_lot::Mutex::new(None),
            subs: HashMap::new(),
            channel_users: HashMap::new(),
            cache: HashMap::new(),
            books: HashMap::new(),
            seeded: HashSet::new(),
            unanswered: HashSet::new(),
        }
    }

    /// Instruments with merged values (bounded by subscriptions).
    pub fn cached(&self) -> usize {
        self.cache.len() + self.books.len()
    }

    fn hold(&mut self, channels: &[String]) -> Vec<Message> {
        let mut out = Vec::new();
        for c in channels {
            let n = self.channel_users.entry(c.clone()).or_insert(0);
            *n += 1;
            if *n == 1 {
                out.push(Message::Text(event_frame("join", c)));
            }
        }
        out
    }

    fn release(&mut self, channels: &[String]) -> Vec<Message> {
        let mut out = Vec::new();
        for c in channels {
            if let Some(n) = self.channel_users.get_mut(c) {
                *n = n.saturating_sub(1);
                if *n == 0 {
                    self.channel_users.remove(c);
                    out.push(Message::Text(event_frame("leave", c)));
                }
            }
        }
        out
    }

    /// Drop what no remaining subscription needs; the frame that takes back
    /// a snapshot still waiting to be read, if one is.
    fn forget(&mut self, sub: &Sub) -> Option<Message> {
        let (pk, dk) = (sub.price_key(), sub.depth_key());
        let mut take_back = None;
        if !self.subs.values().any(|s| s.price_key() == pk) {
            self.cache.remove(&pk);
            if self.unanswered.remove(&pk) {
                take_back = Some(seed_drop_frame(pk.0, &pk.1));
            }
        }
        if !self
            .subs
            .values()
            .any(|s| s.mode == FeedMode::Depth && s.depth_key() == dk)
        {
            self.books.remove(&dk);
        }
        take_back
    }

    fn tick(&self, sub: &Sub, m: &Merged, book: Option<&Book>, now: i64) -> NormalizedTick {
        let f = m.f;
        // A Depth holder hears every price, its frame without `depth` until
        // the first book (web `_publish_for_ids` publishes to every
        // subscription); with a book, the book's own event carries it.
        let mode = match (sub.mode, book) {
            (FeedMode::Depth, None) => FeedMode::Depth,
            _ => FeedMode::Quote,
        };
        let mut t = NormalizedTick {
            symbol: sub.symbol.clone(),
            exchange: sub.exchange.clone(),
            mode: mode.code(),
            ltp: f.ltp.unwrap_or(0.0),
            high: f.high.unwrap_or(0.0),
            low: f.low.unwrap_or(0.0),
            close: m.close.unwrap_or(0.0),
            volume: whole(f.volume),
            oi: whole(f.oi),
            change: m.change().unwrap_or(0.0),
            change_percent: f.change_percent.unwrap_or(0.0),
            timestamp_ms: now,
            absent: NEVER_SENT,
            ..Default::default()
        };
        let mut exact = Sizes {
            volume: f.volume,
            oi: f.oi,
            bid_quantity: f.bid_qty,
            ask_quantity: f.ask_qty,
            ..Default::default()
        };
        t.extras.bid_price = f.bid_price;
        t.extras.bid_quantity = f.bid_qty.map(|q| whole(Some(q)));
        t.extras.ask_price = f.ask_price;
        t.extras.ask_quantity = f.ask_qty.map(|q| whole(Some(q)));
        for (known, field) in [
            (f.ltp.is_some(), QuoteField::Ltp),
            (f.high.is_some(), QuoteField::High),
            (f.low.is_some(), QuoteField::Low),
            (m.close.is_some(), QuoteField::Close),
            (f.volume.is_some(), QuoteField::Volume),
        ] {
            if !known {
                t.mark_absent(field);
            }
        }
        if f.oi.is_some() {
            t.mark_carried(QuoteField::OpenInterest);
        } else {
            t.mark_absent(QuoteField::OpenInterest);
        }
        if m.change().is_some() || f.change_percent.is_some() {
            t.mark_carried(QuoteField::Change);
        } else {
            t.mark_absent(QuoteField::Change);
        }
        match book.filter(|_| sub.mode == FeedMode::Depth) {
            Some(b) => {
                let (_, _, sizes) = b.shown();
                t.total_buy_quantity = whole(sizes.total_buy);
                t.total_sell_quantity = whole(sizes.total_sell);
                (exact.total_buy, exact.total_sell) = (sizes.total_buy, sizes.total_sell);
            }
            None => {
                t.mark_absent(QuoteField::TotalBuyQuantity);
                t.mark_absent(QuoteField::TotalSellQuantity);
            }
        }
        t.sizes = exact.boxed();
        t
    }

    fn depth(sub: &Sub, m: Option<&Merged>, b: &Book, now: i64) -> NormalizedDepth {
        let (bids, asks, sizes) = b.shown();
        let ltp = m.and_then(|m| m.f.ltp);
        let mut absent = AbsentFields::of(&[QuoteField::Orders]);
        if ltp.is_none() {
            absent = absent.with(QuoteField::Ltp);
        }
        NormalizedDepth {
            symbol: sub.symbol.clone(),
            exchange: sub.exchange.clone(),
            ltp: ltp.unwrap_or(0.0),
            total_buy_quantity: whole(sizes.total_buy),
            total_sell_quantity: whole(sizes.total_sell),
            buy: levels(&bids),
            sell: levels(&asks),
            timestamp_ms: now,
            absent,
            sizes,
            ..Default::default()
        }
    }

    /// Merge a live packet's `fields` into the instrument at `key` and
    /// publish it to its holders.
    fn publish(&mut self, key: &Key, fields: Fields) -> Vec<FeedEvent> {
        self.publish_with(key, |m| m.merge(fields))
    }

    /// Change the instrument at `key` and publish it to its holders: a Quote
    /// tick when a price is known, and the book again to a Depth holder.
    fn publish_with(&mut self, key: &Key, change: impl FnOnce(&mut Merged)) -> Vec<FeedEvent> {
        let holders: Vec<Sub> = self
            .subs
            .values()
            .filter(|s| &s.price_key() == key)
            .cloned()
            .collect();
        if holders.is_empty() {
            return Vec::new();
        }
        let m = {
            let m = self.cache.entry(key.clone()).or_default();
            change(m);
            *m
        };
        let now = now_ms();
        let mut out = Vec::new();
        for sub in &holders {
            let book = self.books.get(&sub.depth_key());
            if m.f.ltp.is_some() {
                out.push(FeedEvent::Tick(self.tick(sub, &m, book, now)));
            }
            if let (FeedMode::Depth, Some(b)) = (sub.mode, book) {
                out.push(FeedEvent::Depth(Self::depth(sub, Some(&m), b, now)));
            }
        }
        out
    }

    fn on_futures_prices(&mut self, data: &Value) -> Vec<FeedEvent> {
        let Some(prices) = data.get("prices").and_then(Value::as_object) else {
            return Vec::new();
        };
        let keys: HashSet<Key> = self
            .subs
            .values()
            .filter(|s| s.kind == StreamKind::Futures)
            .map(Sub::price_key)
            .collect();
        let mut out = Vec::new();
        for key in keys {
            let Some(row) = prices.get(&key.1).filter(|r| r.is_object()) else {
                continue;
            };
            let f = Fields {
                ltp: num(row.get("ls")),
                high: num(row.get("h")),
                low: num(row.get("l")),
                change_percent: num(row.get("pc")),
                ..Default::default()
            };
            if f != Fields::default() {
                out.extend(self.publish(&key, f));
            }
        }
        out
    }

    fn on_spot(&mut self, data: &Value, stats: bool) -> Vec<FeedEvent> {
        let table = data
            .get(if stats { "stats" } else { "prices" })
            .and_then(Value::as_object);
        let Some(table) = table else {
            return Vec::new();
        };
        let keys: HashSet<Key> = self
            .subs
            .values()
            .filter(|s| s.kind == StreamKind::Spot)
            .map(Sub::price_key)
            .collect();
        let mut out = Vec::new();
        for key in keys {
            let f = if stats {
                Fields {
                    change_percent: num(table.get(&key.1).and_then(|r| r.get("pc"))),
                    ..Default::default()
                }
            } else {
                Fields {
                    ltp: num(table.get(&key.1)),
                    ..Default::default()
                }
            };
            if f != Fields::default() {
                out.extend(self.publish(&key, f));
            }
        }
        out
    }

    fn on_depth(&mut self, event: &str, data: &Value) -> Vec<FeedEvent> {
        let kind = match data.get("pr").and_then(Value::as_str) {
            Some("spot") => StreamKind::Spot,
            Some("options") => StreamKind::Options,
            _ => StreamKind::Futures,
        };
        let key: Key = (kind, super::mapping::text(data.get("s")));
        let holders: Vec<Sub> = self
            .subs
            .values()
            .filter(|s| s.mode == FeedMode::Depth && s.depth_key() == key)
            .cloned()
            .collect();
        let Some(first) = holders.first() else {
            return Vec::new();
        };
        let price_key = first.price_key();
        let book = self.books.entry(key).or_default();
        if event == "depth-snapshot" {
            *book = Book::default();
        }
        book.bids.apply(data.get("bids"));
        book.asks.apply(data.get("asks"));
        book.bids.bound(true);
        book.asks.bound(false);
        let (bid, ask) = (
            book.bids.best(true, 1).first().copied(),
            book.asks.best(false, 1).first().copied(),
        );
        let fields = Fields {
            bid_price: bid.map(|l| l.0),
            bid_qty: bid.map(|l| l.1),
            ask_price: ask.map(|l| l.0),
            ask_qty: ask.map(|l| l.1),
            ..Default::default()
        };
        // The best bid and ask join the instrument's values, and the book
        // goes to its Depth holders only (web `_on_depth` publishes to the
        // depth subscriptions); a Quote holder sees the new bid and ask
        // with the next price. The tick in front is marked as carrying no
        // price, so the bridge publishes nothing for it and only takes its
        // bid, ask and totals into the snapshot the book's frame is built
        // from.
        let m = {
            let m = self.cache.entry(price_key).or_default();
            m.merge(fields);
            // The book's own best, a side it emptied included: `merge`
            // keeps an old value where the new one is missing, which would
            // leave a bid or ask the book no longer has (correctness review
            // 2026-12-20).
            m.f.bid_price = bid.map(|l| l.0);
            m.f.bid_qty = bid.map(|l| l.1);
            m.f.ask_price = ask.map(|l| l.0);
            m.f.ask_qty = ask.map(|l| l.1);
            *m
        };
        let now = now_ms();
        let mut out: Vec<FeedEvent> = self
            .books
            .get(&first.depth_key())
            .map(|b| {
                let mut t = self.tick(first, &m, Some(b), now);
                t.mark_absent(QuoteField::Ltp);
                // A side the book emptied has no best price: said, or the
                // bridge keeps the last one (the web's frames do, and show
                // a bid nobody has any more).
                if bid.is_none() {
                    t.extras.clear(ExtraField::BidPrice);
                    t.extras.clear(ExtraField::BidQuantity);
                }
                if ask.is_none() {
                    t.extras.clear(ExtraField::AskPrice);
                    t.extras.clear(ExtraField::AskQuantity);
                }
                FeedEvent::Tick(t)
            })
            .into_iter()
            .collect();
        out.extend(holders.iter().filter_map(|sub| {
            let b = self.books.get(&sub.depth_key())?;
            Some(FeedEvent::Depth(Self::depth(sub, Some(&m), b, now)))
        }));
        out
    }

    fn on_seed(&mut self, v: &Value) -> Vec<FeedEvent> {
        let kind: Option<StreamKind> = v
            .get("kind")
            .and_then(|k| serde_json::from_value(k.clone()).ok());
        let (Some(kind), Some(br), Some(fields)) = (
            kind,
            v.get("brsymbol").and_then(Value::as_str),
            v.get("fields"),
        ) else {
            return Vec::new();
        };
        let key = (kind, br.to_string());
        self.unanswered.remove(&key);
        let mut fields = Fields::of_seed(fields);
        // The book says who bids and asks, a side it emptied included.
        if self.books.contains_key(&(kind, depth_name(kind, br))) {
            fields = Fields {
                bid_price: None,
                bid_qty: None,
                ask_price: None,
                ask_qty: None,
                ..fields
            };
        }
        self.publish_with(&key, |m| m.seed(fields))
    }

    /// Decode one text frame.
    pub fn parse_text(&mut self, text: &str) -> Vec<FeedEvent> {
        if let Some(c) = relay::control(text) {
            return match c {
                Ok(()) => vec![FeedEvent::AuthOk],
                Err(m) => vec![FeedEvent::AuthFailed(m)],
            };
        }
        if text.starts_with("{\"openalgo_coindcx_seed\"") {
            let v: Value = serde_json::from_str(text).unwrap_or_default();
            return v.get(SEED_KEY).map(|s| self.on_seed(s)).unwrap_or_default();
        }
        let Some(body) = text.strip_prefix("42") else {
            return vec![FeedEvent::Heartbeat];
        };
        let Ok(Value::Array(ev)) = serde_json::from_str::<Value>(body) else {
            return Vec::new();
        };
        let event = ev.first().and_then(Value::as_str).unwrap_or("");
        let payload = ev.get(1).cloned().unwrap_or_default();
        let data = match payload.get("data").cloned().unwrap_or(payload) {
            Value::String(s) => serde_json::from_str(&s).unwrap_or_default(),
            other => other,
        };
        if !data.is_object() {
            return Vec::new();
        }
        if event.starts_with("currentPrices@futures#") {
            self.on_futures_prices(&data)
        } else if event.starts_with("currentPrices@spot#") {
            self.on_spot(&data, false)
        } else if event.starts_with("priceStats@spot#") {
            self.on_spot(&data, true)
        } else if event == "ticker" {
            match data.get("symbol").and_then(Value::as_str) {
                Some(s) => {
                    let key = (StreamKind::Options, s.to_string());
                    self.publish(&key, Fields::of_ticker(&data))
                }
                None => Vec::new(),
            }
        } else if event == "depth-snapshot" || event == "depth-update" {
            self.on_depth(event, &data)
        } else {
            Vec::new()
        }
    }
}

impl BrokerFeed for CoinDcxFeed {
    fn broker(&self) -> &'static str {
        "coindcx"
    }

    fn ws_request(&self) -> Result<WsRequest> {
        let url = stream_relay::ensure_started(&self.relay, &self.ends, &self.seeder)?;
        url.as_str()
            .into_client_request()
            .map_err(|_| AppError::Internal("CoinDCX feed relay address is invalid".into()))
    }

    /// A new session starts afresh: the manager sends every subscription
    /// again, the relay's session joins nothing until then, and each
    /// instrument is seeded again from REST, so its first frames are whole.
    fn on_connected(&mut self) -> Vec<Message> {
        self.subs.clear();
        self.channel_users.clear();
        self.cache.clear();
        self.books.clear();
        self.seeded.clear();
        self.unanswered.clear();
        Vec::new()
    }

    fn awaits_auth_ack(&self) -> bool {
        true
    }

    /// The relay opens CoinDCX's stream before its ready frame comes.
    fn auth_ack_deadline(&self) -> Option<Duration> {
        Some(relay::READY_DEADLINE)
    }

    fn subscribe_frames(&mut self, subs: &[FeedSubscription]) -> Vec<Message> {
        let mut out = Vec::new();
        for s in subs {
            let key = sub_key(&s.symbol, &s.exchange);
            if let Some(old) = self.subs.remove(&key) {
                out.extend(self.release(&old.channels()));
            }
            let sub = Sub::of(s);
            out.extend(self.hold(&sub.channels()));
            if self.seeded.insert(key.clone()) {
                out.push(seed_request_frame(sub.kind, &sub.brsymbol));
                self.unanswered.insert(sub.price_key());
            }
            self.subs.insert(key, sub);
        }
        out
    }

    fn unsubscribe_frames(&mut self, subs: &[FeedSubscription]) -> Vec<Message> {
        let mut out = Vec::new();
        for s in subs {
            let key = sub_key(&s.symbol, &s.exchange);
            self.seeded.remove(&key);
            if let Some(old) = self.subs.remove(&key) {
                out.extend(self.release(&old.channels()));
                out.extend(self.forget(&old));
            }
        }
        out
    }

    fn mode_change_frames(
        &mut self,
        _old: &FeedSubscription,
        new: &FeedSubscription,
    ) -> Vec<Message> {
        let key = sub_key(&new.symbol, &new.exchange);
        let sub = Sub::of(new);
        // Join what the new mode needs before leaving what it does not.
        let mut out = self.hold(&sub.channels());
        if let Some(old) = self.subs.insert(key, sub) {
            out.extend(self.release(&old.channels()));
            out.extend(self.forget(&old));
        }
        out
    }

    fn parse(&mut self, msg: &Message) -> Vec<FeedEvent> {
        match msg {
            Message::Text(t) => self.parse_text(t),
            Message::Pong(_) => vec![FeedEvent::Heartbeat],
            _ => Vec::new(),
        }
    }

    fn supported_depth_levels(&self) -> &'static [u8] {
        &[5]
    }
}
