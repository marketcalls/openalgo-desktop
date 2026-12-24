//! Sizes that are fractions of a coin.
//!
//! The shared quote, book, candle and tick rows count whole units, which is
//! all an Indian venue trades. CoinDCX counts coins, so 0.4 BTC resting on a
//! level read as 0 there. A broker whose sizes can be fractions gives the
//! exact ones here, beside the row's whole ones, and every answer and feed
//! frame made from the row then carries them, as doubles, as the web does.
//! A broker that gives none (every other one) keeps the numbers it had.

use crate::brokers::common::history::SessionReader;
use crate::brokers::common::streaming::Number;
use crate::brokers::types::{
    AuthToken, Candle, HistoryRequest, MarketDepth, Quote, QuoteKey, QuoteResult,
};
use crate::brokers::Broker;
use crate::error::Result;
use async_trait::async_trait;
use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::HashMap;

/// The exact sizes of one quote or tick; `None` leaves the row's own number.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct Sizes {
    pub volume: Option<f64>,
    pub oi: Option<f64>,
    pub bid_quantity: Option<f64>,
    pub ask_quantity: Option<f64>,
    pub total_buy: Option<f64>,
    pub total_sell: Option<f64>,
}

impl Sizes {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// As a tick holds them (`NormalizedTick::sizes`): nothing when empty.
    pub fn boxed(self) -> Option<Box<Self>> {
        (!self.is_empty()).then(|| Box::new(self))
    }

    /// The exact size behind a tick's value, whichever key shows it.
    pub fn of(&self, number: Number) -> Option<f64> {
        match number {
            Number::Volume => self.volume,
            Number::OpenInterest => self.oi,
            Number::BidQuantity => self.bid_quantity,
            Number::AskQuantity => self.ask_quantity,
            Number::TotalBuyQuantity => self.total_buy,
            Number::TotalSellQuantity => self.total_sell,
            _ => None,
        }
    }

    /// Put them over the whole numbers of a quote answer that has the key.
    pub fn write(&self, answer: &mut Map<String, Value>) {
        for (key, size) in [
            ("volume", self.volume),
            ("oi", self.oi),
            ("bid_qty", self.bid_quantity),
            ("ask_qty", self.ask_quantity),
        ] {
            put(answer, key, size);
        }
    }
}

/// The exact sizes of a book: one for each level of a side, in the book's
/// order, and the totals.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct BookSizes {
    pub buy: Vec<f64>,
    pub sell: Vec<f64>,
    pub total_buy: Option<f64>,
    pub total_sell: Option<f64>,
}

impl BookSizes {
    /// Of the levels a book shows (`(price, size)`), whose sums are its
    /// totals. An empty side keeps the row's whole 0, as the web's does.
    pub fn of(buy: &[(f64, f64)], sell: &[(f64, f64)]) -> Self {
        let sizes = |side: &[(f64, f64)]| -> Vec<f64> { side.iter().map(|l| l.1).collect() };
        let total = |side: &[f64]| (!side.is_empty()).then(|| side.iter().sum());
        let (buy, sell) = (sizes(buy), sizes(sell));
        Self {
            total_buy: total(&buy),
            total_sell: total(&sell),
            buy,
            sell,
        }
    }

    /// Put them over the whole numbers of a depth answer: each level's
    /// `quantity` and the totals.
    pub fn write(&self, answer: &mut Map<String, Value>) {
        for (key, sizes) in [("bids", &self.buy), ("asks", &self.sell)] {
            let levels = answer.get_mut(key).and_then(Value::as_array_mut);
            for (level, size) in levels.into_iter().flatten().zip(sizes) {
                if let Some(level) = level.as_object_mut() {
                    put(level, "quantity", Some(*size));
                }
            }
        }
        put(answer, "totalbuyqty", self.total_buy);
        put(answer, "totalsellqty", self.total_sell);
    }
}

fn put(answer: &mut Map<String, Value>, key: &str, size: Option<f64>) {
    let size = size.and_then(serde_json::Number::from_f64);
    if let (Some(slot), Some(size)) = (answer.get_mut(key), size) {
        *slot = Value::Number(size);
    }
}

/// The whole units of a size, as the shared rows hold it.
pub fn whole(size: Option<f64>) -> i64 {
    size.map(|v| v.trunc() as i64).unwrap_or(0)
}

/// Exact candle volumes by bar time (epoch seconds).
pub type Volumes = HashMap<i64, f64>;

/// Market data with the exact sizes beside the shared rows: what a broker
/// whose sizes are fractions of a coin answers besides the `Broker` calls of
/// the same names (`Broker::exact_market_data`).
#[async_trait]
pub trait ExactMarketData: Send + Sync {
    async fn exact_quote(&self, auth: &AuthToken, key: &QuoteKey) -> Result<(Quote, Sizes)>;

    /// One pair for each key, in order; a leg quoted without `oi` came back
    /// without its open interest.
    async fn exact_multiquotes(
        &self,
        auth: &AuthToken,
        keys: &[QuoteKey],
    ) -> Result<Vec<(QuoteResult, Sizes)>>;

    async fn exact_depth(
        &self,
        auth: &AuthToken,
        key: &QuoteKey,
    ) -> Result<(MarketDepth, Sizes, BookSizes)>;

    async fn exact_history(
        &self,
        auth: &AuthToken,
        req: &HistoryRequest,
    ) -> Result<(Vec<Candle>, Volumes)>;
}

/// `broker`'s quote for `key`, with its exact sizes where it has them.
pub async fn quote(
    broker: &dyn Broker,
    auth: &AuthToken,
    key: &QuoteKey,
) -> Result<(Quote, Sizes)> {
    match broker.exact_market_data() {
        Some(exact) => exact.exact_quote(auth, key).await,
        None => Ok((broker.get_quote(auth, key).await?, Sizes::default())),
    }
}

/// `broker`'s batch quotes, with their exact sizes where it has them.
pub async fn multiquotes(
    broker: &dyn Broker,
    auth: &AuthToken,
    keys: &[QuoteKey],
) -> Result<Vec<(QuoteResult, Sizes)>> {
    match broker.exact_market_data() {
        Some(exact) => exact.exact_multiquotes(auth, keys).await,
        None => {
            let rows = broker.get_multiquotes(auth, keys).await?;
            Ok(rows.into_iter().map(|r| (r, Sizes::default())).collect())
        }
    }
}

/// `broker`'s depth for `key`, with its exact sizes where it has them.
pub async fn depth(
    broker: &dyn Broker,
    auth: &AuthToken,
    key: &QuoteKey,
) -> Result<(MarketDepth, Sizes, BookSizes)> {
    match broker.exact_market_data() {
        Some(exact) => exact.exact_depth(auth, key).await,
        None => Ok((
            broker.get_market_depth(auth, key).await?,
            Sizes::default(),
            BookSizes::default(),
        )),
    }
}

/// `broker`'s candles for `req`, with their exact volumes where it has them.
/// `session` reads the market calendar for a broker that asks session by
/// session.
pub async fn history(
    broker: &dyn Broker,
    auth: &AuthToken,
    req: &HistoryRequest,
    session: SessionReader,
) -> Result<(Vec<Candle>, Volumes)> {
    match broker.exact_market_data() {
        Some(exact) => exact.exact_history(auth, req).await,
        None => {
            let candles = broker.get_history_in_sessions(auth, req, session).await?;
            Ok((candles, Volumes::new()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Only the keys the answer has, only the sizes that are known, and
    /// always as a double.
    #[test]
    fn exact_sizes_replace_the_whole_ones() {
        let mut quote = json!({"ltp": 1, "volume": 5, "oi": 2, "bid_qty": 0});
        let sizes = Sizes {
            volume: Some(5.25),
            oi: Some(3.0),
            ask_quantity: Some(9.0),
            ..Default::default()
        };
        sizes.write(quote.as_object_mut().unwrap());
        assert_eq!(
            quote.to_string(),
            r#"{"bid_qty":0,"ltp":1,"oi":3.0,"volume":5.25}"#
        );
        let mut depth = json!({
            "bids": [{"price": 10, "quantity": 0}, {"price": 0, "quantity": 0}],
            "asks": [{"price": 11, "quantity": 2}],
            "totalbuyqty": 0, "totalsellqty": 2,
        });
        BookSizes::of(&[(10.0, 0.4)], &[(11.0, 2.5)]).write(depth.as_object_mut().unwrap());
        assert_eq!(depth["bids"][0]["quantity"], json!(0.4));
        assert_eq!(depth["bids"][1]["quantity"], json!(0), "a padded level");
        assert_eq!(depth["asks"][0]["quantity"], json!(2.5));
        assert_eq!(depth["totalbuyqty"], json!(0.4));
        assert_eq!(depth["totalsellqty"], json!(2.5));
    }
}
