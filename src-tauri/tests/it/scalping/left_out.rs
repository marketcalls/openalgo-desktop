//! A book, or a row of one, that leaves something out is never the reason to
//! call an order not placed. The findings of the re-check of 28 December: the
//! whole app signed in to the brokers whose books do so, each answering
//! through its own adapter.

use super::closes::Page;
use super::server_stop::{holding, long};
use super::*;
use crate::broker_support::{app, fake, App, Fake};
use openalgo_desktop_lib::brokers::common::symbols::SymToken;
use openalgo_desktop_lib::brokers::groww::GrowwBroker;
use openalgo_desktop_lib::brokers::indmoney::{Endpoints, IndmoneyBroker};
use openalgo_desktop_lib::brokers::rupeezy::{RupeezyBroker, RupeezyUrls};
use openalgo_desktop_lib::brokers::tradejini::TradejiniBroker;
use openalgo_desktop_lib::brokers::types::AuthToken;
use openalgo_desktop_lib::brokers::Broker;
use openalgo_desktop_lib::scalping::service;
use openalgo_desktop_lib::services::live_owner::LiveOwner;
use openalgo_desktop_lib::strategy::dispatch::AppGateway;
use openalgo_desktop_lib::strategy::engine::FillOpts;

pub(super) const PUT: &str = "NIFTY06OCT2622000PE";
pub(super) const NO_SOCKET: &str = "ws://127.0.0.1:1";
/// Longer than an order must be missing before OpenAlgo releases it alone.
const LONG_MISSING: i64 = 660;
/// Five seconds after the order of a test was sent, 09:42 IST on 3 October.
pub(super) const TRADED_AT: &str = "2026-10-03 09:42:05";

const NO_TRADES_READ: &str = "could not read the broker's trade book";
pub(super) const NO_ORDERS_READ: &str = "could not read the broker's order book";

/// The app signed in to one broker, which answers from `f`: its orders go to
/// `place`, whose answer is the one that no route has.
pub(super) struct Desk {
    pub(super) f: Fake,
    pub(super) app: App,
    place: &'static str,
}

impl Desk {
    pub(super) fn signed_in(
        (f, place): (Fake, &'static str),
        symbols: SymbolResolver,
        broker: impl Broker + 'static,
        auth: &str,
    ) -> Self {
        let app = app(symbols, Arc::new(broker), auth);
        // Passes run by hand here.
        app.ctx.reconciler.stop();
        Self { f, app, place }
    }

    pub(super) fn contract(&self, symbol: &str) -> SymToken {
        let symbols = self.app.ctx.brokers.symbols();
        symbols.by_symbol("NFO", symbol).unwrap()
    }

    /// A Live stop at 95 for the 65 that are long.
    pub(super) async fn saves_a_stop(&self) {
        self.saves_a_stop_on("MIS").await;
    }

    pub(super) async fn saves_a_stop_on(&self, product: &str) {
        let mut stop = leg("live");
        stop.product = product.into();
        stop.owner = LiveOwner::of_session(&self.app.ctx);
        self.app.ctx.scalping.store.upsert_sl(&stop).unwrap();
        self.app.ctx.scalping.monitor.sync().await;
    }

    /// A strategy called EMA Cross runs in `mode` and is long 65 of the test
    /// contract, bought as `product`.
    pub(super) async fn a_strategy_holds(&self, mode: RunMode, product: &str) {
        let strategies = &self.app.ctx.strategy;
        let leg = json!({"id": 1, "symbol": OPT, "exchange": "NFO", "side": "both", "qty": 65,
            "qty_mode": "units", "segment": "options"});
        let settings = json!({"name": "EMA Cross", "strategy_kind": "signal", "legs": [leg],
            "universe_tab": "stocks_fno", "underlying": "NIFTY", "underlying_exchange": "NSE_INDEX",
            "strategy_type": "positional", "product": product});
        let store = &strategies.store;
        let id = store.create_strategy("trader", &settings).unwrap().0.id;
        let live = mode == RunMode::Live;
        store.set_live_enabled(id, "trader", live).unwrap();
        self.app.ctx.sqlite.set_analyze_mode(!live).unwrap();
        let strategy = store.get_strategy(id, "trader").unwrap().unwrap();
        let first = json!(1);
        let signal = strategies.handle_signal(&strategy, "long_entry", Some(&first), None, None);
        let done = signal.await;
        assert!(done.acted(), "{done:?}");
        let (run, filled) = (done.run_id.unwrap(), FillOpts::default());
        strategies
            .apply_fill(run, 1, Some(100.0), true, filled)
            .await;
    }

    /// The row's Close of 65: what the page is told.
    async fn closes(&self, action: &str) -> Value {
        let row = json!({"symbol": OPT, "exchange": "NFO", "product": "MIS",
            "action": action, "quantity": 65});
        let reply = service::close_leg(&self.app.ctx, row.as_object().unwrap()).await;
        reply.body
    }

    /// The Close is accepted.
    pub(super) async fn is_out(&self) {
        self.saves_a_stop().await;
        let said = self.closes("SELL").await;
        assert_eq!(said["status"], "success", "{said}");
        assert_eq!(self.orders(), 1, "{said}");
    }

    /// The Close is sent, and its answer is lost.
    pub(super) async fn closes_without_an_answer(&self, action: &str) {
        self.f.reply(502, "");
        let said = self.closes(action).await;
        assert_ne!(said["status"], "success", "{said}");
        assert_eq!(self.orders(), 1, "{said}");
    }

    /// `secs` of passes of the order reconciler, one every five seconds.
    pub(super) async fn passes(&self, secs: i64) {
        for _ in 0..secs / 5 {
            self.app.clock.advance(chrono::Duration::seconds(5));
            self.app.ctx.reconciler.pass().await;
            self.app.ctx.scalping.monitor.sync().await;
        }
    }

    /// Long enough for a release without the trader.
    pub(super) async fn passes_for_long(&self) {
        self.passes(30).await;
        self.app
            .clock
            .advance(chrono::Duration::seconds(LONG_MISSING));
        self.passes(10).await;
    }

    pub(super) async fn price(&self, ltp: f64) {
        self.app.clock.advance(chrono::Duration::seconds(5));
        let monitor = &self.app.ctx.scalping.monitor;
        monitor.process_tick(OPT, "NFO", ltp).await;
        monitor.wait_idle().await;
    }

    /// The orders that the broker received. HDFC Sky lists its orders, by
    /// their `type`, at the path that takes them.
    pub(super) fn orders(&self) -> usize {
        let calls = self.f.calls.lock();
        let sent = |c: &&String| c.split('?').next() == Some(self.place) && !c.contains("type=");
        calls.iter().filter(sent).count()
    }

    pub(super) fn held(&self) -> usize {
        self.app.ctx.reconciler.held_orders().len()
    }

    /// The one order on the Health page is marked as not placed.
    pub(super) async fn marks(&self) -> Result<(), String> {
        let reconciler = &self.app.ctx.reconciler;
        let held = reconciler.held_orders();
        assert_eq!(held.len(), 1, "on the Health page: {held:?}");
        let marked = reconciler.confirm_not_placed(&held[0].owner, &held[0].id);
        marked.await
    }

    /// The trader's mark is refused, and is told `words`.
    pub(super) async fn does_not_agree(&self, words: &[&str], case: &str) {
        let why = self.marks().await.expect_err(case);
        for w in words {
            assert!(why.contains(w), "{case}: {w}: {why}");
        }
        assert_eq!(self.held(), 1, "{case}: still held");
    }
}

// ------------------------------------------------------------ the brokers

const DERIVATIVES: &str = "segment=DERIVATIVE";
const COMMODITIES: &str = "segment=COMMODITY";
const IND_POSITIONS: &str = "derivative&product=intraday";

fn ind(data: &Value) -> String {
    json!({"status": "success", "data": data}).to_string()
}

/// IndMoney: 65 long, no orders and no trades. Accepts every order.
async fn at_indmoney() -> Desk {
    let f = fake().await;
    let symbols = SymbolResolver::new();
    let endpoints = Endpoints {
        api: f.base.clone(),
        token: f.base.clone(),
        prices_ws: NO_SOCKET.into(),
        orders_ws: NO_SOCKET.into(),
    };
    let broker = IndmoneyBroker::with_endpoints(symbols.clone(), endpoints);
    let d = Desk::signed_in((f, "/order"), symbols, broker, "ind-tok-123");
    let nothing = [
        "/order-book",
        "segment=EQUITY",
        DERIVATIVES,
        COMMODITIES,
        "/market/quotes",
        "product=margin",
        "product=cnc",
        "equity&product=intraday",
        "commodity&product=intraday",
    ];
    for book in nothing {
        d.f.route(book, 200, &ind(&json!([])));
    }
    let long = json!([{"security_id": d.contract(OPT).token, "exchange": "", "segment": "",
        "net_qty": 65, "average_price": "100", "realized_profit": 0}]);
    d.f.route(IND_POSITIONS, 200, &ind(&long));
    d.f.reply(200, &ind(&json!({"order_id": "DRV-1"})));
    d
}

/// IndMoney's trade row of 65: no side, no exchange, and no number but the
/// exchange's.
fn ind_trade(d: &Desk, symbol: &str) -> Value {
    json!({"fill_id": "F1", "exch_order_id": "1100000099", "quantity": 65, "price": "94",
        "trade_date": TRADED_AT, "trade_serial_no": "1",
        "scrip_code": d.contract(symbol).token})
}

/// IndMoney's order row of 65 in the test contract.
fn ind_order(d: &Desk, id: &str, side: &str) -> Value {
    json!({"id": id, "exch_order_id": "1100000099", "security_id": d.contract(OPT).token,
        "name": "NIFTY 22000 CE", "exchange": "NSE", "segment": "DERIVATIVE",
        "txn_type": side, "product": "INTRADAY", "order_type": "MARKET",
        "status": "SUCCESS", "requested_qty": 65, "traded_qty": 65,
        "traded_price": "94", "created_at": TRADED_AT})
}

const VORTEX_ORDERS: &str = "/trading/orders?";
const VORTEX_TRADES: &str = "/trading/trades";

/// Rupeezy: 65 long, no orders and no trades.
async fn at_rupeezy() -> Desk {
    let f = fake().await;
    let symbols = SymbolResolver::new();
    let broker = rupeezy(&f, symbols.clone());
    let place = (f, "/trading/orders/regular");
    let d = Desk::signed_in(place, symbols, broker, "rupeezy-token");
    d.f.route(VORTEX_ORDERS, 200, &vortex("orders", &[]));
    d.f.route(VORTEX_TRADES, 200, &vortex("trades", &[]));
    d.f.route("/data/quotes", 200, r#"{"status":"success","data":{}}"#);
    let long = json!({"status": "success", "data": {"net": [{
        "ticker": format!("NSE:{}", d.contract(OPT).brsymbol), "exchange": "NSE_FO",
        "product": "INTRADAY", "quantity": 65, "lot_size": 65, "multiplier": 1}]}});
    d.f.route("/portfolio/positions", 200, &long.to_string());
    d
}

fn rupeezy(f: &Fake, symbols: SymbolResolver) -> RupeezyBroker {
    RupeezyBroker::with_base_url(symbols, RupeezyUrls::rebased(&f.base, NO_SOCKET))
}

fn vortex(book: &str, rows: &[Value]) -> String {
    json!({"status": "success", book: rows}).to_string()
}

/// The short trade row that Vortex may send.
fn vortex_trade(order: &str, trade: &str) -> Value {
    json!({"order_id": order, "trade_no": trade, "trade_price": 94, "trade_quantity": 65,
        "traded_at": TRADED_AT})
}

pub(super) const GROWW_FNO: &str = "order/list?segment=FNO";

/// Groww: 65 long and no orders. Accepts every order.
pub(super) async fn at_groww() -> Desk {
    let f = fake().await;
    let symbols = SymbolResolver::new();
    let closed = "http://127.0.0.1:1";
    let broker =
        GrowwBroker::with_base_url(symbols.clone(), &f.base).with_feed_endpoints(closed, NO_SOCKET);
    let place = (f, "/v1/order/create");
    let d = Desk::signed_in(place, symbols, broker, "groww-token");
    let groww = |payload: Value| json!({"status": "SUCCESS", "payload": payload}).to_string();
    let none = groww(json!({"order_list": []}));
    d.f.route("order/list?segment=CASH", 200, &none);
    d.f.route(GROWW_FNO, 200, &none);
    let none = groww(json!({"positions": []}));
    d.f.route("positions/user?segment=CASH", 200, &none);
    let long = json!({"positions": [{"trading_symbol": d.contract(OPT).brsymbol,
        "segment": "FNO", "exchange": "NSE", "product": "MIS", "quantity": 65}]});
    d.f.route("positions/user?segment=FNO", 200, &groww(long));
    d.f.route("/v1/live-data", 200, &groww(json!({})));
    let placed = json!({"groww_order_id": "GMK1", "order_status": "NEW"});
    d.f.reply(200, &groww(placed));
    d
}

const JINI_ORDERS: &str = "/api/oms/orders";
const JINI_TRADES: &str = "/api/oms/trades";

/// Tradejini: 65 short, no orders and no trades.
async fn at_tradejini() -> Desk {
    let f = fake().await;
    let symbols = SymbolResolver::new();
    let broker = TradejiniBroker::with_urls(symbols.clone(), &f.base, NO_SOCKET);
    let place = (f, "/api/oms/place-order");
    let d = Desk::signed_in(place, symbols, broker, "APPKEY0123456789:access-xyz");
    d.f.route(JINI_ORDERS, 200, &jini(&[]));
    d.f.route(JINI_TRADES, 200, &jini(&[]));
    let mut short = jini_row(&d);
    short["netQty"] = json!(-65);
    d.f.route("/api/oms/positions", 200, &jini(&[short]));
    d
}

fn jini(rows: &[Value]) -> String {
    json!({"s": "ok", "d": rows}).to_string()
}

/// A Tradejini row in the test contract that does not say its side.
fn jini_row(d: &Desk) -> Value {
    let id = d.contract(OPT).brsymbol;
    json!({"sym": {"id": id, "exchange": "NFO", "symbol": OPT, "tradSymbol": OPT},
        "symId": id, "product": "intraday", "orderId": "26100300009", "type": "market",
        "status": "open", "qty": 65, "fillQty": 65, "fillPrice": 94.0, "avgPrice": 94.0,
        "time": "03-10-2026 09:42:05", "orderTime": "03-10-2026 09:42:05"})
}

// ------------------------------------------- 1: a trade that leaves its side out

/// IndMoney takes a trade's side from the order book, and the order book left
/// the order out: a Close that has filled. The trade book shows 65 traded in
/// that contract, so OpenAlgo does not agree that the Close was not placed,
/// and it says what is missing. Nothing is sold twice.
#[tokio::test]
async fn a_trade_without_its_side_is_not_marked_as_not_placed() {
    let d = at_indmoney().await;
    d.is_out().await;
    let traded = ind(&json!([ind_trade(&d, OPT)]));
    d.f.route(DERIVATIVES, 200, &traded);
    d.passes(30).await;
    d.does_not_agree(&["trade book", "bought or sold"], "IndMoney")
        .await;
    d.price(94.0).await;
    assert_eq!(d.orders(), 1, "the Close has sold them");
    d.app.ctx.shutdown().await;
}

/// The same, and the trader does nothing for longer than ten minutes, while
/// the position book is behind.
#[tokio::test]
async fn a_trade_without_its_side_does_not_release_the_order() {
    let d = at_indmoney().await;
    d.is_out().await;
    let traded = ind(&json!([ind_trade(&d, OPT)]));
    d.f.route(DERIVATIVES, 200, &traded);
    d.passes_for_long().await;
    d.price(94.0).await;
    assert_eq!((d.orders(), d.held()), (1, 1));
    d.app.ctx.shutdown().await;
}

/// The way out at IndMoney: the order of that trade shows up in the order
/// book, and it bought. The Close was not placed, and the stop protects again.
#[tokio::test]
async fn a_trade_whose_order_bought_does_not_hold_a_close() {
    let d = at_indmoney().await;
    d.is_out().await;
    let traded = ind(&json!([ind_trade(&d, OPT)]));
    d.f.route(DERIVATIVES, 200, &traded);
    d.passes(30).await;
    d.does_not_agree(&["trade book"], "no side yet").await;
    let bought = ind(&json!([ind_order(&d, "DRV-7", "BUY")]));
    d.f.route("/order-book", 200, &bought);
    assert_eq!(d.marks().await, Ok(()));
    d.price(94.0).await;
    assert_eq!(d.orders(), 2, "the stop protects again");
    d.app.ctx.shutdown().await;
}

/// A trade in another contract is no reason to hold the order, neither for
/// the trader nor for OpenAlgo alone.
#[tokio::test]
async fn a_trade_in_another_contract_does_not_hold_a_close() {
    for alone in [false, true] {
        let d = at_indmoney().await;
        d.is_out().await;
        let traded = ind(&json!([ind_trade(&d, PUT)]));
        d.f.route(DERIVATIVES, 200, &traded);
        if alone {
            d.passes_for_long().await;
        } else {
            d.passes(30).await;
            assert_eq!(d.marks().await, Ok(()));
        }
        assert_eq!(d.held(), 0, "alone: {alone}");
        d.price(94.0).await;
        assert_eq!(d.orders(), 2, "alone: {alone}: the stop protects again");
        d.app.ctx.shutdown().await;
    }
}

/// Vortex sent the short row of a trade whose order had no answer: no
/// contract and no side, only a number that nobody knows.
#[tokio::test]
async fn a_short_trade_row_holds_an_order_without_an_answer() {
    for alone in [false, true] {
        let d = at_rupeezy().await;
        d.closes_without_an_answer("SELL").await;
        let traded = vortex("trades", &[vortex_trade("NXAAE00009", "T1")]);
        d.f.route(VORTEX_TRADES, 200, &traded);
        if alone {
            d.passes_for_long().await;
            assert_eq!(d.held(), 1, "released without the trader");
        } else {
            d.passes(30).await;
            d.does_not_agree(&["trade book", "contract"], "Rupeezy")
                .await;
        }
        d.app.ctx.shutdown().await;
    }
}

/// Tradejini's rows read as sells when they do not say their side, in the
/// trade book and in the order book: a Buy without an answer may be one.
#[tokio::test]
async fn a_row_without_its_side_is_not_taken_for_a_sell() {
    for (book, words) in [
        (JINI_TRADES, "trade book shows"),
        (JINI_ORDERS, "order book shows"),
    ] {
        let d = at_tradejini().await;
        d.closes_without_an_answer("BUY").await;
        d.f.route(book, 200, &jini(&[jini_row(&d)]));
        d.passes(30).await;
        d.does_not_agree(&[words], book).await;
        // The other direction: it says that it sold.
        let mut sold = jini_row(&d);
        sold["side"] = json!("sell");
        d.f.route(book, 200, &jini(&[sold]));
        assert_eq!(d.marks().await, Ok(()), "{book}");
        d.app.ctx.shutdown().await;
    }
}

/// An order row that leaves out what tells one order from another may be the
/// one without an answer.
#[tokio::test]
async fn an_order_row_that_leaves_something_out_may_be_the_order() {
    for left_out in ["txn_type", "id", "requested_qty", "security_id"] {
        let d = at_indmoney().await;
        d.closes_without_an_answer("SELL").await;
        let mut row = ind_order(&d, "DRV-9", "SELL");
        row.as_object_mut().unwrap().remove(left_out);
        d.f.route("/order-book", 200, &ind(&json!([row])));
        d.passes(30).await;
        d.does_not_agree(&["order book shows"], left_out).await;
        d.app.ctx.shutdown().await;
    }
}

/// A trade, or an order, in a contract that OpenAlgo's contract list does not
/// have may be the one without an answer. It says its contract in the broker's
/// app, so the trader is told what OpenAlgo lacks, not that the row leaves it
/// out, or that it matches.
#[tokio::test]
async fn a_row_in_a_contract_that_openalgo_does_not_know_is_told_as_one() {
    const UNKNOWN: &str = "in a contract that OpenAlgo does not know";
    let d = at_indmoney().await;
    d.closes_without_an_answer("SELL").await;
    d.passes(30).await;
    let mut trade = ind_trade(&d, OPT);
    trade["scrip_code"] = json!("999999");
    d.f.route(DERIVATIVES, 200, &ind(&json!([trade])));
    d.does_not_agree(&["trade book shows", UNKNOWN], "a trade")
        .await;
    let mut order = ind_order(&d, "DRV-9", "SELL");
    order["security_id"] = json!("999999");
    d.f.route("/order-book", 200, &ind(&json!([order])));
    d.does_not_agree(&["order book shows", UNKNOWN], "an order")
        .await;
    d.app.ctx.shutdown().await;
}

// ------------------------------------------- 2: a part that was not read

/// IndMoney's trade book is read in three parts, and the part for derivatives
/// is refused. That is not a trade book without the order's fill: the trader
/// is told to try again, and nothing is released alone. Once it is read, and
/// shows nothing, the trader's word stands.
#[tokio::test]
async fn a_trade_book_without_its_derivatives_was_not_read() {
    let d = at_indmoney().await;
    d.is_out().await;
    d.f.route(DERIVATIVES, 500, "");
    d.passes(30).await;
    let again = [NO_TRADES_READ, "Nothing was changed", "Try again"];
    d.does_not_agree(&again, "IndMoney").await;
    d.passes_for_long().await;
    assert_eq!(d.held(), 1, "released without the trader");
    d.price(94.0).await;
    assert_eq!(d.orders(), 1, "nothing is sold twice");
    d.f.route(DERIVATIVES, 200, &ind(&json!([])));
    assert_eq!(d.marks().await, Ok(()));
    d.price(93.0).await;
    assert_eq!(d.orders(), 2, "the stop protects again");
    d.app.ctx.shutdown().await;
}

/// The part for commodities says nothing of an option: an account without
/// them can settle its orders all the same.
#[tokio::test]
async fn an_unread_part_of_another_exchange_holds_nothing() {
    let d = at_indmoney().await;
    d.is_out().await;
    d.f.route(COMMODITIES, 500, "");
    d.passes(30).await;
    assert_eq!(d.marks().await, Ok(()));
    d.app.ctx.shutdown().await;
}

/// Groww's order book is read in two parts, and leaves out the F&O orders
/// when that part is refused: a working Close is not in it. The trade book is
/// read by the orders of that book, so it says nothing either.
#[tokio::test]
async fn an_order_book_without_its_derivatives_was_not_read() {
    let d = at_groww().await;
    d.is_out().await;
    let refused = r#"{"status":"FAILURE","error":{"code":"GA000","message":"Internal error"}}"#;
    d.f.route(GROWW_FNO, 200, refused);
    d.passes(30).await;
    let again = [NO_ORDERS_READ, "Nothing was changed", "Try again"];
    d.does_not_agree(&again, "Groww").await;
    d.passes_for_long().await;
    assert_eq!(d.held(), 1, "released without the trader");
    d.price(94.0).await;
    assert_eq!(d.orders(), 1, "nothing is sold twice");
    let none = r#"{"status":"SUCCESS","payload":{"order_list":[]}}"#;
    d.f.route(GROWW_FNO, 200, none);
    assert_eq!(d.marks().await, Ok(()));
    d.app.ctx.shutdown().await;
}

/// IndMoney's position book is read in parts too. Without its derivatives it
/// does not say that nothing is held.
#[tokio::test]
async fn a_position_book_without_its_derivatives_does_not_say_flat() {
    let d = at_indmoney().await;
    d.f.route(IND_POSITIONS, 500, "");
    let said = d.closes("SELL").await;
    let why = said["message"].as_str().unwrap_or_default();
    assert!(why.contains("did not return a readable position"), "{said}");
    assert_eq!(d.orders(), 0);
    d.app.ctx.shutdown().await;
}

// ------------------------------------------- 3: short rows under own numbers

/// The order book cannot be read, a Close and a Buy of 65 were accepted and
/// both have filled, so the position is where it was. Vortex names both by
/// their own numbers and leaves out the rest: they are over, and the 65 that
/// are held can be sold.
#[tokio::test]
async fn short_rows_under_their_own_numbers_settle_both_sides() {
    let f = fake().await;
    f.route(VORTEX_ORDERS, 500, "");
    let rows = [vortex_trade("MOCK-1", "T1"), vortex_trade("MOCK-2", "T2")];
    f.route(VORTEX_TRADES, 200, &vortex("trades", &rows));
    let vortex = rupeezy(&f, SymbolResolver::new());
    let auth = AuthToken::new("rupeezy-token");
    let rows = vortex.get_trade_book(&auth).await.unwrap();
    assert!(rows
        .iter()
        .all(|t| t.side.is_empty() && t.symbol.is_empty()));
    let p: Page = holding(65).await;
    p.lists(&[OPT], "live");
    p.sells_by("Close", 65).await;
    p.order("BUY", 65).await;
    *p.h.mock.trade_book.lock() = Some(Ok(rows));
    p.blind_for(90).await;
    assert!(p.states().is_empty(), "{:?}", p.states());
    assert_eq!(p.stop(), long(95.0));
    assert_eq!(p.sells_now("the stop").await, 65);
}

// ------------------------------------------- what the page and the API show

/// The trade book and the order book that the pages and the API list keep
/// what the web shows: IndMoney's exchange number, the venue it takes from
/// the scrip code, an empty side, and the two parts that were read.
#[tokio::test]
async fn the_books_that_are_shown_stay_as_they_are() {
    let d = at_indmoney().await;
    d.f.route(COMMODITIES, 500, "");
    let traded = ind(&json!([ind_trade(&d, OPT)]));
    d.f.route(DERIVATIVES, 200, &traded);
    let gateway = AppGateway::new(Arc::downgrade(&d.app.ctx));
    let shown = gateway.book(RunMode::Live, Book::Trades).await.unwrap();
    let row = json!({"symbol": OPT, "exchange": "NFO", "product": "NRML", "action": "",
        "quantity": 65, "average_price": 94.0, "trade_value": 6110.0,
        "orderid": "1100000099", "tradeid": "F1", "timestamp": TRADED_AT});
    assert_eq!(shown, json!({"status": "success", "data": [row]}));
    let mut order = ind_order(&d, "DRV-9", "SELL");
    order.as_object_mut().unwrap().remove("security_id");
    d.f.route("/order-book", 200, &ind(&json!([order])));
    let shown = gateway.book(RunMode::Live, Book::Orders).await.unwrap();
    let row = &shown["data"]["orders"][0];
    assert_eq!(row["symbol"], "NIFTY 22000 CE", "{shown}");
    d.app.ctx.shutdown().await;
}
