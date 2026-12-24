//! The binary frames of Nubra's Market Data V2 socket (web
//! `streaming/market_frames.py`). A frame is one protobuf `MdsWsApiBatch`,
//! whose layout Nubra publishes in its documentation rather than as a file:
//! each message's fields are numbered from 1 in the documented order. Fields
//! nothing here needs are named in a comment.
//!
//! Prices are paise and times nanoseconds. A value Nubra left out or sent as
//! zero is not available, except in a book: an empty side or a total of zero is
//! a fact about the book.

use crate::brokers::types::DepthLevel;

/// Levels of a book.
const LEVELS: usize = 5;

/// `MdsWsApiBatch`. 1 is its time, 2 its update type.
#[derive(Clone, PartialEq, Eq, ::prost::Message)]
struct Batch {
    #[prost(message, optional, tag = "3")]
    fast: Option<FastBatch>,
    #[prost(message, optional, tag = "4")]
    stats: Option<StatsBatch>,
    #[prost(message, optional, tag = "5")]
    orderbook: Option<OrderbookBatch>,
    #[prost(message, optional, tag = "6")]
    candles: Option<CandlesBatch>,
}

#[derive(Clone, PartialEq, Eq, ::prost::Message)]
struct FastBatch {
    #[prost(message, repeated, tag = "1")]
    instruments: Vec<InstrumentFast>,
    #[prost(message, repeated, tag = "2")]
    indexes: Vec<IndexFast>,
}

#[derive(Clone, PartialEq, Eq, ::prost::Message)]
struct StatsBatch {
    #[prost(message, repeated, tag = "1")]
    instruments: Vec<InstrumentStats>,
}

#[derive(Clone, PartialEq, Eq, ::prost::Message)]
struct OrderbookBatch {
    #[prost(message, repeated, tag = "1")]
    instruments: Vec<InstrumentOrderbook>,
}

#[derive(Clone, PartialEq, Eq, ::prost::Message)]
struct CandlesBatch {
    #[prost(message, repeated, tag = "1")]
    instruments: Vec<InstrumentCandle>,
    #[prost(message, repeated, tag = "2")]
    indexes: Vec<IndexCandle>,
}

#[derive(Clone, Copy, PartialEq, Eq, ::prost::Message)]
struct InstrumentFast {
    #[prost(int64, tag = "1")]
    ref_id: i64,
    #[prost(int64, tag = "2")]
    timestamp: i64,
    #[prost(int64, tag = "3")]
    last_traded_price: i64,
}

#[derive(Clone, PartialEq, Eq, ::prost::Message)]
struct IndexFast {
    #[prost(string, tag = "1")]
    index_symbol: String,
    #[prost(int64, tag = "2")]
    timestamp: i64,
    #[prost(int64, tag = "3")]
    price: i64,
}

/// 3 is the reference price and 4 the indicative price. 6, the average price,
/// is left out on purpose: on 23 December 2026 it was below the day's low
/// (RELIANCE 1196.54 against 1223.40, openalgo#2928).
#[derive(Clone, Copy, PartialEq, Eq, ::prost::Message)]
struct InstrumentStats {
    #[prost(int64, tag = "1")]
    ref_id: i64,
    #[prost(int64, tag = "2")]
    timestamp: i64,
    #[prost(int64, tag = "5")]
    last_traded_quantity: i64,
    #[prost(int64, tag = "7")]
    volume_quantity: i64,
    #[prost(int64, tag = "8")]
    open_interest: i64,
}

#[derive(Clone, PartialEq, Eq, ::prost::Message)]
struct InstrumentOrderbook {
    #[prost(int64, tag = "1")]
    ref_id: i64,
    #[prost(int64, tag = "2")]
    timestamp: i64,
    #[prost(message, repeated, tag = "3")]
    bids: Vec<OrderBookLevel>,
    #[prost(message, repeated, tag = "4")]
    asks: Vec<OrderBookLevel>,
    #[prost(int64, tag = "5")]
    total_buy_quantity: i64,
    #[prost(int64, tag = "6")]
    total_sell_quantity: i64,
}

#[derive(Clone, Copy, PartialEq, Eq, ::prost::Message)]
struct OrderBookLevel {
    #[prost(int64, tag = "1")]
    price: i64,
    #[prost(int64, tag = "2")]
    quantity: i64,
    #[prost(int64, tag = "3")]
    orders: i64,
}

/// 2 is the length of the candle, 7 its close and 8 its volume: the last price
/// and the day's volume come from the other channels.
#[derive(Clone, Copy, PartialEq, Eq, ::prost::Message)]
struct InstrumentCandle {
    #[prost(int64, tag = "1")]
    ref_id: i64,
    #[prost(int64, tag = "3")]
    bucket_timestamp: i64,
    #[prost(int64, tag = "4")]
    open_price: i64,
    #[prost(int64, tag = "5")]
    high_price: i64,
    #[prost(int64, tag = "6")]
    low_price: i64,
}

/// As an instrument's candle, without a volume.
#[derive(Clone, PartialEq, Eq, ::prost::Message)]
struct IndexCandle {
    #[prost(string, tag = "1")]
    index_symbol: String,
    #[prost(int64, tag = "3")]
    bucket_timestamp: i64,
    #[prost(int64, tag = "4")]
    open_price: i64,
    #[prost(int64, tag = "5")]
    high_price: i64,
    #[prost(int64, tag = "6")]
    low_price: i64,
}

/// What Nubra calls a symbol: an instrument's `refId`, or an index's name.
/// Ordered as a command lists them.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) enum Item {
    Ref(i64),
    Name(String),
}

/// What one channel says about one item, with prices in rupees. `None` is a
/// value Nubra has not sent, which leaves the one before it standing.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Update {
    pub item: Item,
    /// Nanoseconds: when Nubra said so, or for a candle the start of its day.
    pub at: i64,
    pub said: Said,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Said {
    Fast {
        ltp: Option<f64>,
    },
    Stats {
        volume: Option<i64>,
        oi: Option<i64>,
        last_quantity: Option<i64>,
    },
    Orderbook(Book),
    Candle {
        open: Option<f64>,
        high: Option<f64>,
        low: Option<f64>,
    },
}

/// A whole book, as Nubra sent it.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Book {
    pub buy: Vec<DepthLevel>,
    pub sell: Vec<DepthLevel>,
    pub total_buy: i64,
    pub total_sell: i64,
}

fn price(paise: i64) -> Option<f64> {
    known(paise).map(rupees)
}

fn rupees(paise: i64) -> f64 {
    paise as f64 / 100.0
}

fn known(value: i64) -> Option<i64> {
    (value != 0).then_some(value)
}

fn levels(side: &[OrderBookLevel]) -> Vec<DepthLevel> {
    side.iter()
        .take(LEVELS)
        .map(|level| DepthLevel {
            price: rupees(level.price),
            quantity: level.quantity,
            orders: level.orders,
        })
        .collect()
}

fn candle(item: Item, day: i64, [open, high, low]: [i64; 3]) -> Update {
    Update {
        item,
        at: day,
        said: Said::Candle {
            open: price(open),
            high: price(high),
            low: price(low),
        },
    }
}

/// A frame's updates; `None` when it is not a V2 batch.
pub(super) fn read_frame(raw: &[u8]) -> Option<Vec<Update>> {
    let batch = <Batch as prost::Message>::decode(raw).ok()?;
    let mut updates = Vec::new();
    let fast = batch.fast.unwrap_or_default();
    updates.extend(fast.instruments.into_iter().map(|i| Update {
        item: Item::Ref(i.ref_id),
        at: i.timestamp,
        said: Said::Fast {
            ltp: price(i.last_traded_price),
        },
    }));
    updates.extend(fast.indexes.into_iter().map(|i| Update {
        item: Item::Name(i.index_symbol),
        at: i.timestamp,
        said: Said::Fast {
            ltp: price(i.price),
        },
    }));
    let stats = batch.stats.unwrap_or_default();
    updates.extend(stats.instruments.into_iter().map(|i| Update {
        item: Item::Ref(i.ref_id),
        at: i.timestamp,
        said: Said::Stats {
            volume: known(i.volume_quantity),
            oi: known(i.open_interest),
            last_quantity: known(i.last_traded_quantity),
        },
    }));
    let books = batch.orderbook.unwrap_or_default();
    updates.extend(books.instruments.into_iter().map(|i| Update {
        item: Item::Ref(i.ref_id),
        at: i.timestamp,
        said: Said::Orderbook(Book {
            buy: levels(&i.bids),
            sell: levels(&i.asks),
            total_buy: i.total_buy_quantity,
            total_sell: i.total_sell_quantity,
        }),
    }));
    let candles = batch.candles.unwrap_or_default();
    updates.extend(candles.instruments.into_iter().map(|c| {
        let prices = [c.open_price, c.high_price, c.low_price];
        candle(Item::Ref(c.ref_id), c.bucket_timestamp, prices)
    }));
    updates.extend(candles.indexes.into_iter().map(|c| {
        let prices = [c.open_price, c.high_price, c.low_price];
        candle(Item::Name(c.index_symbol), c.bucket_timestamp, prices)
    }));
    Some(updates)
}
