//! CoinDCX adapter (web `broker/coindcx/**`, openalgo#2843): crypto spot and
//! USDT-margined perpetual futures, and option market data for BTC, ETH,
//! SOL and XAUT. `broker_type: crypto`, exchange `CRYPTO`, leverage set per
//! pair before each futures order (`leverage_config: true`).
//!
//! What lives where:
//!
//! * `client.rs`: HMAC-signed and public HTTP, error words, throttle
//!   retries; `ratelimit.rs`: the per-call clocks and the host cool-down;
//! * `auth.rs`: the sign-in; the session is `api_key:api_secret`;
//! * `master_contract.rs`: spot markets, futures instruments, options;
//! * `orders.rs`: place, modify, cancel, close-all; `leverage.rs`: which
//!   futures orders set and carry a leverage;
//!   `cancel_all.rs`: Cancel All; `books.rs`: order, trade and position
//!   books; `mapping.rs`: rows; `markets.rs`: the spot markets orders went
//!   to, kept across a restart;
//! * `data.rs`: quotes, depth, multiquotes; `history.rs`: candles;
//!   `funds.rs`: funds in INR;
//! * `streaming.rs`: the feed; `stream_relay.rs`: the loopback relay that
//!   speaks Socket.IO to CoinDCX's two streams.
//!
//! Every book returns OpenAlgo crypto symbols (`BTCINR`, `BTCUSDFUT`,
//! `BTC17DEC2644250CE`). Sizes are coin units, fractional allowed, carried
//! exactly through `place_order_exact`.

mod auth;
mod books;
mod cancel_all;
pub mod client;
mod data;
mod funds;
mod history;
mod leverage;
pub mod mapping;
mod markets;
pub mod master_contract;
mod orders;
pub mod ratelimit;
pub mod stream_relay;
pub mod streaming;
#[cfg(test)]
mod tests;

use crate::brokers::common::http;
use crate::brokers::common::mapping::{Exchange, Product};
use crate::brokers::common::order_markets::OrderMarketStore;
use crate::brokers::common::sizes::{BookSizes, ExactMarketData, Sizes, Volumes};
use crate::brokers::common::streaming::BrokerFeed;
use crate::brokers::common::symbols::SymbolResolver;
use crate::brokers::types::*;
use crate::brokers::{AuthResponse, Broker, BrokerCredentials};
use crate::error::Result;
use async_trait::async_trait;
use client::Rest;
use data::Market;
use serde_json::Value;
use std::sync::Arc;
use stream_relay::{Endpoints, Seeder, StreamKind};

/// `plugin.json` supported_exchanges.
pub const SUPPORTED_EXCHANGES: &[Exchange] = &[Exchange::Crypto];

pub struct CoinDcxBroker {
    market: Arc<Market>,
    stream: Endpoints,
    /// Spot markets orders went to (their open orders are looked up).
    order_markets: markets::OrderMarkets,
}

impl CoinDcxBroker {
    pub fn new(symbols: SymbolResolver) -> Self {
        Self::with_urls(
            symbols,
            client::API_URL,
            client::PUBLIC_URL,
            Endpoints::default(),
        )
    }

    /// Point the adapter at other hosts (tests run a local fake CoinDCX).
    pub fn with_urls(
        symbols: SymbolResolver,
        api_url: impl Into<String>,
        public_url: impl Into<String>,
        stream: Endpoints,
    ) -> Self {
        let rest = Rest::new(http::client(), api_url.into(), public_url.into());
        Self::from_rest(rest, symbols, stream)
    }

    /// An adapter over a configured transport (tests: a fixed clock, short
    /// cool-downs).
    pub fn from_rest(rest: Rest, symbols: SymbolResolver, stream: Endpoints) -> Self {
        Self {
            market: Arc::new(Market::new(rest, symbols)),
            stream,
            order_markets: Default::default(),
        }
    }

    pub(crate) fn rest(&self) -> &Rest {
        &self.market.rest
    }

    pub(crate) fn resolver(&self) -> &SymbolResolver {
        &self.market.symbols
    }
}

/// A new subscription's REST snapshot, as the stream names its fields (web
/// `_seed`, `_seed_option`).
#[async_trait]
impl Seeder for Market {
    async fn seed(&self, kind: StreamKind, brsymbol: &str) -> Option<Value> {
        if kind == StreamKind::Options {
            let row = self.option_ticker(brsymbol).await.ok()?;
            return Some(streaming::Fields::of_ticker(&row).to_json());
        }
        let row = self.symbols.by_brsymbol(mapping::EXCHANGE, brsymbol)?;
        let inst = data::Instrument::of(&row)?;
        let (ltp, high, low, pct, bid, ask) = match self.price_fields(&row, inst).await {
            Ok(f) => f,
            Err(e) => {
                tracing::warn!("CoinDCX seed for {} unavailable: {}", row.symbol, e.code());
                return None;
            }
        };
        let fields = streaming::Fields {
            ltp,
            high,
            low,
            change_percent: pct.filter(|_| ltp.is_some()),
            bid_price: bid,
            ask_price: ask,
            ..Default::default()
        };
        Some(fields.to_json())
    }
}

#[async_trait]
impl Broker for CoinDcxBroker {
    fn id(&self) -> &'static str {
        "coindcx"
    }

    fn name(&self) -> &'static str {
        "CoinDCX"
    }

    fn logo(&self) -> &'static str {
        "/logos/coindcx.svg"
    }

    fn login_kind(&self) -> LoginKind {
        LoginKind::ApiKeySecret
    }

    fn supported_exchanges(&self) -> &'static [Exchange] {
        SUPPORTED_EXCHANGES
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            history: true,
            multiquotes_batch: true,
            margin: false,
            gtt: false,
            streaming: true,
            order_feed: false,
            depth_levels: &[5],
        }
    }

    fn timeframe_map(&self) -> &'static [(&'static str, &'static str)] {
        history::TIMEFRAME_MAP
    }

    fn symbols(&self) -> Option<&SymbolResolver> {
        Some(self.resolver())
    }

    fn leverage_config(&self) -> bool {
        true
    }

    fn broker_type(&self) -> &'static str {
        "crypto"
    }

    async fn authenticate(&self, credentials: BrokerCredentials) -> Result<AuthResponse> {
        auth::authenticate(self, credentials).await
    }

    async fn place_order(&self, auth: &AuthToken, order: &ResolvedOrder) -> Result<OrderResponse> {
        self.place(auth, order, &CryptoQuantity::whole(order.quantity), None)
            .await
    }

    async fn place_order_exact(
        &self,
        auth: &AuthToken,
        order: &ResolvedOrder,
        quantity: &CryptoQuantity,
    ) -> Result<OrderResponse> {
        self.place(auth, order, quantity, None).await
    }

    async fn place_order_with_leverage(
        &self,
        auth: &AuthToken,
        order: &ResolvedOrder,
        quantity: &CryptoQuantity,
        leverage: Option<u32>,
    ) -> Result<OrderResponse> {
        self.place(auth, order, quantity, leverage).await
    }

    async fn modify_order(
        &self,
        auth: &AuthToken,
        order: &ResolvedModify,
    ) -> Result<OrderResponse> {
        self.modify(auth, order, &CryptoQuantity::whole(order.quantity))
            .await
    }

    async fn modify_order_exact(
        &self,
        auth: &AuthToken,
        order: &ResolvedModify,
        quantity: &CryptoQuantity,
    ) -> Result<OrderResponse> {
        self.modify(auth, order, quantity).await
    }

    async fn cancel_order(&self, auth: &AuthToken, order_id: &str) -> Result<OrderResponse> {
        self.cancel(auth, order_id).await
    }

    async fn set_leverage(
        &self,
        auth: &AuthToken,
        instrument: &SymbolData,
        leverage: u32,
    ) -> Result<()> {
        self.update_leverage(auth, instrument, leverage).await
    }

    fn keep_order_markets(&self, store: Arc<dyn OrderMarketStore>) {
        self.order_markets.keep_in(store);
    }

    async fn cancel_all_orders(&self, auth: &AuthToken) -> Result<CancelAllResult> {
        self.cancel_all(auth).await
    }

    async fn close_all_positions(&self, auth: &AuthToken) -> Result<CloseAllResult> {
        self.close_all(auth).await
    }

    fn position_key(&self, symbol: &str, exchange: Exchange, _product: Product) -> String {
        // Every spot market of a coin trades one balance (`open_position`).
        match self.resolver().by_symbol(exchange.as_str(), symbol) {
            Some(r) if r.instrument_type == "SPOT" => format!("{}:coin:{}", exchange, r.name),
            _ => format!("{}:{}", exchange, symbol),
        }
    }

    async fn get_open_position(
        &self,
        auth: &AuthToken,
        symbol: &str,
        exchange: Exchange,
        _product: Product,
    ) -> Result<i64> {
        use rust_decimal::prelude::ToPrimitive;
        let size = self.open_position(auth, symbol, exchange).await?;
        Ok(size.trunc().to_i64().unwrap_or(0))
    }

    async fn get_open_position_exact(
        &self,
        auth: &AuthToken,
        symbol: &str,
        exchange: Exchange,
        _product: Product,
    ) -> Result<rust_decimal::Decimal> {
        self.open_position(auth, symbol, exchange).await
    }

    async fn get_order_book(&self, auth: &AuthToken) -> Result<Vec<Order>> {
        let book = self.order_book(auth).await?.rows.into_iter();
        Ok(book.map(|e| e.row).collect())
    }

    async fn get_trade_book(&self, auth: &AuthToken) -> Result<Vec<Trade>> {
        Ok(self.trades_as_proof(auth).await?.rows)
    }

    async fn orders_as_proof(&self, auth: &AuthToken) -> Result<Proof<TaggedOrder>> {
        let book = self.order_book(auth).await?;
        let rows = book.rows.into_iter();
        Ok(Proof {
            rows: rows.map(|e| TaggedOrder::unjudged(e.row, None)).collect(),
            unread: book.unread,
        })
    }

    async fn trades_as_proof(&self, auth: &AuthToken) -> Result<Proof<Trade>> {
        let book = self.trade_book(auth).await?;
        Ok(Proof {
            rows: book.rows.into_iter().map(|e| e.row).collect(),
            unread: book.unread,
        })
    }

    async fn get_positions(&self, auth: &AuthToken) -> Result<Vec<Position>> {
        // The whole-unit book leaves out a fractional size: a truncated one
        // would misstate the holding (the CRYPTO book reads the exact one).
        Ok(self
            .positions(auth)
            .await?
            .into_iter()
            .filter(|e| e.quantity.fract().is_zero())
            .map(|e| e.row)
            .collect())
    }

    async fn get_order_book_exact(&self, auth: &AuthToken) -> Result<Vec<ExactRow<Order>>> {
        Ok(self.order_book(auth).await?.rows)
    }

    async fn get_trade_book_exact(&self, auth: &AuthToken) -> Result<Vec<ExactRow<Trade>>> {
        Ok(self.trade_book(auth).await?.rows)
    }

    async fn get_positions_exact(&self, auth: &AuthToken) -> Result<Vec<ExactRow<Position>>> {
        self.positions(auth).await
    }

    async fn get_holdings(&self, _auth: &AuthToken) -> Result<Vec<Holding>> {
        // CoinDCX has no holdings book; spot balances appear as positions.
        Ok(Vec::new())
    }

    async fn get_funds(&self, auth: &AuthToken) -> Result<Funds> {
        funds::get_funds(self, auth).await
    }

    async fn get_quote(&self, _auth: &AuthToken, key: &QuoteKey) -> Result<Quote> {
        Ok(self.market.quote(key).await?.0)
    }

    async fn get_multiquotes(
        &self,
        _auth: &AuthToken,
        keys: &[QuoteKey],
    ) -> Result<Vec<QuoteResult>> {
        let rows = self.market.multiquotes(keys).await?;
        Ok(rows.into_iter().map(|(row, _)| row).collect())
    }

    async fn get_market_depth(&self, _auth: &AuthToken, key: &QuoteKey) -> Result<MarketDepth> {
        Ok(self.market.depth(key).await?.0)
    }

    async fn get_history(&self, _auth: &AuthToken, req: &HistoryRequest) -> Result<Vec<Candle>> {
        Ok(self.market.history(req).await?.0)
    }

    fn exact_market_data(&self) -> Option<&dyn ExactMarketData> {
        Some(self)
    }

    async fn download_master_contract(&self, _auth: &AuthToken) -> Result<Vec<SymbolData>> {
        Ok(master_contract::download(self).await?.rows)
    }

    async fn download_master(&self, _auth: &AuthToken) -> Result<MasterContract> {
        master_contract::download(self).await
    }

    fn create_feed(&self, _auth: &AuthToken) -> Result<Box<dyn BrokerFeed>> {
        let seeder: Arc<dyn Seeder> = self.market.clone();
        Ok(Box::new(streaming::CoinDcxFeed::new(
            self.stream.clone(),
            seeder,
        )))
    }
}

/// CoinDCX's sizes are coins, so its market data carries the exact ones.
#[async_trait]
impl ExactMarketData for CoinDcxBroker {
    async fn exact_quote(&self, _auth: &AuthToken, key: &QuoteKey) -> Result<(Quote, Sizes)> {
        self.market.quote(key).await
    }

    async fn exact_multiquotes(
        &self,
        _auth: &AuthToken,
        keys: &[QuoteKey],
    ) -> Result<Vec<(QuoteResult, Sizes)>> {
        self.market.multiquotes(keys).await
    }

    async fn exact_depth(
        &self,
        _auth: &AuthToken,
        key: &QuoteKey,
    ) -> Result<(MarketDepth, Sizes, BookSizes)> {
        self.market.depth(key).await
    }

    async fn exact_history(
        &self,
        _auth: &AuthToken,
        req: &HistoryRequest,
    ) -> Result<(Vec<Candle>, Volumes)> {
        self.market.history(req).await
    }
}
