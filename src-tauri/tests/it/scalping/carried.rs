//! A derivative position that is carried, at a broker with one word for it:
//! Nubra takes NRML and shows CNC, whatever the exchange. The terminal's stop
//! and closes, a smart order and the last check before an order is released
//! find the position under either word, through Nubra's own mapping. An
//! intraday position of the same contract stays another one.

use super::left_out::Desk;
use super::strategy_shares::{a_workflow_bought, reports, shares_in};
use super::unsaid::{at_nubra, nubra, nubra_order, order_book, ref_id, NUBRA_AT, NUBRA_ORDERS};
use super::*;
use crate::api_v1_support::session_time;
use openalgo_desktop_lib::scalping::service;
use openalgo_desktop_lib::services::account_service;
use openalgo_desktop_lib::services::order_reconciler::{Absence, AbsenceTracker, Unconfirmed};
use openalgo_desktop_lib::services::order_service::{place_smart_order, Route};
use openalgo_desktop_lib::services::running_positions::running_positions;
use openalgo_desktop_lib::services::ui_order_service::close_position;
use openalgo_desktop_lib::strategy::dispatch::AppGateway;

const CREATE: &str = "/sentinel/orders/create";
const POSITIONS: &str = "/sentinel/portfolio/positions";
/// Nubra's words for a carried position, and for one of the day.
const CARRIED: &str = "CNC";
const INTRADAY: &str = "IDAY";
/// Side, quantity and delivery type of an order as Nubra got it.
type Sent = (String, i64, String);
const NOTHING: [Sent; 0] = [];

/// `quantity` of the test contract in Nubra's position book.
fn holding(d: &Desk, delivery: &str, quantity: i64) -> Value {
    json!({"symbol": d.contract(OPT).brsymbol, "refId": ref_id(d), "exchange": "NSE",
        "derivativeType": "OPT", "deliveryType": delivery, "netQty": quantity})
}

fn holds(d: &Desk, rows: &[Value]) {
    let book = json!({"portfolio": {"positions": rows}});
    d.f.route(POSITIONS, 200, &book.to_string());
}

/// What Nubra answers to an order. The list of orders comes after it: the
/// fake takes the first address that fits, and theirs begins the same.
fn answers_an_order(d: &Desk, status: u16, body: &str) {
    d.f.route(CREATE, status, body);
    d.f.route(NUBRA_ORDERS, 200, &nubra("open", &json!([])));
}

/// Nubra accepts every order, and shows 65 of the test contract.
async fn at_nubra_with(delivery: &str) -> Desk {
    let d = at_nubra().await;
    let placed = json!({"orders": [{"intentOrderId": 1009}]});
    answers_an_order(&d, 201, &placed.to_string());
    holds(&d, &[holding(&d, delivery, 65)]);
    d
}

/// The orders that Nubra got.
fn sent(d: &Desk) -> Vec<Sent> {
    let word = |item: &Value, key: &str| item[key].as_str().unwrap_or_default().to_string();
    let bodies = d.f.bodies_to(CREATE);
    let items = bodies.iter().map(|b| &b["orders"][0]);
    items
        .map(|i| {
            let quantity = i["qty"].as_i64().unwrap_or_default();
            (word(i, "side"), quantity, word(i, "deliveryType"))
        })
        .collect()
}

fn one_exit() -> Vec<Sent> {
    vec![("SELL".into(), 65, CARRIED.into())]
}

/// The exit has filled, and the position is flat: the stop goes with it.
async fn the_stop_goes_once_flat(d: &Desk, case: &str) {
    let mut filled = nubra_order(d, NUBRA_AT, 65);
    filled["deliveryType"] = json!(CARRIED);
    d.f.route(NUBRA_ORDERS, 200, &nubra("executed", &json!([filled])));
    holds(d, &[holding(d, CARRIED, 0)]);
    d.passes(30).await;
    d.price(94.0).await;
    d.passes(30).await;
    let stops = d.app.ctx.scalping.store.active_sl(Some("live")).unwrap();
    assert!(stops.is_empty(), "{case}: {stops:?}");
    assert_eq!(sent(d), one_exit(), "{case}: sold once");
}

/// The row's Close of the page, or of the Positions page with its own word.
async fn closes(d: &Desk, on_the_terminal: bool) -> Value {
    let reply = if on_the_terminal {
        let row = json!({"symbol": OPT, "exchange": "NFO", "product": "NRML",
            "action": "SELL", "quantity": 65});
        service::close_leg(&d.app.ctx, row.as_object().unwrap()).await
    } else {
        close_position(&d.app.ctx, OPT, "NFO", CARRIED, None).await
    };
    reply.body
}

// ------------------------------------------------- the scalping terminal

/// 65 bought as NRML, with a stop at 95: the price goes through it, and
/// exactly one exit is sent.
#[tokio::test]
async fn a_stop_sells_a_position_that_the_broker_shows_as_cnc() {
    let d = at_nubra_with(CARRIED).await;
    d.saves_a_stop_on("NRML").await;
    d.price(96.0).await;
    assert_eq!(sent(&d), NOTHING, "above the stop");
    d.price(94.0).await;
    d.price(93.0).await;
    assert_eq!(sent(&d), one_exit());
    the_stop_goes_once_flat(&d, "the stop").await;
    d.app.ctx.shutdown().await;
}

/// The Close of the terminal's row, and the one of the Positions page, which
/// has the broker's word for the product: either closes the position that the
/// stop protects, and the stop does not sell it again.
#[tokio::test]
async fn a_close_and_the_stop_sell_a_carried_position_once() {
    for on_the_terminal in [true, false] {
        let d = at_nubra_with(CARRIED).await;
        d.saves_a_stop_on("NRML").await;
        let said = closes(&d, on_the_terminal).await;
        assert_eq!(said["status"], "success", "{said}");
        d.price(94.0).await;
        assert_eq!(sent(&d), one_exit(), "terminal: {on_the_terminal}");
        let case = format!("closed on the terminal: {on_the_terminal}");
        the_stop_goes_once_flat(&d, &case).await;
        d.app.ctx.shutdown().await;
    }
}

#[tokio::test]
async fn close_all_closes_a_position_that_the_broker_shows_as_cnc() {
    let d = at_nubra_with(CARRIED).await;
    let store = &d.app.ctx.scalping.store;
    store.track(OPT, "NFO", "NRML", "live").unwrap();
    let said = service::close_all(&d.app.ctx, &serde_json::Map::new()).await;
    assert_eq!(said.body["message"], "Closed 1 scalping position(s)");
    assert_eq!(sent(&d), one_exit());
    d.app.ctx.shutdown().await;
}

/// A Close whose answer is lost, and which Nubra never had: once the order has
/// been missing for long enough, and the position still shows all of it, it is
/// released without the trader and the stop protects again.
#[tokio::test]
async fn a_close_that_never_arrived_is_released_while_the_position_is_whole() {
    let d = at_nubra_with(CARRIED).await;
    d.saves_a_stop_on("NRML").await;
    answers_an_order(&d, 502, "");
    closes(&d, true).await;
    d.passes_for_long().await;
    assert_eq!((sent(&d).len(), d.held()), (1, 0), "released");
    d.price(94.0).await;
    assert_eq!(sent(&d).len(), 2, "the stop protects again");
    d.app.ctx.shutdown().await;
}

/// The guard: an intraday position is not the carried one, nor the other way
/// round. Nothing is sold for the one that is not there.
#[tokio::test]
async fn an_intraday_position_is_not_the_carried_one() {
    for (product, shown) in [("NRML", INTRADAY), ("MIS", CARRIED)] {
        let d = at_nubra_with(shown).await;
        d.saves_a_stop_on(product).await;
        d.price(94.0).await;
        assert_eq!(sent(&d), NOTHING, "a stop on {product}, {shown} shown");
        let row = json!({"symbol": OPT, "exchange": "NFO", "product": product,
            "action": "SELL", "quantity": 65});
        let said = service::close_leg(&d.app.ctx, row.as_object().unwrap()).await;
        assert!(!said.is_success(), "{}", said.body);
        assert_eq!(sent(&d), NOTHING, "a Close of {product}, {shown} shown");
        d.app.ctx.shutdown().await;
    }
}

// ------------------------------------------------- what the strategies hold

/// A workflow bought it as NRML, and the row of the Positions page says CNC.
/// The Close of that row ends the workflow's share, which would sell it a
/// second time. A share in an intraday position of the contract stays.
#[tokio::test]
async fn a_close_of_the_cnc_row_ends_what_a_workflow_bought_as_nrml() {
    for (product, left) in [("NRML", vec![]), ("MIS", vec![("RSI", 65.0)])] {
        let d = at_nubra_with(CARRIED).await;
        let book = &d.app.ctx.strategy.book;
        a_workflow_bought(book, (OPT, product), 65);
        let said = closes(&d, false).await;
        assert_eq!(said["status"], "success", "{said}");
        assert_eq!(sent(&d), one_exit());
        reports(book, said["orderid"].as_str().unwrap(), "SELL", 65);
        shares_in(book, RunMode::Live, &left).await;
        d.app.ctx.shutdown().await;
    }
}

/// Before a Close the page asks what the running strategies hold. It is told
/// NRML for the carried position, which the page finds in the CNC row
/// (`positionProduct`), and MIS for the other one.
#[tokio::test]
async fn a_running_strategy_is_named_by_its_own_position() {
    for product in ["NRML", "MIS"] {
        let d = at_nubra_with(CARRIED).await;
        d.a_strategy_holds(RunMode::Live, product).await;
        let answer = running_positions(&d.app.ctx, RunMode::Live).await.body;
        let held = &answer["held"][0];
        assert_eq!(
            (&held["product"], &held["quantity"]),
            (&json!(product), &json!(65))
        );
        assert_eq!(answer["nrml_only"], json!([]), "{answer}");
        d.app.ctx.shutdown().await;
    }
}

// -------------------------------------------- smart orders, openposition

fn target(product: &str, position_size: i64) -> Value {
    json!({"strategy": "t", "symbol": OPT, "exchange": "NFO", "action": "BUY",
        "product": product, "pricetype": "MARKET", "quantity": 65, "price": 0,
        "trigger_price": 0, "disclosed_quantity": 0, "position_size": position_size})
}

/// A smart order whose target is what is held sends nothing, and one for less
/// sells the difference. An intraday one starts from its own position.
#[tokio::test]
async fn a_smart_order_starts_from_the_carried_position() {
    let d = at_nubra_with(CARRIED).await;
    let said = place_smart_order(&d.app.ctx, &target("NRML", 65), Route::INTERNAL).await;
    assert!(said.is_success(), "{}", said.body);
    assert_eq!(sent(&d), NOTHING, "it holds 65 already");
    let said = place_smart_order(&d.app.ctx, &target("NRML", 0), Route::INTERNAL).await;
    assert!(said.is_success(), "{}", said.body);
    assert_eq!(sent(&d), one_exit());
    let said = place_smart_order(&d.app.ctx, &target("MIS", 65), Route::INTERNAL).await;
    assert!(said.is_success(), "{}", said.body);
    let own = ("BUY".to_string(), 65, INTRADAY.to_string());
    assert_eq!(sent(&d).last(), Some(&own), "no intraday position yet");
    d.app.ctx.shutdown().await;
}

/// `/api/v1/openposition` answers the size that is held under either word, and
/// the position book keeps the broker's.
#[tokio::test]
async fn openposition_answers_the_carried_size() {
    let d = at_nubra_with(CARRIED).await;
    let mut answers = Vec::new();
    for product in ["NRML", "CNC", "MIS"] {
        let asked = json!({"symbol": OPT, "exchange": "NFO", "product": product});
        let said = account_service::open_position(&d.app.ctx, &asked).await;
        answers.push((product, said.body["quantity"].clone()));
    }
    let want = [("NRML", 65), ("CNC", 65), ("MIS", 0)];
    assert_eq!(answers, want.map(|(product, held)| (product, json!(held))));
    let gateway = AppGateway::new(Arc::downgrade(&d.app.ctx));
    let shown = gateway.book(RunMode::Live, Book::Positions).await.unwrap();
    assert_eq!(shown["data"][0]["product"], CARRIED);
    d.app.ctx.shutdown().await;
}

// ------------------------------- the last check before an order is released

/// What becomes of a buy of 65 as NRML, sent while the position was flat, that
/// Nubra's one list does not show for longer than ten minutes.
async fn after_ten_minutes(d: &Desk) -> Absence {
    let entry = Unconfirmed {
        symbol: OPT,
        exchange: "NFO",
        action: "BUY",
        quantity: 65,
        product: Some("NRML"),
        placed_at: Some(session_time()),
        net_before: Some(0),
        ..Default::default()
    };
    let gateway: Arc<dyn OrderGateway> = Arc::new(AppGateway::new(Arc::downgrade(&d.app.ctx)));
    let tracker = AbsenceTracker::new();
    let mut last = Absence::Wait;
    for secs in [5, 15, 25, 35, 700, 710] {
        let at = session_time() + chrono::Duration::seconds(secs);
        let book = BookSnapshot::new(order_book(d).await, at);
        let book = book.with_source(gateway.clone(), RunMode::Live);
        last = tracker.judge("e", "1", RunMode::Live, &book, &entry).await;
    }
    last
}

/// Nubra's order book and trade book are one list, so an entry that it leaves
/// out is in neither. Its position is still there: the entry is never released
/// without the trader. Nor is it while a position of the exchange is in a
/// contract that OpenAlgo's list does not have, which may be this one.
#[tokio::test]
async fn an_entry_whose_position_is_shown_is_not_released() {
    let d = at_nubra_with(CARRIED).await;
    let held = Absence::Hold { alert: false };
    let mut unknown = holding(&d, CARRIED, 65);
    unknown["symbol"] = json!("NIFTY_NOT_IN_THE_LIST");
    unknown["refId"] = json!(999_999);
    let mut elsewhere = unknown.clone();
    elsewhere["exchange"] = json!("MCX");
    for (case, rows, want) in [
        ("its position", vec![holding(&d, CARRIED, 65)], held),
        ("a contract nobody knows", vec![unknown], held),
        ("the same on MCX", vec![elsewhere], Absence::NotPlaced),
        (
            "an intraday one",
            vec![holding(&d, INTRADAY, 65)],
            Absence::NotPlaced,
        ),
        ("flat", vec![holding(&d, CARRIED, 0)], Absence::NotPlaced),
        ("no position", vec![], Absence::NotPlaced),
    ] {
        holds(&d, &rows);
        assert_eq!(after_ten_minutes(&d).await, want, "{case}");
    }
    d.app.ctx.shutdown().await;
}
