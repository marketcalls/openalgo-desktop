//! Everything the runner needs from the rest of the app, behind one trait so
//! the lifecycle is tested against a fake and runs in the app over the real
//! services.
//!
//! **Where an order goes is decided once, when the run starts.** The run's
//! mode is the analyzer setting at that moment. A sandbox run's orders go to
//! the sandbox engine whatever the toggle says later; a live run's orders go
//! to the broker with `force_live`, so switching analyzer mode on while a live
//! run holds a real position cannot divert its exits into the sandbox (which
//! would report success and leave the real position with nothing managing
//! it). Otherwise a live order takes the `/api/v1/placeorder` path exactly as
//! an API client's does, Semi-Auto order mode included.

use crate::brokers::types::Proof;
use crate::db::sqlite::market_calendar::CRYPTO_EXCHANGES;
use crate::events::{Event, Mode};
use crate::quantity::Quantity;
use crate::services::core::{meta, safe_request, Reply};
use crate::services::live_owner::LiveOwner;
use crate::services::order_service::{place_in_sandbox, place_order, Route};
use crate::state::AppState;
use crate::strategy::book as strategy_book;
use crate::strategy::dispatch::{
    AppGateway, Book, BookOrder, DispatchResult, OrderGateway, OrderStatusResult, RunMode,
    NO_BROKER_SESSION,
};
use async_trait::async_trait;
use chrono::NaiveDate;
use serde_json::{json, Value};
use std::sync::Weak;

/// One bar as the runner page reads it: `time` in epoch milliseconds.
#[derive(Debug, Clone, PartialEq)]
pub struct Bar {
    pub time: i64,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub volume: f64,
    pub oi: f64,
}

impl Bar {
    pub fn json(&self) -> Value {
        json!({
            "time": self.time,
            "open": self.open,
            "high": self.high,
            "low": self.low,
            "close": self.close,
            "volume": self.volume,
            "oi": self.oi,
        })
    }
}

#[async_trait]
pub trait RunnerServices: Send + Sync {
    /// Whether analyzer (sandbox) mode is on right now, or why that cannot
    /// be read. Never a default: a run's side is decided from this.
    fn analyzer_on(&self) -> Result<bool, String>;
    /// Whether an order can be sent to this destination now.
    fn authorised(&self, mode: RunMode) -> Result<(), String>;
    /// History for one instrument, oldest first.
    async fn history(
        &self,
        symbol: &str,
        exchange: &str,
        interval: &str,
        start: NaiveDate,
        end: NaiveDate,
    ) -> Result<Vec<Bar>, String>;
    /// Place one `/api/v1/placeorder` body on the run's side. `internal` is
    /// an order the app places for the signed-in trader (the exits of a Stop
    /// they pressed), which Semi-Auto order mode does not hold for approval.
    async fn place(&self, mode: RunMode, request: &Value, internal: bool) -> DispatchResult;
    async fn cancel(&self, mode: RunMode, orderid: &str) -> DispatchResult;
    async fn order_status(&self, mode: RunMode, orderid: &str) -> OrderStatusResult;
    /// One account book from the run's side, in the service's own envelope.
    async fn book(&self, mode: RunMode, book: Book) -> Result<Value, Value>;
    /// The whole order book of the run's side, one read, as the order
    /// reconciler reads it, with the exchanges whose orders are not in it.
    async fn order_book_read(&self, mode: RunMode) -> Result<Proof<BookOrder>, String>;
    /// The holdings on the run's side, in the `/api/v1/holdings` envelope
    /// (`data.holdings`). A Stop reads it for a delivery position, which
    /// settles into holdings the next day.
    async fn holdings(&self, mode: RunMode) -> Result<Value, Value>;
    /// The master contract's lot size, exactly: a fraction on a crypto spot
    /// market.
    fn lot_size(&self, symbol: &str, exchange: &str) -> Option<f64>;
    /// The symbols a Live position book may list this contract's holding
    /// under. A spot coin is one balance whichever market it was bought in,
    /// and the book names it once: a BTCUSDT run's coins are the BTCINR row.
    fn coin_markets(&self, symbol: &str, _exchange: &str) -> Vec<String> {
        vec![symbol.to_string()]
    }
    /// The product the position book of `mode` shows a holding under that was
    /// bought as `product` (`OrderGateway::book_product`).
    fn book_product(&self, _mode: RunMode, _exchange: &str, product: &str) -> String {
        product.to_string()
    }
    /// Whether the exchange trades on this date (the market calendar).
    fn is_trading_day(&self, exchange: &str, date: NaiveDate) -> bool;
    /// The instrument record the engine reads (`/openscript/instrument`).
    fn instrument(&self, symbol: &str, exchange: &str, date: NaiveDate) -> Value;
    /// Whether the OpenAlgo user is signed in.
    fn signed_in(&self) -> bool;
    /// The broker session Live orders go through now (LOG-07): what a Live
    /// run is bound to at start, and what its every order and read is
    /// checked against (NEW-TR-01).
    fn live_owner(&self) -> Option<LiveOwner>;
    /// Tell the trader on the Health page (a run whose exits are held back).
    fn alert(&self, message: String);
    /// That alert is over: no run is held back any more.
    fn alert_cleared(&self);
    /// Tell the trader on the Health page that the order `orderid` may work
    /// on behind a refused cancel or change.
    fn change_refused(&self, orderid: &str, message: String);
    /// Tell the trader on the Health page that a deployment's scheduled
    /// start did not happen, and why.
    fn start_missed(&self, run_id: &str, message: String);
    /// The deployment has started: its missed start is over.
    fn started(&self, run_id: &str);
    /// Tell the strategy book whose this order is and what it has filled, as
    /// a run just read it. Called on the blocking pool.
    fn tell_book(&self, _order: &strategy_book::BookOrder, _filled: &strategy_book::BookFill) {}
    /// Ask the order reconciler to read the order book now (an uncertain
    /// placement was just recorded).
    fn request_reconcile(&self) {}
    /// Whether the Action Center order `pending` is approved and its request
    /// has not been answered yet.
    fn approval_on_its_way(&self, _pending: i64) -> bool {
        false
    }
    /// Why new entries must wait on this side right now (the order
    /// reconciler is repairing a gap in order facts; ARCH-01), or `None`.
    fn entry_refusal(&self, _mode: RunMode) -> Option<String> {
        None
    }
}

/// The production services, over the app context.
pub struct AppServices {
    ctx: Weak<AppState>,
    gateway: AppGateway,
}

impl AppServices {
    pub fn new(ctx: Weak<AppState>) -> Self {
        Self {
            gateway: AppGateway::new(ctx.clone()),
            ctx,
        }
    }
}

const SHUTTING_DOWN: &str = "OpenAlgo is shutting down";

fn parse_bars(body: &Value) -> Vec<Bar> {
    let n = |v: &Value, k: &str| v.get(k).and_then(Value::as_f64).unwrap_or(0.0);
    body.get("data")
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .filter_map(|r| {
                    let ts = r.get("timestamp").and_then(Value::as_i64)?;
                    Some(Bar {
                        // History candles are epoch seconds; the engine reads ms.
                        time: ts * 1000,
                        open: n(r, "open"),
                        high: n(r, "high"),
                        low: n(r, "low"),
                        close: n(r, "close"),
                        volume: n(r, "volume"),
                        oi: n(r, "oi"),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

#[async_trait]
impl RunnerServices for AppServices {
    fn analyzer_on(&self) -> Result<bool, String> {
        let ctx = self.ctx.upgrade().ok_or(SHUTTING_DOWN)?;
        crate::services::core::analyze_mode(&ctx).map_err(|r| r.message())
    }

    fn authorised(&self, mode: RunMode) -> Result<(), String> {
        self.gateway.authorised(mode)
    }

    async fn history(
        &self,
        symbol: &str,
        exchange: &str,
        interval: &str,
        start: NaiveDate,
        end: NaiveDate,
    ) -> Result<Vec<Bar>, String> {
        let ctx = self.ctx.upgrade().ok_or(SHUTTING_DOWN)?;
        let reply: Reply = crate::services::market_data_service::history(
            &ctx, symbol, exchange, interval, start, end, "api",
        )
        .await;
        if reply.is_success() {
            Ok(parse_bars(&reply.body))
        } else {
            Err(reply.message())
        }
    }

    async fn place(&self, mode: RunMode, request: &Value, internal: bool) -> DispatchResult {
        let Some(ctx) = self.ctx.upgrade() else {
            return DispatchResult::refused(SHUTTING_DOWN);
        };
        let reply = match mode {
            RunMode::Sandbox => {
                // The sandbox engine directly, never the global toggle.
                let reply = match place_in_sandbox(&ctx, request).await {
                    Ok(p) => Reply::from_ser(&p),
                    Err(e) => Reply::sandbox(&e),
                };
                let s = |k: &str| crate::services::core::s(request, k);
                ctx.bus.publish(Event::OrderPlaced {
                    meta: meta(
                        Mode::Analyze,
                        "placeorder",
                        safe_request(request),
                        &reply.body,
                    ),
                    strategy: s("strategy"),
                    symbol: s("symbol"),
                    exchange: s("exchange"),
                    action: s("action").to_ascii_uppercase(),
                    quantity: Quantity::field(request, "quantity").unwrap_or_default(),
                    pricetype: s("pricetype"),
                    product: s("product"),
                    orderid: reply
                        .body
                        .get("orderid")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                });
                reply
            }
            RunMode::Live => {
                if let Err(e) = self.gateway.authorised(mode) {
                    return DispatchResult::refused(e);
                }
                // force_live: the run decided its side when it started.
                place_order(
                    &ctx,
                    request,
                    Route {
                        force_live: true,
                        internal,
                    },
                )
                .await
            }
        };
        // Carries an uncertain placement as such, never as a refusal (LOG-08).
        DispatchResult::from_reply(&reply)
    }

    async fn cancel(&self, mode: RunMode, orderid: &str) -> DispatchResult {
        self.gateway.cancel(mode, orderid).await
    }

    async fn order_status(&self, mode: RunMode, orderid: &str) -> OrderStatusResult {
        self.gateway.order_status(mode, orderid).await
    }

    async fn book(&self, mode: RunMode, book: Book) -> Result<Value, Value> {
        self.gateway.book(mode, book).await
    }

    async fn order_book_read(&self, mode: RunMode) -> Result<Proof<BookOrder>, String> {
        self.gateway.order_book_read(mode).await
    }

    async fn holdings(&self, mode: RunMode) -> Result<Value, Value> {
        let Some(ctx) = self.ctx.upgrade() else {
            return Err(json!({"status": "error", "message": SHUTTING_DOWN}));
        };
        let reply = match mode {
            // The sandbox engine directly, never the global toggle.
            RunMode::Sandbox => match ctx.sandbox.holdings().await {
                Ok(h) => Reply::from_ser(&h),
                Err(e) => Reply::sandbox(&e),
            },
            RunMode::Live => {
                let h = match crate::services::core::broker_handle(&ctx) {
                    Ok(h) => h,
                    Err(_) => return Err(json!({"status": "error", "message": NO_BROKER_SESSION})),
                };
                match h.broker.get_holdings(&h.auth).await {
                    Ok(rows) => Reply::ok(json!({"status": "success", "data": {
                        "holdings": rows.iter()
                            .map(crate::services::account_service::holding_row)
                            .collect::<Vec<_>>(),
                    }})),
                    Err(e) => {
                        tracing::error!("Could not read the broker's holdings: {}", e);
                        Reply::error(500, e.client_message())
                    }
                }
            }
        };
        if reply.is_success() {
            Ok(reply.body)
        } else {
            Err(reply.body)
        }
    }

    fn lot_size(&self, symbol: &str, exchange: &str) -> Option<f64> {
        let ctx = self.ctx.upgrade()?;
        let master = ctx.symbols.snapshot();
        let row = master.by_symbol(exchange, symbol)?;
        Some(master.exact_lot(row)).filter(|l| *l > 0.0)
    }

    fn coin_markets(&self, symbol: &str, exchange: &str) -> Vec<String> {
        let Some(ctx) = self.ctx.upgrade() else {
            return vec![symbol.to_string()];
        };
        let master = ctx.symbols.snapshot();
        crate::trading::instrument::coin_markets(&master, symbol, exchange)
    }

    fn book_product(&self, mode: RunMode, exchange: &str, product: &str) -> String {
        self.gateway.book_product(mode, exchange, product)
    }

    fn is_trading_day(&self, exchange: &str, date: NaiveDate) -> bool {
        let Some(ctx) = self.ctx.upgrade() else {
            return false;
        };
        let cal_ex = crate::trading::instrument::calendar_exchange(exchange);
        // The timings of a day NSE is closed leave CRYPTO out, as the web's do.
        if CRYPTO_EXCHANGES.contains(&cal_ex) {
            return true;
        }
        match crate::services::market_calendar_service::timings_for(&ctx, date) {
            Ok(list) => list.iter().any(|w| w.exchange == cal_ex),
            Err(e) => {
                // A start on a closed day costs a strategy that finds no
                // market; refusing on an open day costs the session.
                tracing::error!("Could not read the trading calendar: {}", e);
                true
            }
        }
    }

    fn instrument(&self, symbol: &str, exchange: &str, date: NaiveDate) -> Value {
        match self.ctx.upgrade() {
            Some(ctx) => ctx.trading.facts.get(&ctx, symbol, exchange, date),
            None => Value::Null,
        }
    }

    fn signed_in(&self) -> bool {
        self.ctx
            .upgrade()
            .is_some_and(|c| c.signed_in_user().is_some())
    }

    fn live_owner(&self) -> Option<LiveOwner> {
        self.ctx.upgrade().and_then(|c| LiveOwner::of_session(&c))
    }

    fn alert(&self, message: String) {
        if let Some(ctx) = self.ctx.upgrade() {
            crate::services::health_service::openscript_alert(&ctx, message);
        }
    }

    fn alert_cleared(&self) {
        if let Some(ctx) = self.ctx.upgrade() {
            crate::services::health_service::openscript_alert_resolved(&ctx);
        }
    }

    fn change_refused(&self, orderid: &str, message: String) {
        if let Some(ctx) = self.ctx.upgrade() {
            crate::services::health_service::refused_change_alert(&ctx, orderid, message);
        }
    }

    fn start_missed(&self, run_id: &str, message: String) {
        if let Some(ctx) = self.ctx.upgrade() {
            crate::services::health_service::openscript_start_missed(&ctx, run_id, message);
        }
    }

    fn started(&self, run_id: &str) {
        if let Some(ctx) = self.ctx.upgrade() {
            crate::services::health_service::openscript_started(&ctx, run_id);
        }
    }

    fn tell_book(&self, order: &strategy_book::BookOrder, filled: &strategy_book::BookFill) {
        let Some(ctx) = self.ctx.upgrade() else {
            return;
        };
        if let Err(e) = ctx.strategy.book.catch_up(order, filled) {
            let id = order.orderid;
            tracing::error!("Strategy book: OpenScript order {id} could not be booked: {e}");
        }
    }

    fn request_reconcile(&self) {
        if let Some(ctx) = self.ctx.upgrade() {
            ctx.reconciler.request_pass();
        }
    }

    fn approval_on_its_way(&self, pending: i64) -> bool {
        self.ctx
            .upgrade()
            .is_some_and(|ctx| ctx.approvals_on_their_way.contains(pending))
    }

    fn entry_refusal(&self, mode: RunMode) -> Option<String> {
        use crate::services::order_reconciler::EntryGate;
        self.ctx
            .upgrade()
            .and_then(|ctx| ctx.reconciler.entry_refusal(mode))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_candles_become_millisecond_bars() {
        let bars = parse_bars(&json!({"status": "success", "data": [
            {"timestamp": 1_700_000_000, "open": 1.0, "high": 2.0, "low": 0.5, "close": 1.5, "volume": 10, "oi": 0},
            {"open": 1.0}
        ]}));
        assert_eq!(bars.len(), 1);
        assert_eq!(bars[0].time, 1_700_000_000_000);
        assert_eq!(bars[0].json()["close"], 1.5);
    }
}
