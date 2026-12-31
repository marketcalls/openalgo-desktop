//! Broker adapters.
//!
//! Every adapter implements `Broker`: translation between the broker's
//! shapes and OpenAlgo's. Inputs are resolved OpenAlgo requests; outputs
//! (books, quotes, ticks) carry OpenAlgo symbols and exchanges. Optional
//! capabilities (margin, GTT, streaming) default to `AppError::Unsupported`.
//! The trait is object safe: the registry hands out `Arc<dyn Broker>`.

pub mod aliceblue;
pub mod angel;
pub mod arrow;
pub mod catalog;
pub mod coindcx;
pub mod common;
pub mod compositedge;
mod credentials;
pub mod definedge;
pub mod deltaexchange;
pub mod dhan;
pub mod dhan_sandbox;
pub mod families;
pub mod firstock;
pub mod fivepaisa;
pub mod fivepaisaxts;
pub mod flattrade;
pub mod fyers;
pub mod groww;
pub mod hdfcsecurities;
pub mod hdfcsky;
pub mod ibulls;
pub mod iifl;
pub mod iiflcapital;
pub mod indmoney;
pub mod jainamxts;
pub mod kotak;
#[cfg(any(test, feature = "test-support"))]
pub mod mock;
pub mod motilal;
pub mod mstock;
pub mod nubra;
pub mod nuvama;
pub mod paytm;
pub mod pocketful;
pub mod rmoney;
pub mod rupeezy;
pub mod sahi;
pub mod samco;
// CI's native E2E test build (src/e2e.rs) and the tests of it.
#[cfg(any(test, feature = "test-support"))]
pub mod scripted;
pub mod setup_guide;
pub mod shoonya;
pub mod tradejini;
pub mod tradesmart;
pub mod types;
pub mod upstox;
pub mod wisdom;
pub mod zebu;
pub mod zerodha;

pub use credentials::{AuthResponse, BrokerCredentials, RatePlan};

use crate::error::{AppError, Result};
use async_trait::async_trait;
use common::mapping::{position_product, same_product, Exchange, OrderStatus, PriceType, Product};
use common::position_read::Held;
use common::streaming::{BrokerFeed, OrderFeed};
use common::symbols::SymbolResolver;
use std::collections::HashMap;
use std::sync::Arc;
use types::*;

/// The broker module contract (web `.claude/skills/broker-integration`).
#[async_trait]
pub trait Broker: Send + Sync {
    // ---- identity and capabilities ----

    /// Broker id, e.g. `zerodha`.
    fn id(&self) -> &'static str;
    /// Display name.
    fn name(&self) -> &'static str;
    /// Logo path served by the UI.
    fn logo(&self) -> &'static str;
    /// How the trader signs in.
    fn login_kind(&self) -> LoginKind;
    /// Exchanges the broker trades (web `plugin.json` `supported_exchanges`).
    fn supported_exchanges(&self) -> &'static [Exchange];
    /// Optional capabilities implemented by this adapter.
    fn capabilities(&self) -> Capabilities;
    /// OpenAlgo interval -> broker interval, in the order `/intervals` lists them.
    fn timeframe_map(&self) -> &'static [(&'static str, &'static str)];

    /// Whether this broker needs TOTP on its login form.
    fn requires_totp(&self) -> bool {
        matches!(self.login_kind(), LoginKind::DirectTotp { fields } if fields.contains(&"totp"))
    }

    /// The symbol master this adapter resolves against, when it has one.
    /// Used by the default `close_all_positions`.
    fn symbols(&self) -> Option<&SymbolResolver> {
        None
    }

    /// The concrete adapter, for broker-specific sign-in helpers (the
    /// Definedge OTP request, the Samco static IP check). `None` unless the
    /// adapter opts in.
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        None
    }

    /// API plans the broker sells with different request limits, for
    /// Broker Configuration: `(id, label, what it allows)`, the default
    /// (what applies until the trader picks one) first. Empty when the
    /// broker has one set of limits.
    fn rate_plans(&self) -> &'static [RatePlan] {
        &[]
    }

    /// Pace requests for the plan with this id (one of `rate_plans`);
    /// anything else is the default plan.
    fn set_rate_plan(&self, _plan: &str) {}

    /// The plan requests are paced for now, when the broker has plans.
    fn rate_plan(&self) -> Option<&'static str> {
        None
    }

    /// Requests counted today against the broker's daily caps, per request
    /// category, saved so a restart keeps the day's count (Fyers). Empty
    /// when the broker has no daily cap.
    fn daily_request_counts(&self) -> Vec<common::ratelimit::DailyCount> {
        Vec::new()
    }

    /// Count requests saved earlier today as already sent.
    fn restore_daily_request_counts(&self, _counts: &[common::ratelimit::DailyCount]) {}

    // ---- auth and session lifecycle ----

    /// Exchange login credentials (or an OAuth code) for a session token.
    async fn authenticate(&self, credentials: BrokerCredentials) -> Result<AuthResponse>;

    /// A browser sign-in whose address needs a broker call first (Dhan's
    /// consent). `None` means the catalogue's authorize URL applies.
    /// `credentials.redirect_uri` carries the callback address.
    async fn begin_login(&self, _credentials: &BrokerCredentials) -> Result<Option<String>> {
        Ok(None)
    }

    /// A stored session is being used again without a new login (resume
    /// after the app restarted): rebuild per-login state the token does not
    /// carry (Kotak's UCC) from the stored broker credentials. Login secrets
    /// (password, TOTP, codes) are never set here.
    fn restore_session(&self, _credentials: &BrokerCredentials) {}

    /// Stop everything the adapter runs on its own (order pollers, cached
    /// per-session state). Called on broker logout, at the daily session
    /// boundary and on app shutdown; must be idempotent.
    async fn on_logout(&self) {}

    // ---- orders ----

    async fn place_order(&self, auth: &AuthToken, order: &ResolvedOrder) -> Result<OrderResponse>;

    /// A live order with the request's `strategy`, for an adapter whose web
    /// plugin sends it to the broker (Rupeezy's `order_identifier`). The
    /// order service's live placement calls this; the default sends the
    /// order without it.
    async fn place_order_with_strategy(
        &self,
        auth: &AuthToken,
        order: &ResolvedOrder,
        _strategy: &str,
    ) -> Result<OrderResponse> {
        self.place_order(auth, order).await
    }

    async fn modify_order(&self, auth: &AuthToken, order: &ResolvedModify)
        -> Result<OrderResponse>;

    async fn cancel_order(&self, auth: &AuthToken, order_id: &str) -> Result<OrderResponse>;

    // ---- crypto: exact sizes and leverage ----

    /// Place a `CRYPTO` order whose size is carried exactly (it may be
    /// fractional). `order.quantity` holds the size truncated to whole
    /// units. Default: whole sizes go through `place_order`; fractional ones
    /// are refused (only crypto venues override this).
    async fn place_order_exact(
        &self,
        auth: &AuthToken,
        order: &ResolvedOrder,
        quantity: &CryptoQuantity,
    ) -> Result<OrderResponse> {
        match quantity.as_whole() {
            Some(units) => {
                let mut whole = order.clone();
                whole.quantity = units;
                self.place_order(auth, &whole).await
            }
            None => Err(AppError::Validation(
                "This broker accepts whole-number quantities only.".into(),
            )),
        }
    }

    /// Modify a `CRYPTO` order to an exact size (see `place_order_exact`).
    async fn modify_order_exact(
        &self,
        auth: &AuthToken,
        order: &ResolvedModify,
        quantity: &CryptoQuantity,
    ) -> Result<OrderResponse> {
        match quantity.as_whole() {
            Some(units) => {
                let mut whole = order.clone();
                whole.quantity = units;
                self.modify_order(auth, &whole).await
            }
            None => Err(AppError::Validation(
                "This broker accepts whole-number quantities only.".into(),
            )),
        }
    }

    /// Whether the venue takes a per-instrument leverage before each order
    /// (web `plugin.json` `leverage_config`). The order service then applies
    /// the leverage saved on the Leverage page through `set_leverage`.
    fn leverage_config(&self) -> bool {
        false
    }

    /// Web `plugin.json` `broker_type`: `IN_stock`, or `crypto`.
    fn broker_type(&self) -> &'static str {
        "IN_stock"
    }

    /// Place a `CRYPTO` order with the leverage the trader chose for it
    /// (`None`: keep the broker's), inside the order's placement. Default:
    /// set it on the instrument, then place the order; a refused setting is
    /// logged and the order still goes, as on the web.
    async fn place_order_with_leverage(
        &self,
        auth: &AuthToken,
        order: &ResolvedOrder,
        quantity: &CryptoQuantity,
        leverage: Option<u32>,
    ) -> Result<OrderResponse> {
        if let Some(l) = leverage {
            let set = self.set_leverage(auth, &order.instrument, l);
            if let Err(e) = common::outcome::before_send(set).await {
                tracing::warn!(
                    "Leverage {}x for {} was not set ({}); the order goes at the leverage the broker has",
                    l,
                    order.symbol,
                    e.code()
                );
            }
        }
        self.place_order_exact(auth, order, quantity).await
    }

    /// Set the leverage used for new orders on one instrument.
    async fn set_leverage(
        &self,
        _auth: &AuthToken,
        _instrument: &SymbolData,
        _leverage: u32,
    ) -> Result<()> {
        Err(AppError::Unsupported("leverage"))
    }

    /// The leverage currently set on one instrument.
    async fn get_leverage(&self, _auth: &AuthToken, _instrument: &SymbolData) -> Result<f64> {
        Err(AppError::Unsupported("leverage"))
    }

    /// Keep in `store`, and read back from it, the markets this adapter
    /// sent orders to. Called once at start, before a session. Default:
    /// nothing to keep, the broker lists every open order.
    fn keep_order_markets(&self, _store: Arc<dyn common::order_markets::OrderMarketStore>) {}

    /// Cancel every `open` / `trigger pending` order (web
    /// `cancel_all_orders_api`). Default: order book, then one cancel each.
    async fn cancel_all_orders(&self, auth: &AuthToken) -> Result<CancelAllResult> {
        let book = self.get_order_book(auth).await?;
        let mut result = CancelAllResult::default();
        for o in book {
            let pending = o
                .status
                .parse::<OrderStatus>()
                .map(OrderStatus::is_pending)
                .unwrap_or(false);
            if !pending {
                continue;
            }
            match self.cancel_order(auth, &o.order_id).await {
                Ok(_) => result.cancelled.push(o.order_id),
                Err(e) => {
                    tracing::warn!("Cancel of order {} failed: {}", o.order_id, e.code());
                    result.failed.push(o.order_id)
                }
            }
        }
        Ok(result)
    }

    /// Square off every open position with a MARKET order (web
    /// `close_all_positions`). Default: position book, one exit order each.
    async fn close_all_positions(&self, auth: &AuthToken) -> Result<CloseAllResult> {
        self.symbols().ok_or(AppError::Unsupported("close_all"))?;
        let positions = self.get_positions(auth).await?;
        let mut result = CloseAllResult::default();
        for p in positions.iter().filter(|p| p.quantity != 0) {
            // An exit with no definite answer is reported with the advice to
            // check the order book, never as refused (LOG-08).
            let placed = self.square_off(auth, p).await;
            result.record(&format!("{} ({})", p.symbol, p.exchange), placed);
        }
        Ok(result)
    }

    /// Square off the position `p` of the position book with a MARKET order,
    /// resolved through `symbols()`.
    async fn square_off(&self, auth: &AuthToken, p: &Position) -> Result<OrderResponse> {
        let symbols = self.symbols().ok_or(AppError::Unsupported("close_all"))?;
        let req = OrderRequest {
            symbol: p.symbol.clone(),
            exchange: p.exchange.clone(),
            side: if p.quantity > 0 { "SELL" } else { "BUY" }.to_string(),
            quantity: p.quantity.abs(),
            price: 0.0,
            order_type: PriceType::Market.as_str().to_string(),
            product: p.product.clone(),
            validity: "DAY".to_string(),
            trigger_price: None,
            disclosed_quantity: None,
            amo: false,
        };
        let order = ResolvedOrder::resolve(&req, symbols)?;
        common::outcome::placing(self.place_order(auth, &order)).await
    }

    /// The product under which this broker's books show an order that was
    /// sent as `product`. Another one where the broker has one product for
    /// several of OpenAlgo's: what reads the books for an order or a position
    /// has to look under that one.
    fn book_product(&self, _exchange: Exchange, product: Product) -> Product {
        product
    }

    /// The position `get_open_position` answers for, as a lock key: a smart
    /// order or a close holds it from reading the position until its order
    /// is placed, so two that name one position differently must share it.
    fn position_key(&self, symbol: &str, exchange: Exchange, product: Product) -> String {
        let shown = self.book_product(exchange, product);
        let product = position_product(exchange.as_str(), shown.as_str());
        format!("{}:{}:{}", exchange, symbol, product)
    }

    /// Net quantity of one OpenAlgo symbol/exchange/product (web
    /// `get_open_position`), 0 when flat. Default: scan the position book.
    async fn get_open_position(
        &self,
        auth: &AuthToken,
        symbol: &str,
        exchange: Exchange,
        product: Product,
    ) -> Result<i64> {
        let positions = self.get_positions(auth).await?;
        Ok(positions
            .iter()
            .find(|p| {
                p.symbol == symbol
                    && p.exchange == exchange.as_str()
                    && same_product(exchange.as_str(), &p.product, product.as_str())
            })
            .map(|p| i64::from(p.quantity))
            .unwrap_or(0))
    }

    /// `get_open_position` with the exact signed size: a crypto spot
    /// balance can be fractional (0.0005 BTC), which the whole-unit answer
    /// truncates. A live CRYPTO smart order decides on this. Default: the
    /// whole-unit answer.
    async fn get_open_position_exact(
        &self,
        auth: &AuthToken,
        symbol: &str,
        exchange: Exchange,
        product: Product,
    ) -> Result<rust_decimal::Decimal> {
        let units = self
            .get_open_position(auth, symbol, exchange, product)
            .await?;
        Ok(rust_decimal::Decimal::from(units))
    }

    // ---- books (OpenAlgo symbols, lowercase statuses) ----

    async fn get_order_book(&self, auth: &AuthToken) -> Result<Vec<Order>>;
    async fn get_trade_book(&self, auth: &AuthToken) -> Result<Vec<Trade>>;
    async fn get_positions(&self, auth: &AuthToken) -> Result<Vec<Position>>;

    /// The position book as `get_positions` shows it, and the exchanges
    /// whose positions the broker did not return this time: a position
    /// missing there may still be open. Most brokers answer the whole book
    /// or an error. An adapter whose `get_positions` shows a read that
    /// failed, all of it or one segment, as a book without those rows says
    /// so here.
    async fn get_positions_and_unread(
        &self,
        auth: &AuthToken,
    ) -> Result<(Vec<Position>, Vec<&'static str>)> {
        Ok((self.get_positions(auth).await?, Vec::new()))
    }

    /// What the account holds, for the checks before an order or an exit: the
    /// position book, unless that leaves open positions out
    /// (`shows_every_position`).
    async fn get_held_positions(&self, auth: &AuthToken) -> Result<Held> {
        let (positions, unread) = self.get_positions_and_unread(auth).await?;
        Ok(Held {
            positions,
            unread,
            ..Held::default()
        })
    }

    /// Whether the position book, when it was read, has every open position.
    /// Samco's has not those carried over from an earlier day: the page shows
    /// it as the web's does, and no check goes by it.
    fn shows_every_position(&self) -> bool {
        true
    }

    /// Whether this adapter tags every order with its own client tag and
    /// says in `get_order_book_tagged` which row has it. Only then is a tag
    /// the way to find an unconfirmed order (LOG-08 P1-4); the reader never
    /// decides it from the rows.
    fn reports_order_tags(&self) -> bool {
        false
    }

    /// The order book with the client tag each order was sent with, for
    /// adapters that tag their orders and read the tag back; `None` tags
    /// elsewhere. The order reconciler reads this once per pass to find an
    /// order whose placement had no definite answer (LOG-08).
    async fn get_order_book_tagged(&self, auth: &AuthToken) -> Result<Vec<TaggedOrder>> {
        Ok(self
            .get_order_book(auth)
            .await?
            .into_iter()
            .map(|order| TaggedOrder::unjudged(order, None))
            .collect())
    }

    /// The order book and the trade book as proof ([`Proof`]).
    async fn orders_as_proof(&self, auth: &AuthToken) -> Result<Proof<TaggedOrder>> {
        Ok(self.get_order_book_tagged(auth).await?.into())
    }
    async fn trades_as_proof(&self, auth: &AuthToken) -> Result<Proof<Trade>> {
        Ok(self.get_trade_book(auth).await?.into())
    }

    /// The order sent with `client_tag`, whose answer was lost, was found in
    /// the book as `order_id`. For an adapter that judges its rows
    /// ([`types::Standing`]).
    fn lost_order_found(&self, _client_tag: &str, _order_id: &str) {}

    /// The order book with exact sizes (crypto). Default: the whole-unit
    /// book. Only venues whose `broker_type` is `crypto` are asked.
    async fn get_order_book_exact(&self, auth: &AuthToken) -> Result<Vec<ExactRow<Order>>> {
        Ok(self
            .get_order_book(auth)
            .await?
            .into_iter()
            .map(|o| {
                let q = i64::from(o.quantity);
                ExactRow::whole(o, q)
            })
            .collect())
    }

    /// The trade book with exact sizes (see `get_order_book_exact`).
    async fn get_trade_book_exact(&self, auth: &AuthToken) -> Result<Vec<ExactRow<Trade>>> {
        Ok(self
            .get_trade_book(auth)
            .await?
            .into_iter()
            .map(|t| {
                let q = i64::from(t.quantity);
                ExactRow::whole(t, q)
            })
            .collect())
    }

    /// Positions with exact signed sizes, fractional spot balances included
    /// (see `get_order_book_exact`).
    async fn get_positions_exact(&self, auth: &AuthToken) -> Result<Vec<ExactRow<Position>>> {
        Ok(self
            .get_positions(auth)
            .await?
            .into_iter()
            .map(|p| {
                let q = i64::from(p.quantity);
                ExactRow::whole(p, q)
            })
            .collect())
    }
    async fn get_holdings(&self, auth: &AuthToken) -> Result<Vec<Holding>>;
    async fn get_funds(&self, auth: &AuthToken) -> Result<Funds>;

    /// Holdings with the broker's own portfolio totals when it reports them
    /// (Angel's `totalholding`). Default: the holdings, no totals, and the
    /// caller computes them (web `calculate_portfolio_statistics`).
    async fn get_holdings_with_totals(&self, auth: &AuthToken) -> Result<HoldingsBook> {
        Ok(HoldingsBook {
            holdings: self.get_holdings(auth).await?,
            totals: None,
        })
    }

    /// Margin for a basket of legs (web `calculate_margin_api`).
    async fn calculate_margin(
        &self,
        _auth: &AuthToken,
        _legs: &[MarginLeg],
    ) -> Result<MarginResult> {
        Err(AppError::Unsupported("margin"))
    }

    // ---- market data ----

    async fn get_quote(&self, auth: &AuthToken, key: &QuoteKey) -> Result<Quote>;

    /// Quotes for many instruments, one entry per key in request order.
    /// Default: one `get_quote` per key; adapters with a batch endpoint
    /// override it.
    async fn get_multiquotes(
        &self,
        auth: &AuthToken,
        keys: &[QuoteKey],
    ) -> Result<Vec<QuoteResult>> {
        let mut out = Vec::with_capacity(keys.len());
        for k in keys {
            match self.get_quote(auth, k).await {
                Ok(q) => out.push(QuoteResult {
                    symbol: k.symbol.clone(),
                    exchange: k.exchange.clone(),
                    data: Some(q),
                    error: None,
                }),
                Err(e) => out.push(QuoteResult {
                    symbol: k.symbol.clone(),
                    exchange: k.exchange.clone(),
                    data: None,
                    error: Some(e.client_message()),
                }),
            }
        }
        Ok(out)
    }

    /// Quotes for the legs of one option chain, in request order, saying
    /// which legs came back without their open interest. Default:
    /// `get_multiquotes`, whose open interest the adapter vouches for. An
    /// adapter whose batch quotes carry no open interest overrides it
    /// (Fyers: its native chain, checked against the requested expiry).
    async fn get_chain_quotes(
        &self,
        auth: &AuthToken,
        req: &ChainQuoteRequest,
    ) -> Result<ChainQuotes> {
        Ok(ChainQuotes {
            quotes: self.get_multiquotes(auth, &req.keys).await?,
            oi_missing: Default::default(),
        })
    }

    /// Five-level depth (padded with zero levels).
    async fn get_market_depth(&self, auth: &AuthToken, key: &QuoteKey) -> Result<MarketDepth>;

    /// Candles for `req`, epoch seconds, oldest first, with OI.
    async fn get_history(&self, auth: &AuthToken, req: &HistoryRequest) -> Result<Vec<Candle>>;

    /// [`Self::get_history`] with the exchange's sessions at hand, for a
    /// broker whose requests have to follow them (Nubra's 1 second candles, an
    /// hour a request); the market calendar is not an adapter's to read. The
    /// history service asks this one. Default: `get_history`.
    async fn get_history_in_sessions(
        &self,
        auth: &AuthToken,
        req: &HistoryRequest,
        _session: common::history::SessionReader,
    ) -> Result<Vec<Candle>> {
        self.get_history(auth, req).await
    }

    /// Quotes, depth and candles with sizes that are fractions of a coin
    /// (`common::sizes`), where this broker has them (CoinDCX).
    fn exact_market_data(&self) -> Option<&dyn common::sizes::ExactMarketData> {
        None
    }

    /// Whether this broker's history for `req` can carry bars that start
    /// after the session close (Dhan appends one to index series after the
    /// close; web openalgo#2308). The history service then drops them
    /// against the market calendar, which an adapter cannot read. Default:
    /// no.
    fn history_trims_after_close(&self, _req: &HistoryRequest) -> bool {
        false
    }

    /// Whether this broker's intraday bars for `req` can start at or after
    /// the session close and hold trades the calendar does not show
    /// (TradeSmart's CDS bar at 15:30, BFO minutes at 15:41; web openalgo
    /// #2570). The history service then folds them into the day's last
    /// session bar against the market calendar, which an adapter cannot
    /// read, or leaves them out on a day with no session bar. Default: no.
    fn history_folds_after_close(&self, _req: &HistoryRequest) -> bool {
        false
    }

    /// Whether this broker's intraday bars for `req` sit on a clock grid
    /// the history service must move onto the exchange session's (Nuvama's
    /// 1h bars start 09:00 while NSE opens 09:15; web nuvama
    /// `_session_align`), from the market calendar an adapter cannot read.
    /// Default: no.
    fn history_on_session_grid(&self, _req: &HistoryRequest) -> bool {
        false
    }

    /// The pre-open bars among this broker's intraday bars for `req`
    /// (Flattrade's TPSeries: a flat 09:14 bar, 14:05 to 14:19 on Muhurat
    /// 2026). The history service then leaves those bars out and opens each
    /// session at the discovered price, the last pre-open close that counts
    /// for this broker, from the market calendar an adapter cannot read (web
    /// flattrade `_open_at_discovered_price`, openalgo#2482). Default:
    /// `None`, the bars are the session's own.
    fn history_pre_open(&self, _req: &HistoryRequest) -> Option<common::history::PreOpenBars> {
        None
    }

    /// Whether this broker's intraday history for `req` can hold bars on a
    /// day the exchange was closed (Shoonya: BSE on 25 Dec 2026; web
    /// openalgo#3001). The history service then leaves out those on a
    /// weekday the market calendar, which an adapter cannot read, lists as a
    /// holiday for the exchange. Default: no.
    fn history_drops_holiday_bars(&self, _req: &HistoryRequest) -> bool {
        false
    }

    /// The bar length in seconds when this broker's intraday bars for
    /// `req` can fall outside the exchange session (Nubra: the pre-open
    /// discovered price as a flat bar, an index bar a minute from 08:50,
    /// the closing session after 15:30; web nubra `keep_session_candles`,
    /// openalgo#2798). The history service then leaves out the bars that
    /// end at or before the session open or start at or after its close,
    /// and moves a bar that runs past the open onto it, from the market
    /// calendar an adapter cannot read. Unlike `history_pre_open`
    /// no bar takes the pre-open price, and a bar may be a second long.
    /// Default: `None`, the bars are the session's own.
    fn history_session_bar_seconds(&self, _req: &HistoryRequest) -> Option<i64> {
        None
    }

    // ---- GTT (optional) ----

    async fn place_gtt(&self, _auth: &AuthToken, _req: &GttRequest) -> Result<GttResponse> {
        Err(AppError::Unsupported("gtt"))
    }

    async fn modify_gtt(
        &self,
        _auth: &AuthToken,
        _trigger_id: &str,
        _req: &GttRequest,
    ) -> Result<GttResponse> {
        Err(AppError::Unsupported("gtt"))
    }

    async fn cancel_gtt(&self, _auth: &AuthToken, _trigger_id: &str) -> Result<GttResponse> {
        Err(AppError::Unsupported("gtt"))
    }

    async fn get_gtt_book(
        &self,
        _auth: &AuthToken,
        _include_history: bool,
    ) -> Result<Vec<GttOrder>> {
        Err(AppError::Unsupported("gtt"))
    }

    /// What a trader reads in place of the GTT book, answered with HTTP 501,
    /// when the broker takes GTTs but lists none (Firstock, web
    /// openalgo#3009). Default: there is a book.
    fn no_gtt_book(&self) -> Option<&'static str> {
        None
    }

    // ---- master contract ----

    /// Download and normalise the broker's instrument list.
    async fn download_master_contract(&self, auth: &AuthToken) -> Result<Vec<SymbolData>>;

    /// The master with per-row extras (crypto `contract_value`). Default:
    /// `download_master_contract` with no extras.
    async fn download_master(&self, auth: &AuthToken) -> Result<MasterContract> {
        Ok(MasterContract::new(
            self.download_master_contract(auth).await?,
        ))
    }

    /// The instrument type of stored master rows this broker carries into a
    /// new download when part of it fails (Firstock: `EQ`, among which are its
    /// indices, web `get_existing_index_rows`). For `Some`, the master contract service
    /// reads those rows from the stored table, when it holds this broker's
    /// master, and downloads through `download_master_carrying`.
    fn carries_stored(&self) -> Option<&'static str> {
        None
    }

    /// `download_master` with the stored rows `carries_stored` names.
    /// Default: they are not needed.
    async fn download_master_carrying(
        &self,
        auth: &AuthToken,
        _stored: Vec<SymbolData>,
    ) -> Result<MasterContract> {
        self.download_master(auth).await
    }

    // ---- streaming ----

    /// A streaming adapter for the market-data feed.
    fn create_feed(&self, _auth: &AuthToken) -> Result<Box<dyn BrokerFeed>> {
        Err(AppError::Unsupported("streaming"))
    }

    /// Where order updates come from: a dedicated socket, or a stream the
    /// adapter produces itself (an order-book poller it stops in
    /// `on_logout`). A broker whose market feed already carries order
    /// updates (Kite) leaves this unsupported.
    fn create_order_feed(&self, _auth: &AuthToken) -> Result<OrderFeed> {
        Err(AppError::Unsupported("order_feed"))
    }

    /// The market feed is the session's only stream, its order updates
    /// included: Flattrade allows one socket per login (web issue #1806).
    /// The runtime then reads the order book once after each (re)connect
    /// of that feed and publishes what changed while it was down, and the
    /// feed connects no more once the session's daily boundary has passed,
    /// until the next sign-in (web marketcalls/openalgo#2507, issue #2386;
    /// `broker_runtime::catch_up`). Default: no.
    fn single_session_stream(&self) -> bool {
        false
    }

    /// A separate socket for books deeper than the market feed's (Fyers 50
    /// levels, Dhan 20 and 200): one for each level above 5 it advertises.
    /// Subscriptions asking for `levels` go to it.
    fn create_depth_feed(&self, _auth: &AuthToken, _levels: u8) -> Result<Box<dyn BrokerFeed>> {
        Err(AppError::Unsupported("depth_feed"))
    }

    /// Depth levels the feeds can stream for `exchange` (what a feed client
    /// may ask for). Default: the advertised `depth_levels`.
    fn feed_depth_levels(&self, _exchange: &str) -> Vec<u8> {
        self.capabilities().depth_levels.to_vec()
    }

    /// The depths a feed client may ask for in the symbol itself
    /// ("TCS:200"), which is how the Python SDK asks for one: such a name is
    /// a subscription of its own beside the plain symbol's (web Dhan
    /// `DEPTH_SUFFIXES`, Fyers `_TBT_SUFFIX`). Default: none.
    fn symbol_depths(&self) -> &'static [u8] {
        &[]
    }

    /// Why the live feed does not stream `exchange`, when it does not: a
    /// feed subscribe on it is refused with this, for the trader, instead
    /// of reaching a topic the broker never serves (Groww streams NSE and
    /// BSE cash, F&O and indices only, web openalgo#2341). Default: every
    /// exchange streams.
    fn feed_refusal(&self, _exchange: &str) -> Option<String> {
        None
    }

    /// The step the live feed awaits before it subscribes an instrument no
    /// consumer holds yet (`common::streaming::Presubscribe`): Samco looks
    /// a cold index's streaming id up over REST, as the web does when
    /// subscribing (its REST lookup needs the session's `auth`, as
    /// `create_feed` gets it; the broker keeps no token). Default: none,
    /// every subscription streams as the master describes it.
    fn feed_presubscribe(&self, _auth: &AuthToken) -> Option<common::streaming::Presubscribe> {
        None
    }

    /// What the session hears when no consumer holds an instrument any
    /// more (`common::streaming::FeedLetGo`). Default: nothing; a feed
    /// hears of the releases its socket carries.
    fn feed_let_go(&self) -> Option<common::streaming::FeedLetGo> {
        None
    }

    /// What the session hears when the manager has placed an instrument
    /// (`common::streaming::FeedHeld`). Default: nothing.
    fn feed_held(&self) -> Option<common::streaming::FeedHeld> {
        None
    }

    /// What the broker's plan lets the live feed carry
    /// (`common::streaming::FeedRoom`): Fyers streams at most 100 symbols
    /// per user on Standard and 5,000 on Prime (openalgo#2735). Default:
    /// no plan, only the pool's room.
    fn feed_room(&self) -> Option<common::streaming::FeedRoom> {
        None
    }

    /// How many books deeper than its usual ones the market feed itself
    /// carries per connection (`common::streaming::DeepRoom`): Upstox
    /// streams 30 levels for 50 instruments a connection beside its 5-level
    /// books. Default: every level it advertises, without a limit.
    fn feed_deep_room(&self) -> Option<common::streaming::DeepRoom> {
        None
    }

    /// What the broker's plan lets its deeper-book socket carry: Fyers'
    /// 50-level socket takes 1 symbol on Standard and 5 on Prime, and a
    /// 50-level book past that is served the market feed's 5 levels
    /// (`feed::bridge::deep`). Default: no plan.
    fn depth_feed_room(&self) -> Option<common::streaming::FeedRoom> {
        None
    }

    /// An update from the broker's order socket, completed before it is
    /// published: IndMoney's stream names an order it did not see placed
    /// by its id alone, and the web looks it up in the order book (bk-b
    /// RB-11). `auth` is the session's, as `create_feed` gets it (the
    /// broker keeps no token). The relay awaits it within a deadline and
    /// holds no lock meanwhile. Default: as it came.
    async fn complete_order_update(
        &self,
        _auth: &AuthToken,
        update: common::streaming::OrderUpdate,
    ) -> common::streaming::OrderUpdate {
        update
    }
}

/// The adapters compiled into this build, sharing one symbol master.
pub struct BrokerRegistry {
    brokers: HashMap<String, Arc<dyn Broker>>,
    symbols: SymbolResolver,
    /// Why no adapter was built (BR-04: the broker HTTP client could not be
    /// configured); every sign-in reads it.
    refusal: Option<String>,
}

impl BrokerRegistry {
    /// Every production adapter, sharing a fresh symbol master; none when
    /// the broker HTTP client could not be configured (BR-04: fail closed).
    pub fn new() -> Self {
        Self::built_for(SymbolResolver::new(), common::http::shared())
    }

    /// Every adapter when there is a client to share, else none and the
    /// refusal every sign-in reads.
    pub(crate) fn built_for(symbols: SymbolResolver, client: Result<reqwest::Client>) -> Self {
        match client {
            Ok(_) => Self::with_symbols(symbols.clone(), Self::adapters(&symbols)),
            Err(e) => Self {
                brokers: HashMap::new(),
                symbols,
                refusal: Some(e.client_message()),
            },
        }
    }

    fn adapters(symbols: &SymbolResolver) -> Vec<Arc<dyn Broker>> {
        vec![
            Arc::new(angel::AngelBroker::new(symbols.clone())),
            Arc::new(zerodha::ZerodhaBroker::new(symbols.clone())),
            Arc::new(fyers::FyersBroker::new(symbols.clone())),
            Arc::new(upstox::UpstoxBroker::new(symbols.clone())),
            Arc::new(groww::GrowwBroker::new(symbols.clone())),
            Arc::new(dhan::DhanBroker::new(symbols.clone())),
            Arc::new(dhan_sandbox::broker(symbols.clone())),
            Arc::new(kotak::KotakBroker::new(symbols.clone())),
            Arc::new(fivepaisaxts::broker(symbols.clone())),
            Arc::new(jainamxts::broker(symbols.clone())),
            Arc::new(compositedge::broker(symbols.clone())),
            Arc::new(rmoney::broker(symbols.clone())),
            Arc::new(ibulls::broker(symbols.clone())),
            Arc::new(wisdom::broker(symbols.clone())),
            Arc::new(iifl::broker(symbols.clone())),
            Arc::new(iiflcapital::IiflCapitalBroker::new(symbols.clone())),
            Arc::new(shoonya::broker(symbols.clone())),
            Arc::new(flattrade::broker(symbols.clone())),
            Arc::new(tradesmart::broker(symbols.clone())),
            Arc::new(zebu::broker(symbols.clone())),
            Arc::new(firstock::FirstockBroker::new(symbols.clone())),
            Arc::new(fivepaisa::FivepaisaBroker::new(symbols.clone())),
            Arc::new(nubra::NubraBroker::new(symbols.clone())),
            Arc::new(nuvama::NuvamaBroker::new(symbols.clone())),
            Arc::new(tradejini::TradejiniBroker::new(symbols.clone())),
            Arc::new(indmoney::IndmoneyBroker::new(symbols.clone())),
            Arc::new(deltaexchange::DeltaBroker::new(symbols.clone())),
            Arc::new(coindcx::CoinDcxBroker::new(symbols.clone())),
            Arc::new(arrow::ArrowBroker::new(symbols.clone())),
            Arc::new(pocketful::PocketfulBroker::new(symbols.clone())),
            Arc::new(paytm::PaytmBroker::new(symbols.clone())),
            Arc::new(hdfcsky::HdfcSkyBroker::new(symbols.clone())),
            Arc::new(hdfcsecurities::HdfcSecuritiesBroker::new(symbols.clone())),
            Arc::new(rupeezy::RupeezyBroker::new(symbols.clone())),
            Arc::new(sahi::SahiBroker::new(symbols.clone())),
            Arc::new(samco::SamcoBroker::new(symbols.clone())),
            Arc::new(aliceblue::AliceBlueBroker::new(symbols.clone())),
            Arc::new(definedge::DefinedgeBroker::new(symbols.clone())),
            Arc::new(mstock::MstockBroker::new(symbols.clone())),
            Arc::new(motilal::MotilalBroker::new(symbols.clone())),
        ]
    }

    /// Registry with exactly these adapters (tests use a mock broker).
    pub fn with(brokers: Vec<Arc<dyn Broker>>) -> Self {
        Self::with_symbols(SymbolResolver::new(), brokers)
    }

    /// Registry whose adapters were built against `symbols`.
    pub fn with_symbols(symbols: SymbolResolver, brokers: Vec<Arc<dyn Broker>>) -> Self {
        Self {
            brokers: brokers
                .into_iter()
                .map(|b| (b.id().to_string(), b))
                .collect(),
            symbols,
            refusal: None,
        }
    }

    /// The shared symbol master (the app context holds the same handle).
    pub fn symbols(&self) -> SymbolResolver {
        self.symbols.clone()
    }

    /// IDs of the adapters compiled into this build.
    pub fn ids(&self) -> Vec<String> {
        let mut v: Vec<String> = self.brokers.keys().cloned().collect();
        v.sort();
        v
    }

    /// Get broker by ID
    pub fn get(&self, id: &str) -> Option<Arc<dyn Broker>> {
        self.brokers.get(id).cloned()
    }

    /// The adapter a sign-in uses, or what the trader reads when there is
    /// none: why no adapter could be built, else that this broker is not in
    /// this version.
    pub fn adapter(&self, id: &str) -> Result<Arc<dyn Broker>> {
        if let Some(why) = &self.refusal {
            return Err(AppError::Broker(why.clone()));
        }
        self.get(id).ok_or_else(|| {
            AppError::Validation(format!(
                concat!(
                    "Signing in to {} is not available in this version of ",
                    crate::product_name!(),
                    " yet."
                ),
                setup_guide::display_name(id)
            ))
        })
    }

    /// List all available brokers
    pub fn list(&self) -> Vec<Arc<dyn Broker>> {
        self.brokers.values().cloned().collect()
    }
}

impl Default for BrokerRegistry {
    fn default() -> Self {
        Self::new()
    }
}

/// Lowercase a broker status the way the web does for unknown values.
pub(crate) fn lower_status(s: &str) -> String {
    s.trim().to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_object_safe(_: &dyn Broker) {}

    #[test]
    fn registry_shares_one_symbol_master() {
        let reg = BrokerRegistry::new();
        assert_eq!(
            reg.ids(),
            [
                "aliceblue",
                "angel",
                "arrow",
                "coindcx",
                "compositedge",
                "definedge",
                "deltaexchange",
                "dhan",
                "dhan_sandbox",
                "firstock",
                "fivepaisa",
                "fivepaisaxts",
                "flattrade",
                "fyers",
                "groww",
                "hdfcsecurities",
                "hdfcsky",
                "ibulls",
                "iifl",
                "iiflcapital",
                "indmoney",
                "jainamxts",
                "kotak",
                "motilal",
                "mstock",
                "nubra",
                "nuvama",
                "paytm",
                "pocketful",
                "rmoney",
                "rupeezy",
                "sahi",
                "samco",
                "shoonya",
                "tradejini",
                "tradesmart",
                "upstox",
                "wisdom",
                "zebu",
                "zerodha"
            ]
        );
        let s = reg.symbols();
        s.load(vec![common::symbols::tests::row(
            "SBIN", "SBIN-EQ", "NSE", "1",
        )]);
        let z = reg.get("zerodha").unwrap();
        assert_object_safe(z.as_ref());
        assert_eq!(z.symbols().unwrap().len(), 1);
        assert_eq!(reg.get("angel").unwrap().symbols().unwrap().len(), 1);
    }

    /// BR-04: when the broker HTTP client cannot be configured no adapter is
    /// built, and a sign-in is refused with the reason, before any broker
    /// is contacted.
    #[tokio::test]
    async fn without_a_broker_client_every_sign_in_is_refused() {
        let unavailable = || Err(AppError::Broker(common::http::UNAVAILABLE.into()));
        let reg = BrokerRegistry::built_for(SymbolResolver::new(), unavailable());
        assert!(reg.ids().is_empty());
        let refused = reg.adapter("zerodha").err().map(|e| e.client_message());
        assert_eq!(refused.as_deref(), Some(common::http::UNAVAILABLE));
        let now = chrono::Utc::now();
        let t = crate::state::testing::build(
            BrokerRegistry::built_for(SymbolResolver::new(), unavailable()),
            now,
        );
        let e = crate::services::broker_auth_service::BrokerAuthService::start_oauth(
            &t.ctx, "zerodha", None,
        )
        .await
        .unwrap_err();
        assert_eq!(e.client_message(), common::http::UNAVAILABLE);
        // With a client, an unknown broker still reads as not in this version.
        let reg = BrokerRegistry::built_for(SymbolResolver::new(), common::http::shared());
        let e = reg
            .adapter("nosuchbroker")
            .err()
            .map(|e| e.client_message());
        assert!(e.is_some_and(|m| m.contains("not available in this version")));
    }
}
