//! A broker with one product for F&O: Motilal Oswal takes MIS and NRML alike
//! as NORMAL, carries both to the next day and shows both as NRML. Its own
//! mapping, through the whole app: an MIS order is refused before anything is
//! sent, a stop that an earlier version left on MIS is told of, and a Close, a
//! strategy's order and a run's Stop that name MIS find the one position that
//! is there, and close it once.

use super::left_out::{Desk, NO_SOCKET};
use super::strategy_shares::{a_workflow_bought, reports, shares_in};
use super::unsaid::numbers;
use super::*;
use crate::api_v1_support::session_time;
use crate::broker_support::fake;
use openalgo_desktop_lib::brokers::common::mapping::{Exchange, Product};
use openalgo_desktop_lib::brokers::motilal::MotilalBroker;
use openalgo_desktop_lib::scalping::service;
use openalgo_desktop_lib::services::account_service;
use openalgo_desktop_lib::services::live_owner::LiveOwner;
use openalgo_desktop_lib::services::order_reconciler::{
    Absence, AbsenceTracker, Found, Unconfirmed,
};
use openalgo_desktop_lib::services::running_positions::running_positions;
use openalgo_desktop_lib::services::ui_order_service::close_position;
use openalgo_desktop_lib::strategy::book::{BookOrder as Order, StrategyBook};
use openalgo_desktop_lib::strategy::dispatch::AppGateway;
use openalgo_desktop_lib::trading::runner::books::{self, Listed, OwnBook};
use openalgo_desktop_lib::trading::runner::services::AppServices;
use openalgo_desktop_lib::trading::runner::store::Holding;

const PLACE: &str = "/rest/trans/v2/placeorder";
const POSITIONS: &str = "/getposition";
const ORDERS: &str = "/getorderbook";
/// Motilal's order number in these tests.
const ID: &str = "1300000000000777";
/// Side, lots and product type of an order as Motilal got it.
type Sent = (String, i64, String);
const NOTHING: [Sent; 0] = [];
const NO_STOPS: [&str; 0] = [];

fn answer(data: &Value) -> String {
    json!({"status": "SUCCESS", "message": "", "errorcode": "", "data": data}).to_string()
}

/// The test contract in a row of Motilal's.
fn row(d: &Desk) -> Value {
    let token: i64 = d.contract(OPT).token.parse().unwrap();
    json!({"exchange": "NSEFO", "symboltoken": token, "symbol": "NIFTY"})
}

/// The row of a position of `quantity` in the test contract.
fn held(d: &Desk, quantity: i64) -> Value {
    let mut held = row(d);
    held["productname"] = json!("NORMAL");
    held["buyquantity"] = json!(65);
    held["sellquantity"] = json!(65 - quantity);
    held["buyamount"] = json!(6500.0);
    held
}

/// `quantity` of the test contract in Motilal's position book.
fn holds(d: &Desk, quantity: i64) {
    d.f.route(POSITIONS, 200, &answer(&json!([held(d, quantity)])));
}

/// The order `ID` of 65 in Motilal's order book.
fn shows(d: &Desk, side: &str, status: &str) {
    let mut order = row(d);
    let filled = if status == "Traded" { 65 } else { 0 };
    let more = json!({"buyorsell": side, "ordertype": "Market", "producttype": "NORMAL",
        "orderqty": 65, "qtytradedtoday": filled, "totalqtyremaining": 65 - filled,
        "averageprice": 94.0, "orderstatus": status, "uniqueorderid": ID,
        "entrydatetime": "03-Oct-2026 09:42:05", "lastmodifiedtime": "0"});
    let fields = more.as_object().unwrap().clone();
    order.as_object_mut().unwrap().extend(fields);
    d.f.route(ORDERS, 200, &answer(&json!([order])));
}

/// Motilal Oswal: 65 of the test contract, no orders and no trades. Accepts
/// every order.
async fn at_motilal() -> Desk {
    let f = fake().await;
    let symbols = SymbolResolver::new();
    let broker = MotilalBroker::with_urls(symbols.clone(), &f.base, NO_SOCKET, NO_SOCKET);
    let auth = "AT1:::ACC1:::<USER_ID>:::KEY1:::SEC1";
    let d = Desk::signed_in((f, PLACE), symbols, broker, auth);
    numbers(&d);
    for book in [ORDERS, "/gettradebook", "/getdpholding"] {
        d.f.route(book, 200, &answer(&json!([])));
    }
    d.f.route("/getltpdata", 200, &answer(&json!({"ltp": 9400})));
    let placed = json!({"status": "SUCCESS", "message": "Order placed", "errorcode": "",
        "uniqueorderid": ID});
    d.f.route(PLACE, 200, &placed.to_string());
    holds(&d, 65);
    d
}

/// The orders that Motilal got.
fn sent(d: &Desk) -> Vec<Sent> {
    let word = |b: &Value, key: &str| b[key].as_str().unwrap_or_default().to_string();
    let bodies = d.f.bodies_to(PLACE);
    let each = bodies.iter().map(|b| {
        let lots = b["quantityinlot"].as_i64().unwrap_or_default();
        (word(b, "buyorsell"), lots, word(b, "producttype"))
    });
    each.collect()
}

fn one_exit() -> Vec<Sent> {
    vec![("SELL".into(), 1, "NORMAL".into())]
}

/// Motilal has filled the exit and shows the position flat: the stop goes,
/// and nothing is sent any more.
async fn the_stop_goes_once_flat(d: &Desk, case: &str) {
    shows(d, "SELL", "Traded");
    holds(d, 0);
    d.passes(30).await;
    d.price(94.0).await;
    d.passes(30).await;
    let stops = d.app.ctx.scalping.store.active_sl(Some("live")).unwrap();
    assert!(stops.is_empty(), "{case}: {stops:?}");
    assert_eq!(sent(d), one_exit(), "{case}: sold once");
}

/// The page's products of its stops and of its scalping list.
fn listed(d: &Desk) -> (Vec<Value>, Vec<Value>) {
    let products = |body: Value| {
        let rows = body["data"].as_array().unwrap().iter();
        rows.map(|r| r["product"].clone()).collect()
    };
    (
        products(service::get_sl(&d.app.ctx).body),
        products(service::tracked(&d.app.ctx).body),
    )
}

/// What the Health page lists of the scalping stops.
fn alerts(d: &Desk) -> Vec<String> {
    let conn = d.app.ctx.logs.conn().unwrap();
    let sql = "SELECT message FROM health_alerts WHERE alert_type LIKE 'scalping_protection%'";
    let mut st = conn.prepare(sql).unwrap();
    let rows = st.query_map([], |r| r.get(0)).unwrap();
    rows.map(Result::unwrap).collect()
}

async fn hears(d: &Desk, words: &[&str]) -> bool {
    let told = |a: &String| words.iter().all(|w| a.contains(w));
    within(Duration::from_secs(10), || alerts(d).iter().any(told)).await
}

async fn buys(d: &Desk, (symbol, exchange, quantity): (&str, &str, i64), product: &str) -> Value {
    let order = json!({"symbol": symbol, "exchange": exchange, "product": product,
        "action": "BUY", "quantity": quantity, "ltp": 100.0,
        "predefined": {"sl": {"value": 5, "unit": "PTS"}, "price": 100.0}});
    let reply = service::place(&d.app.ctx, order.as_object().unwrap()).await;
    reply.body
}

// ------------------------------------------------- the scalping terminal

/// MIS would be a stop on a position that Motilal shows as another product
/// and carries to the next day. The order is refused, on every exchange of
/// the terminal, and nothing is sent, listed or saved.
#[tokio::test]
async fn an_intraday_order_is_refused_before_anything_is_sent() {
    let d = at_motilal().await;
    let symbols = d.app.ctx.brokers.symbols().snapshot();
    let crude = symbols.rows().iter().find(|r| r.exchange == "MCX").unwrap();
    for contract in [
        (OPT, "NFO", 65),
        (&*crude.symbol, "MCX", i64::from(crude.lot_size)),
    ] {
        let said = buys(&d, contract, "MIS").await;
        assert_eq!(said["status"], "error", "{said}");
        assert_eq!(said["unannounced"], true, "the page has to show it: {said}");
        let why = said["message"].as_str().unwrap();
        for word in ["Motilal Oswal", "NRML", "Nothing was sent"] {
            assert!(why.contains(word), "{word}: {why}");
        }
    }
    assert_eq!(sent(&d), NOTHING);
    assert_eq!(listed(&d), (vec![], vec![]));
    let said = buys(&d, (OPT, "NFO", 65), "NRML").await;
    assert_eq!(said["status"], "success", "{said}");
    assert_eq!(sent(&d), [("BUY".into(), 1, "NORMAL".into())]);
    assert_eq!(listed(&d).1, ["NRML"]);
    d.app.ctx.shutdown().await;
}

/// The sandbox keeps MIS and NRML apart whichever broker is signed in, so
/// analyzer mode takes both.
#[tokio::test]
async fn analyzer_mode_still_takes_an_intraday_order() {
    let d = at_motilal().await;
    d.app.ctx.sqlite.set_analyze_mode(true).unwrap();
    let said = buys(&d, (OPT, "NFO", 65), "MIS").await;
    assert_eq!(said["status"], "success", "{said}");
    assert_eq!(sent(&d), NOTHING);
    assert_eq!(listed(&d).1, ["MIS"]);
    d.app.ctx.shutdown().await;
}

/// A stop that an earlier version saved under MIS never found its position,
/// which may be closed since. It does not come to life with an update and sell
/// what is held now: it goes, and the trader is told, with its price, to set
/// it again. The position is on the page then, under NRML.
#[tokio::test]
async fn an_old_stop_on_mis_is_removed_and_told_of() {
    let d = at_motilal().await;
    let store = &d.app.ctx.scalping.store;
    store.track(OPT, "NFO", "MIS", "live").unwrap();
    d.saves_a_stop_on("MIS").await;
    let words = [
        OPT,
        "Motilal Oswal",
        "MIS (stop-loss 95)",
        "removed",
        "NRML",
    ];
    assert!(hears(&d, &words).await, "{:?}", alerts(&d));
    assert_eq!(listed(&d), (vec![], vec![json!("NRML")]));
    d.price(94.0).await;
    assert_eq!(sent(&d), NOTHING);
    // The one that is set again works.
    d.saves_a_stop_on("NRML").await;
    d.price(94.0).await;
    d.price(93.0).await;
    assert_eq!(sent(&d), one_exit());
    the_stop_goes_once_flat(&d, "set again").await;
    d.app.ctx.shutdown().await;
}

/// The page saves the stop of a short with a target alone as the largest whole
/// number. The trader is told of the target, and of no stop at that price.
#[tokio::test]
async fn an_old_target_on_mis_is_told_of_as_a_target() {
    let d = at_motilal().await;
    let mut short = leg("live");
    short.side = Some("SELL".into());
    short.initial_sl = Some(9_007_199_254_740_991.0);
    short.target = Some(80.0);
    short.owner = LiveOwner::of_session(&d.app.ctx);
    d.app.ctx.scalping.store.upsert_sl(&short).unwrap();
    d.app.ctx.scalping.monitor.sync().await;
    let words = ["Scalping target for", OPT, "MIS (target 80)", "removed"];
    assert!(hears(&d, &words).await, "{:?}", alerts(&d));
    assert_eq!(listed(&d).0, NO_STOPS);
    d.app.ctx.shutdown().await;
}

/// The position has a stop on NRML as well: that one stays, and it sells the
/// position once.
#[tokio::test]
async fn an_old_stop_on_mis_leaves_the_one_on_nrml() {
    let d = at_motilal().await;
    d.saves_a_stop_on("NRML").await;
    d.saves_a_stop_on("MIS").await;
    assert_eq!(listed(&d).0, ["NRML"], "one position has one stop");
    d.price(94.0).await;
    d.price(93.0).await;
    assert_eq!(sent(&d), one_exit());
    the_stop_goes_once_flat(&d, "two stops").await;
    d.app.ctx.shutdown().await;
}

/// A stop of another account, one that does not say whose it is, or one of
/// the sandbox is not this session's to remove.
#[tokio::test]
async fn a_stop_of_another_session_stays() {
    let d = at_motilal().await;
    let mut other = leg("live");
    other.owner = Some(LiveOwner::new("zerodha", "ZZ9999"));
    let store = &d.app.ctx.scalping.store;
    let mut unsaid = leg("live");
    unsaid.symbol = "NIFTY06OCT2622100CE".into();
    unsaid.owner = None;
    store.upsert_sl(&other).unwrap();
    store.upsert_sl(&unsaid).unwrap();
    store.upsert_sl(&leg("analyze")).unwrap();
    d.app.ctx.scalping.monitor.sync().await;
    let stops = store.active_sl(None).unwrap();
    let products: Vec<&str> = stops.iter().map(|s| &*s.product).collect();
    assert_eq!(products, ["MIS", "MIS", "MIS"]);
    d.price(94.0).await;
    assert_eq!(sent(&d), NOTHING);
    d.app.ctx.shutdown().await;
}

/// The Close of a page that still names MIS, and the one of the row, which is
/// NRML, are one Close with the stop: the position is sold once.
#[tokio::test]
async fn a_close_under_either_product_and_the_stop_sell_once() {
    for product in ["MIS", "NRML"] {
        let d = at_motilal().await;
        d.saves_a_stop_on("NRML").await;
        let close = json!({"symbol": OPT, "exchange": "NFO", "product": product,
            "action": "SELL", "quantity": 65});
        let said = service::close_leg(&d.app.ctx, close.as_object().unwrap()).await;
        assert!(said.is_success(), "{product}: {}", said.body);
        d.price(94.0).await;
        assert_eq!(sent(&d), one_exit(), "{product}");
        the_stop_goes_once_flat(&d, product).await;
        d.app.ctx.shutdown().await;
    }
}

/// Close All with the contract on the list under both products closes the one
/// position once.
#[tokio::test]
async fn close_all_closes_the_one_position_once() {
    let d = at_motilal().await;
    let store = &d.app.ctx.scalping.store;
    store.track(OPT, "NFO", "MIS", "live").unwrap();
    store.track(OPT, "NFO", "NRML", "live").unwrap();
    assert_eq!(listed(&d).1, ["NRML"], "listed once");
    let said = service::close_all(&d.app.ctx, &serde_json::Map::new()).await;
    assert_eq!(said.body["message"], "Closed 1 scalping position(s)");
    assert_eq!(said.body["results"].as_array().unwrap().len(), 1);
    assert_eq!(sent(&d), one_exit());
    d.app.ctx.shutdown().await;
}

/// A page that is still open since the update saves and removes the stop it
/// shows under MIS: it is the position's.
#[tokio::test]
async fn a_stop_saved_and_removed_under_mis_is_the_positions() {
    let d = at_motilal().await;
    let stop = json!({"symbol": OPT, "exchange": "NFO", "product": "MIS", "side": "BUY",
        "entry_price": 100, "quantity": 65, "initial_sl": 95, "is_active": true});
    let said = service::upsert_sl(&d.app.ctx, stop.as_object().unwrap());
    assert_eq!(said.body["data"]["product"], "NRML", "{}", said.body);
    let said = service::delete_sl(&d.app.ctx, stop.as_object().unwrap());
    assert_eq!(said.body["deleted"], true, "{}", said.body);
    assert_eq!(listed(&d).0, Vec::<Value>::new());
    d.app.ctx.shutdown().await;
}

// ------------------------------------------------- what the strategies hold

/// What the strategies hold in Live by the strategy book: product, quantity.
fn shares(d: &Desk) -> Vec<(String, f64)> {
    let book = &d.app.ctx.strategy.book;
    let (legs, _) = book.counted_legs(RunMode::Live, None).unwrap();
    let held = legs.into_iter().filter(|leg| leg.quantity != 0.0);
    held.map(|leg| (leg.product, leg.quantity)).collect()
}

/// The order `ID` closes the position: the stop's, or the one of Close on the
/// Positions page. Motilal has filled it.
async fn is_closed(d: &Desk, by_the_stop: bool) {
    if by_the_stop {
        d.saves_a_stop_on("NRML").await;
        d.price(94.0).await;
    } else {
        let said = close_position(&d.app.ctx, OPT, "NFO", "NRML", None).await;
        assert!(said.is_success(), "{}", said.body);
    }
    assert_eq!(sent(d), one_exit());
    reports(&d.app.ctx.strategy.book, ID, "SELL", 65);
}

/// A workflow bought 65 as MIS: it has the NRML position of the page, and
/// whoever closes that ends the workflow's share, which would sell it a second
/// time.
#[tokio::test]
async fn a_close_ends_what_a_workflow_bought_as_mis() {
    for by_the_stop in [true, false] {
        let d = at_motilal().await;
        let book = &d.app.ctx.strategy.book;
        a_workflow_bought(book, (OPT, "MIS"), 65);
        assert_eq!(shares(&d), [("NRML".to_string(), 65.0)]);
        is_closed(&d, by_the_stop).await;
        shares_in(book, RunMode::Live, &[]).await;
        d.app.ctx.shutdown().await;
    }
}

/// Motilal carries the position to the next day, and the workflow holds it
/// then too: its exit runs while something is open.
#[tokio::test]
async fn what_a_workflow_bought_as_mis_is_held_the_next_day() {
    let d = at_motilal().await;
    a_workflow_bought(&d.app.ctx.strategy.book, (OPT, "MIS"), 65);
    d.app.clock.advance(chrono::Duration::days(1));
    assert_eq!(shares(&d), [("NRML".to_string(), 65.0)]);
    d.app.ctx.shutdown().await;
}

/// The app was updated during the day: the version before kept the share under
/// MIS. A close ends it, and the workflow's own exit does, without leaving a
/// short position that nobody has.
#[tokio::test]
async fn a_share_from_before_the_update_ends_with_its_position() {
    for by_a_close in [true, false] {
        let d = at_motilal().await;
        let ctx = &d.app.ctx;
        let before = StrategyBook::new(ctx.sqlite.clone(), d.app.clock.clone(), (3, 0));
        a_workflow_bought(&before, (OPT, "MIS"), 65);
        assert_eq!(shares(&d), [("MIS".to_string(), 65.0)]);
        let book = &ctx.strategy.book;
        if by_a_close {
            is_closed(&d, false).await;
        } else {
            let exit = Order {
                orderid: "W2",
                mode: RunMode::Live,
                user_id: "trader",
                strategy: "RSI",
                symbol: OPT,
                exchange: "NFO",
                product: "MIS",
            };
            book.record_order(&exit).unwrap();
            reports(book, "W2", "SELL", 65);
        }
        shares_in(book, RunMode::Live, &[]).await;
        d.app.ctx.shutdown().await;
    }
}

/// Before a Close the page asks what the running strategies hold: one that
/// bought as MIS is named for the NRML position, and the page is told on which
/// exchanges a close of MIS is a close of that. The sandbox has both products.
#[tokio::test]
async fn a_running_strategy_is_named_for_the_one_position() {
    let all = json!(["NFO", "BFO", "MCX", "CDS"]);
    for (mode, product, nrml_only) in [
        (RunMode::Live, "NRML", all),
        (RunMode::Sandbox, "MIS", json!([])),
    ] {
        let d = at_motilal().await;
        d.a_strategy_holds(mode, "MIS").await;
        let answer = running_positions(&d.app.ctx, mode).await.body;
        assert_eq!(answer["held"][0]["product"], product, "{answer}");
        assert_eq!(answer["nrml_only"], nrml_only, "{answer}");
        d.app.ctx.shutdown().await;
    }
}

// ------------------------------- the last check before an order is released

/// What a strategy recorded of a buy of 65 as MIS, sent while the position was
/// flat, whose answer was lost.
fn entry() -> Unconfirmed<'static> {
    Unconfirmed {
        symbol: OPT,
        exchange: "NFO",
        action: "BUY",
        quantity: 65,
        product: Some("MIS"),
        placed_at: Some(session_time()),
        net_before: Some(0),
        ..Default::default()
    }
}

/// A read of Motilal's books `secs` after the entry.
async fn read(d: &Desk, secs: i64) -> BookSnapshot {
    let gateway: Arc<dyn OrderGateway> = Arc::new(AppGateway::new(Arc::downgrade(&d.app.ctx)));
    let rows = gateway.order_book_read(RunMode::Live).await.unwrap().rows;
    let at = session_time() + chrono::Duration::seconds(secs);
    BookSnapshot::new(rows, at).with_source(gateway, RunMode::Live)
}

/// The entry is in neither book for longer than ten minutes. It is released
/// only while the position is flat, whatever word the position has.
#[tokio::test]
async fn an_intraday_entry_whose_position_is_shown_is_not_released() {
    let d = at_motilal().await;
    for (held, want) in [
        (65, Absence::Hold { alert: false }),
        (0, Absence::NotPlaced),
    ] {
        holds(&d, held);
        let tracker = AbsenceTracker::new();
        let mut last = Absence::Wait;
        for secs in [5, 15, 25, 35, 700, 710] {
            let book = read(&d, secs).await;
            last = tracker
                .judge("e", "1", RunMode::Live, &book, &entry())
                .await;
        }
        assert_eq!(last, want, "{held} held");
    }
    d.app.ctx.shutdown().await;
}

/// The entry is in the order book, as NRML: it is found there.
#[tokio::test]
async fn an_intraday_entry_is_found_in_the_order_book() {
    let d = at_motilal().await;
    shows(&d, "BUY", "Confirm");
    let book = read(&d, 5).await;
    let nobodys = |_: &str| false;
    match book.find(&entry(), &nobodys) {
        Found::Order(order) => assert_eq!(order.order_id, ID),
        other => panic!("not found: {other:?}"),
    }
    d.app.ctx.shutdown().await;
}

// --------------------------------- OpenScript, smart orders, openposition

/// The Stop of an OpenScript run, which sends MIS when none was saved, finds
/// what the run holds, and may close it.
#[tokio::test]
async fn the_stop_of_a_run_finds_its_intraday_position() {
    let d = at_motilal().await;
    let services = AppServices::new(Arc::downgrade(&d.app.ctx));
    let held = |product: &str| Holding {
        symbol: OPT.into(),
        exchange: "NFO".into(),
        product: product.into(),
        quantity: 65,
        average_price: Some(100.0),
        realized: 0.0,
    };
    let shown = AppGateway::new(Arc::downgrade(&d.app.ctx));
    let shown = shown.book(RunMode::Live, Book::Positions).await.unwrap();
    let mis = Listed::of(&services, RunMode::Live, &held("MIS"));
    assert_eq!(books::destination_net(&shown, None, &mis), Some(65));
    let nrml = Listed::of(&services, RunMode::Live, &held("NRML"));
    assert_eq!(mis, nrml, "one position, so one exit");
    let sandbox = Listed::of(&services, RunMode::Sandbox, &held("MIS"));
    assert_eq!(sandbox.product.as_deref(), Some("MIS"));
    d.app.ctx.shutdown().await;
}

/// Smart orders and Closes of one position wait for each other: on F&O that is
/// one position for both products, and on NSE they are two.
#[tokio::test]
async fn both_products_of_a_contract_are_one_position() {
    let d = at_motilal().await;
    let broker = d.app.ctx.brokers.get("motilal").unwrap();
    let key = |exchange, product| broker.position_key("SBIN", exchange, product);
    for exchange in [Exchange::Nfo, Exchange::Bfo, Exchange::Mcx, Exchange::Cds] {
        let (mis, nrml) = (key(exchange, Product::Mis), key(exchange, Product::Nrml));
        assert_eq!(mis, nrml, "{exchange}");
    }
    let (mis, cnc) = (Product::Mis, Product::Cnc);
    assert_ne!(key(Exchange::Nse, mis), key(Exchange::Nse, cnc));
    d.app.ctx.shutdown().await;
}

/// `/api/v1/openposition` answers as OpenAlgo web does: the row's own word is
/// asked for. CNC is no product of an option, and Motilal's row says NRML.
#[tokio::test]
async fn openposition_answers_the_rows_own_word() {
    let d = at_motilal().await;
    let mut answers = Vec::new();
    for product in ["NRML", "CNC", "MIS"] {
        let asked = json!({"symbol": OPT, "exchange": "NFO", "product": product});
        let said = account_service::open_position(&d.app.ctx, &asked).await;
        answers.push((product, said.body["quantity"].clone()));
    }
    let want = [("NRML", 65), ("CNC", 0), ("MIS", 0)];
    assert_eq!(answers, want.map(|(product, held)| (product, json!(held))));
    d.app.ctx.shutdown().await;
}

/// What the checks read beside the position book, the exchanges of unknown
/// contracts and of positions that were not returned, is not the page's: an
/// OpenScript deployment's positions do not carry it.
#[tokio::test]
async fn a_deployments_positions_do_not_carry_the_checks_own_notes() {
    let d = at_motilal().await;
    let mut unknown = held(&d, 65);
    unknown["symboltoken"] = json!(999_999);
    unknown["symbol"] = json!("NOT_IN_THE_LIST");
    d.f.route(POSITIONS, 200, &answer(&json!([unknown])));
    let services = AppServices::new(Arc::downgrade(&d.app.ctx));
    let gateway = AppGateway::new(Arc::downgrade(&d.app.ctx));
    let read = gateway.book(RunMode::Live, Book::Positions).await.unwrap();
    assert_eq!(read["unlisted"], json!(["NFO"]), "the checks have it");
    let shown = books::positions(&services, RunMode::Live, &OwnBook::of(&[])).await;
    assert_eq!(shown["status"], "success", "{shown}");
    for key in ["unlisted", "unread"] {
        assert!(shown.get(key).is_none(), "{key}: {shown}");
    }
    d.app.ctx.shutdown().await;
}
