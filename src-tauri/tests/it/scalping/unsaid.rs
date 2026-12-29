//! What a broker's row does not say, and what its adapter had to guess, is
//! never the reason to call an order not placed. The findings of the second
//! re-check of 28 December and of the walk through every adapter after it:
//! each broker answers through its own.

use super::left_out::{at_groww, Desk, GROWW_FNO, NO_ORDERS_READ, NO_SOCKET, PUT, TRADED_AT};
use super::told::Notices;
use super::*;
use crate::api_v1_support::{master, session_time};
use crate::broker_support::fake;
use openalgo_desktop_lib::brokers::fivepaisa::FivepaisaBroker;
use openalgo_desktop_lib::brokers::hdfcsecurities::HdfcSecuritiesBroker;
use openalgo_desktop_lib::brokers::hdfcsky::HdfcSkyBroker;
use openalgo_desktop_lib::brokers::mstock::MstockBroker;
use openalgo_desktop_lib::brokers::nubra::NubraBroker;
use openalgo_desktop_lib::brokers::paytm::PaytmBroker;
use openalgo_desktop_lib::services::order_reconciler::{
    find_placed, may_be_placed, Corroboration, Found, Unconfirmed,
};
use openalgo_desktop_lib::strategy::dispatch::AppGateway;

/// What "Not placed" answers for a book that was not read.
const AGAIN: [&str; 3] = [NO_ORDERS_READ, "Nothing was changed", "Try again"];

/// Every contract gets a number of its own, as at the brokers, and SBIN on
/// NSE the one that the test contract has on NFO: a number names a contract
/// only with its exchange.
pub(super) fn numbers(d: &Desk) {
    let mut rows = master();
    for (n, row) in rows.iter_mut().enumerate() {
        row.token = (70_001 + n).to_string();
    }
    let symbols = d.app.ctx.brokers.symbols();
    symbols.load(rows.clone());
    let option = d.contract(OPT).token;
    for row in &mut rows {
        if (row.exchange.as_str(), row.symbol.as_str()) == ("NSE", "SBIN") {
            row.token = option.clone();
        }
    }
    symbols.load(rows);
}

/// 65 of `symbol` sold at 09:42.
fn sold(symbol: &str) -> Unconfirmed<'_> {
    Unconfirmed {
        symbol,
        exchange: "NFO",
        action: "SELL",
        quantity: 65,
        product: Some("MIS"),
        placed_at: Some(session_time()),
        ..Default::default()
    }
}

/// The order book as the reconciler reads it.
pub(super) async fn order_book(d: &Desk) -> Vec<BookOrder> {
    let gateway = AppGateway::new(Arc::downgrade(&d.app.ctx));
    let read = gateway.order_book_read(RunMode::Live).await.unwrap();
    read.rows
}

/// Whether the order may be in the order book, and in the trade book, by what
/// they say now.
async fn may_be_there(d: &Desk, sent: &Unconfirmed<'_>) -> (bool, bool) {
    let gateway = AppGateway::new(Arc::downgrade(&d.app.ctx));
    let trades = gateway.trades(RunMode::Live).await.unwrap();
    let trades = Corroboration::from_books(&trades, &Value::Null);
    let nobody = |_: &str| false;
    (
        may_be_placed(&order_book(d).await, sent, &nobody),
        trades.trade_seen(sent, &nobody),
    )
}

/// A broker's row, of the contracts that it has.
type Row = fn(&Desk) -> Value;

/// `row` without its field `key`.
fn without(row: &Value, key: &str) -> Value {
    let mut row = row.clone();
    assert!(row.as_object_mut().unwrap().remove(key).is_some(), "{key}");
    row
}

/// `row` with `value` under `key`.
pub(super) fn with(row: &Value, key: &str, value: Value) -> Value {
    let mut row = row.clone();
    row[key] = value;
    row
}

// ------------------------------------------------------------ HDFC Sky

const SKY_PENDING: &str = "type=pending";
const SKY_COMPLETED: &str = "type=completed";

/// HDFC Sky: 65 long, no orders and no trades. Accepts every order.
async fn at_hdfcsky() -> Desk {
    let f = fake().await;
    let symbols = SymbolResolver::new();
    let master = format!("{}/master.zip", f.base);
    let broker = HdfcSkyBroker::with_base_url(symbols.clone(), &f.base, master, NO_SOCKET);
    let place = (f, "/oapi/v1/orders");
    let d = Desk::signed_in(place, symbols, broker, "APPKEY:token");
    d.f.route(SKY_PENDING, 200, &sky("orders", &[]));
    d.f.route(SKY_COMPLETED, 200, &sky("orders", &[]));
    d.f.route("/oapi/v1/trades", 200, &sky("trades", &[]));
    // Read before an order is sent, for the limit that a market order gets.
    let ltp = json!({"exchange": "NFO", "token": d.contract(OPT).token, "ltp": 94.0});
    let ltp = json!({"status": "success", "data": [ltp]});
    d.f.route("/oapi/v1/fetch-ltp", 200, &ltp.to_string());
    let long = json!({"exchange": "NFO", "trading_symbol": d.contract(OPT).brsymbol,
        "product": "MIS", "net_quantity": 65});
    d.f.route("/oapi/v1/positions", 200, &sky("positions", &[long]));
    let placed = json!({"status": "success", "data": {"oms_order_id": "HS-1"}});
    d.f.reply(200, &placed.to_string());
    d
}

fn sky(book: &str, rows: &[Value]) -> String {
    json!({"status": "success", "data": {book: rows}}).to_string()
}

/// A sell of 65 of the test contract, `filled` of them done.
fn sky_order(d: &Desk, id: &str, status: &str, filled: i64) -> Value {
    json!({"oms_order_id": id, "order_status": status, "exchange": "NFO",
        "trading_symbol": d.contract(OPT).brsymbol, "order_side": "SELL",
        "order_type": "MARKET", "product": "MIS", "quantity": 65,
        "filled_quantity": filled, "pending_quantity": 65 - filled,
        "order_entry_time": "03-10-2026 09:42:05"})
}

/// HDFC Sky lists the orders that rest and those that ended apart. Without
/// the first list, an order whose answer was lost and which rests is not in
/// the book: it was not read, for the trader and for OpenAlgo alone. Once the
/// list is there the order is found, and followed.
#[tokio::test]
async fn an_order_book_without_its_pending_orders_was_not_read() {
    let d = at_hdfcsky().await;
    d.saves_a_stop().await;
    d.closes_without_an_answer("SELL").await;
    d.f.route(SKY_PENDING, 500, "");
    d.passes(30).await;
    d.does_not_agree(&AGAIN, "the pending orders").await;
    d.passes_for_long().await;
    assert_eq!(d.held(), 1, "released without the trader");
    d.price(94.0).await;
    assert_eq!(d.orders(), 1, "nothing is sold twice");
    let rests = sky_order(&d, "HS-2", "CONFIRMED", 0);
    d.f.route(SKY_PENDING, 200, &sky("orders", &[rests]));
    d.passes(10).await;
    assert_eq!((d.orders(), d.held()), (1, 0), "found, and followed");
    d.app.ctx.shutdown().await;
}

/// The same for an order whose number is known, `missing` one of the lists.
/// What the `other` one shows of it still counts: `status`, and its fill.
async fn an_accepted_order_beside_half_a_book(
    missing: &'static str,
    (other, status, filled): (&'static str, &str, i64),
) {
    let d = at_hdfcsky().await;
    d.is_out().await;
    d.f.route(missing, 500, "");
    d.passes(30).await;
    d.does_not_agree(&AGAIN, missing).await;
    d.passes_for_long().await;
    d.price(94.0).await;
    assert_eq!((d.orders(), d.held()), (1, 1), "{missing}");
    let row = sky_order(&d, "HS-1", status, filled);
    d.f.route(other, 200, &sky("orders", &[row]));
    d.passes(10).await;
    assert_eq!(d.held(), 0, "{missing}: the other list shows it");
    d.app.ctx.shutdown().await;
}

#[tokio::test]
async fn without_the_pending_orders_an_accepted_order_is_not_said_to_be_gone() {
    an_accepted_order_beside_half_a_book(SKY_PENDING, (SKY_COMPLETED, "COMPLETE", 65)).await;
}

#[tokio::test]
async fn without_the_completed_orders_an_accepted_order_is_not_said_to_be_gone() {
    an_accepted_order_beside_half_a_book(SKY_COMPLETED, (SKY_PENDING, "CONFIRMED", 0)).await;
}

/// Both lists are read, and neither shows the order: the trader's word stands.
#[tokio::test]
async fn an_order_that_neither_list_shows_can_be_marked() {
    let d = at_hdfcsky().await;
    d.is_out().await;
    d.passes(30).await;
    assert_eq!(d.marks().await, Ok(()));
    d.price(94.0).await;
    assert_eq!(d.orders(), 2, "the stop protects again");
    d.app.ctx.shutdown().await;
}

// ------------------------------------------------------------ Nubra

pub(super) const NUBRA_ORDERS: &str = "/sentinel/orders";
/// Five seconds after the order of a test was sent, and an hour before it, as
/// Nubra writes it: in UTC.
pub(super) const NUBRA_AT: &str = "2026-10-03T04:12:05.054721358Z";
const NUBRA_BEFORE: &str = "2026-10-03T03:12:05.054721358Z";

/// Nubra: 65 long and no orders. The answer to an order is lost.
pub(super) async fn at_nubra() -> Desk {
    let f = fake().await;
    let symbols = SymbolResolver::new();
    let broker = NubraBroker::with_base_url(symbols.clone(), &f.base).with_fast_timings();
    let create = "/sentinel/orders/create";
    f.route(create, 502, "");
    let d = Desk::signed_in((f, create), symbols, broker, "SESS1");
    numbers(&d);
    d.f.route(NUBRA_ORDERS, 200, &nubra("open", &json!([])));
    let long = json!({"portfolio": {"positions": [{"symbol": d.contract(OPT).brsymbol,
        "refId": ref_id(&d), "exchange": "NSE", "derivativeType": "OPT",
        "deliveryType": "IDAY", "netQty": 65}]}});
    d.f.route("/sentinel/portfolio/positions", 200, &long.to_string());
    d
}

pub(super) fn ref_id(d: &Desk) -> i64 {
    d.contract(OPT).token.parse().unwrap()
}

/// Nubra's one list of the day's orders, with `rows` in one of its groups.
pub(super) fn nubra(group: &str, rows: &Value) -> String {
    json!({"orders": {group: rows}}).to_string()
}

/// A sell of 65 of the test contract, last changed `at`.
pub(super) fn nubra_order(d: &Desk, at: &str, filled: i64) -> Value {
    json!({"intentOrderId": 1009, "refId": ref_id(d),
        "refData": {"exchange": "NSE", "derivativeType": "OPT",
            "stockName": d.contract(OPT).brsymbol},
        "side": "SELL", "deliveryType": "IDAY", "priceType": "MARKET", "orderQty": 65,
        "filledQty": filled, "filledPrice": 9400, "timestamps": {"lastUpdatedAt": at}})
}

/// Nubra's times are in UTC. The order whose answer was lost is found in its
/// order book, and followed.
#[tokio::test]
async fn a_time_in_utc_is_the_orders_own() {
    let d = at_nubra().await;
    d.saves_a_stop().await;
    d.closes_without_an_answer("SELL").await;
    let rests = json!([nubra_order(&d, NUBRA_AT, 0)]);
    d.f.route(NUBRA_ORDERS, 200, &nubra("open", &rests));
    d.passes(30).await;
    assert_eq!(d.held(), 0, "it is in the order book");
    d.price(94.0).await;
    assert_eq!(d.orders(), 1, "the Close still sells them");
    d.app.ctx.shutdown().await;
}

/// The trader marks the held order while `book` answers `row`: whether that is
/// refused with `words`. If so, `another` in place of the row must not hold it.
async fn is_held_by(
    d: &Desk,
    book: &'static str,
    (row, another): (String, String),
    words: &str,
) -> bool {
    d.f.route(book, 200, &row);
    let refused = d.marks().await.is_err_and(|why| why.contains(words));
    if refused {
        d.f.route(book, 200, &another);
        assert_eq!(d.marks().await, Ok(()), "{another}");
    }
    refused
}

/// It turns up after it was held for the trader, resting or filled: "Not
/// placed" is not accepted. An order from an hour before does not hold it.
#[tokio::test]
async fn an_order_in_utc_holds_not_placed_and_an_earlier_one_does_not() {
    let mut held = Vec::new();
    for (group, filled) in [("open", 0), ("executed", 65)] {
        let d = at_nubra().await;
        d.closes_without_an_answer("SELL").await;
        d.passes(30).await;
        let book = |at: &str| nubra(group, &json!([nubra_order(&d, at, filled)]));
        let books = (book(NUBRA_AT), book(NUBRA_BEFORE));
        let by = is_held_by(&d, NUBRA_ORDERS, books, "order book shows").await;
        held.push((group, by));
        d.app.ctx.shutdown().await;
    }
    assert_eq!(held, [("open", true), ("executed", true)]);
}

/// The trade of the filled order counts on its own, and an earlier one does
/// not.
#[tokio::test]
async fn a_trade_in_utc_is_from_the_time_it_says() {
    let d = at_nubra().await;
    for (at, there) in [(NUBRA_AT, true), (NUBRA_BEFORE, false)] {
        let filled = json!([nubra_order(&d, at, 65)]);
        d.f.route(NUBRA_ORDERS, 200, &nubra("executed", &filled));
        assert_eq!(may_be_there(&d, &sold(OPT)).await, (there, there), "{at}");
    }
    d.app.ctx.shutdown().await;
}

/// An order from an hour before that changed after this one was sent is that
/// earlier one: it neither holds this one nor is taken for it.
#[tokio::test]
async fn an_earlier_order_that_changed_since_is_not_the_order() {
    let d = at_nubra().await;
    let mut earlier = nubra_order(&d, NUBRA_AT, 65);
    earlier["timestamps"]["intentCreatedAt"] = json!(NUBRA_BEFORE);
    d.f.route(NUBRA_ORDERS, 200, &nubra("executed", &json!([earlier])));
    assert_eq!(may_be_there(&d, &sold(OPT)).await, (false, false));
    let rows = order_book(&d).await;
    let found = find_placed(&rows, &sold(OPT), &|_| false, false);
    assert_eq!(found, Found::Absent);
    d.app.ctx.shutdown().await;
}

/// Nubra has one word for a position that is carried: an order sent as NRML
/// reads CNC in its books. It is the order all the same.
#[tokio::test]
async fn a_carried_order_is_found_under_the_brokers_word_for_it() {
    let d = at_nubra().await;
    let carried = with(&nubra_order(&d, NUBRA_AT, 0), "deliveryType", json!("CNC"));
    d.f.route(NUBRA_ORDERS, 200, &nubra("open", &json!([carried])));
    let rows = order_book(&d).await;
    for product in ["NRML", "CNC", "MIS"] {
        let sent = Unconfirmed {
            product: Some(product),
            ..sold(OPT)
        };
        let found = find_placed(&rows, &sent, &|_| false, false);
        let found = matches!(found, Found::Order(_));
        assert_eq!(found, product != "MIS", "{product}");
    }
    d.app.ctx.shutdown().await;
}

/// A group of its orders that is not a list was not read. One that is empty
/// may be `null`.
#[tokio::test]
async fn a_group_of_orders_that_is_no_list_was_not_read() {
    let d = at_nubra().await;
    d.closes_without_an_answer("SELL").await;
    let broken = json!({"message": "timeout"});
    d.f.route(NUBRA_ORDERS, 200, &nubra("open", &broken));
    d.passes(30).await;
    d.does_not_agree(&AGAIN, "Nubra").await;
    d.f.route(NUBRA_ORDERS, 200, &nubra("open", &Value::Null));
    assert_eq!(d.marks().await, Ok(()));
    d.app.ctx.shutdown().await;
}

// ---------------------------------------- a contract that was not worked out

const MSTOCK_ORDERS: &str = "/orders";
const MSTOCK_TRADES: &str = "/tradebook";

/// mStock: 65 long, no orders and no trades. The answer to an order is lost.
async fn at_mstock() -> Desk {
    let f = fake().await;
    let symbols = SymbolResolver::new();
    let broker = MstockBroker::with_urls(symbols.clone(), &f.base, &f.base, NO_SOCKET);
    let place = "/orders/regular";
    f.route(place, 502, "");
    let auth = "eyJhbGciOiJIUzI1NiJ9.e30.sig:::PRIVATEKEY123";
    let d = Desk::signed_in((f, place), symbols, broker, auth);
    numbers(&d);
    d.f.route(MSTOCK_ORDERS, 200, &mstock(&[]));
    d.f.route(MSTOCK_TRADES, 200, &mstock(&[]));
    let option = d.contract(OPT);
    let long = json!({"exchange": "NSE", "instrumenttype": "OPTIDX",
        "symboltoken": option.token, "symbolname": option.brsymbol,
        "producttype": "INTRADAY", "netqty": "65"});
    d.f.route("/portfolio/positions", 200, &mstock(&[long]));
    d
}

fn mstock(rows: &[Value]) -> String {
    json!({"status": "true", "message": "SUCCESS", "data": rows}).to_string()
}

/// mStock's trade of 65 of the test contract: the name of its underlying, and
/// its number.
fn mstock_trade(d: &Desk) -> Value {
    json!({"SEC_ID": d.contract(OPT).token, "SYMBOL": "NIFTY", "EXCHANGE": "NSE",
        "INSTRUMENT_NAME": "OPTIDX", "PRODUCT": "INTRADAY", "BUY_SELL": "Sell",
        "QUANTITY": "65", "PRICE": "94", "TRADE_VALUE": "6110",
        "ORDER_NUMBER": "1181251003109", "TRADE_NUMBER": "5001",
        "ORDER_DATE_TIME": "03-Oct-2026 09:42:05"})
}

/// Its order, under a name that the contract list does not have.
fn mstock_order(d: &Desk) -> Value {
    json!({"orderid": "1181251003109", "ordertype": "MARKET", "producttype": "INTRADAY",
        "quantity": "65", "filledshares": "0", "unfilledshares": "65",
        "tradingsymbol": "NIFTY 06 OCT 22000 CALL", "transactiontype": "SELL",
        "exchange": "NSE", "symboltoken": d.contract(OPT).token,
        "instrumenttype": "OPTIDX", "status": "O-Pending",
        "updatetime": "03-Oct-2026 09:42:05"})
}

/// A row of mStock's that leaves out the number of its contract shows the
/// name of the underlying, and one without its instrument type reads as a
/// share on NSE, even as the one that has the same number there. Neither
/// names another contract. A row that names one holds nothing.
#[tokio::test]
async fn a_contract_that_mstock_does_not_name_may_be_the_orders() {
    let trade = (MSTOCK_TRADES, mstock_trade as Row, "trade book shows");
    let order = (MSTOCK_ORDERS, mstock_order as Row, "order book shows");
    let mut held = Vec::new();
    for ((book, row, words), left_out, number) in [
        (trade, "SEC_ID", "SEC_ID"),
        (trade, "INSTRUMENT_NAME", "SEC_ID"),
        (order, "symboltoken", "symboltoken"),
        (order, "instrumenttype", "symboltoken"),
    ] {
        let d = at_mstock().await;
        d.closes_without_an_answer("SELL").await;
        d.passes(30).await;
        let short = mstock(&[without(&row(&d), left_out)]);
        let put = with(&row(&d), number, json!(d.contract(PUT).token));
        let by = is_held_by(&d, book, (short, mstock(&[put])), words).await;
        held.push((left_out, by));
        d.app.ctx.shutdown().await;
    }
    let all = ["SEC_ID", "INSTRUMENT_NAME", "symboltoken", "instrumenttype"];
    assert_eq!(held, all.map(|left_out| (left_out, true)));
}

/// An mStock share says so by its name when the row has no instrument type,
/// as its order book does: it is found as before, and it does not hold an
/// order in an option.
#[tokio::test]
async fn a_share_without_an_instrument_type_is_that_share() {
    let d = at_mstock().await;
    let share = with(&mstock_order(&d), "tradingsymbol", json!("SBIN"));
    let share = without(&share, "instrumenttype");
    d.f.route(MSTOCK_ORDERS, 200, &mstock(&[share]));
    let rows = order_book(&d).await;
    let sent = Unconfirmed {
        exchange: "NSE",
        ..sold("SBIN")
    };
    assert_eq!(
        find_placed(&rows, &sent, &|_| false, false),
        Found::Order(&rows[0])
    );
    assert!(!may_be_placed(&rows, &sold(OPT), &|_| false));
    d.app.ctx.shutdown().await;
}

const PAYTM_ORDERS: &str = "/orders/v1/user/orders";

/// Paytm Money: 65 long, no orders. The answer to an order is lost.
async fn at_paytm() -> Desk {
    let f = fake().await;
    let symbols = SymbolResolver::new();
    let broker = PaytmBroker::with_base_url(symbols.clone(), &f.base, &f.base, NO_SOCKET)
        .with_retry_delay(Duration::from_millis(5));
    let place = "/orders/v1/place/regular";
    f.route(place, 502, "");
    let d = Desk::signed_in((f, place), symbols, broker, "acc-1");
    numbers(&d);
    d.f.route(PAYTM_ORDERS, 200, &paytm(&[]));
    let long = json!({"exchange": "NSE", "segment": "D", "instrument": "OPTIDX",
        "security_id": d.contract(OPT).token, "product": "I", "net_qty": 65});
    d.f.route("/orders/v1/position", 200, &paytm(&[long]));
    d
}

fn paytm(rows: &[Value]) -> String {
    json!({"status": "success", "data": rows}).to_string()
}

/// A sell of 65 of the test contract that has filled: Paytm Money's orders
/// are its trade book too.
fn paytm_order(d: &Desk) -> Value {
    json!({"order_no": "26100300009", "exchange": "NSE", "segment": "D",
        "instrument": "OPTIDX", "security_id": d.contract(OPT).token, "txn_type": "S",
        "product": "I", "order_type": "MKT", "quantity": 65, "total_traded_qty": 65,
        "remaining_quantity": 0, "avg_traded_price": 94, "display_status": "Successful",
        "order_date_time": "03-10-2026 09:42:05", "exch_order_time": "03-10-2026 09:42:05"})
}

/// Paytm Money names a contract by its number alone. One that the contract
/// list does not have, and a row that does not say whether it is a derivative,
/// name no other contract: neither the order nor its trade.
#[tokio::test]
async fn a_contract_that_paytm_does_not_name_may_be_the_orders() {
    let unknown: Row = |d| with(&paytm_order(d), "security_id", json!("99999999"));
    let untyped: Row = |d| without(&without(&paytm_order(d), "instrument"), "segment");
    let cases = [("no such number", unknown), ("no instrument", untyped)];
    let mut held = Vec::new();
    for (case, row) in cases {
        let d = at_paytm().await;
        d.closes_without_an_answer("SELL").await;
        d.passes(30).await;
        let short = paytm(&[row(&d)]);
        d.f.route(PAYTM_ORDERS, 200, &short);
        let there = may_be_there(&d, &sold(OPT)).await;
        let number = json!(d.contract(PUT).token);
        let put = paytm(&[with(&paytm_order(&d), "security_id", number)]);
        let by = is_held_by(&d, PAYTM_ORDERS, (short, put.clone()), "order book shows").await;
        held.push((case, by, there));
        d.f.route(PAYTM_ORDERS, 200, &put);
        assert_eq!(may_be_there(&d, &sold(OPT)).await, (false, false), "{case}");
        d.app.ctx.shutdown().await;
    }
    let both = cases.map(|(case, _)| (case, true, (true, true)));
    assert_eq!(held, both);
}

/// HDFC Securities spells an option out. Without Call or Put it reads as the
/// future of that day, and without its segment as something on NSE.
#[tokio::test]
async fn a_contract_that_hdfc_securities_does_not_spell_out_may_be_the_orders() {
    let f = fake().await;
    let symbols = SymbolResolver::new();
    let master = format!("{}/master", f.base);
    let broker = HdfcSecuritiesBroker::with_base_url(symbols.clone(), &f.base, master, NO_SOCKET);
    let place = (f, "/oapi/v1/orders");
    let d = Desk::signed_in(place, symbols, broker, "APIKEY1:acc-tok");
    let row = json!({"order_id": "1009", "trade_id": "T9", "exchange": "NSE",
        "instrument_segment": "OPTIDX", "security_id": "NIFTY",
        "expiry_date": "27 OCT 2026", "option_type": "Call", "strike_price": 22000,
        "transaction_type": "Sell", "quantity": 65, "filled_quantity": 65,
        "average_price": 94, "order_type": "MARKET", "product": "INTRADAY",
        "status": "TRADED", "order_timestamp": TRADED_AT, "fill_timestamp": TRADED_AT});
    let mut there = Vec::new();
    for (case, shown) in [
        ("whole", row.clone()),
        ("no Call or Put", without(&row, "option_type")),
        ("no segment", without(&row, "instrument_segment")),
        ("another", with(&row, "option_type", json!("Put"))),
    ] {
        let book = json!({"status": "success", "data": [shown]}).to_string();
        d.f.route("/oapi/v1/orders", 200, &book);
        d.f.route("/oapi/v1/trades", 200, &book);
        let may_be = may_be_there(&d, &sold("NIFTY27OCT2622000CE")).await;
        there.push((case, may_be));
    }
    let want = [
        ("whole", (true, true)),
        ("no Call or Put", (true, true)),
        ("no segment", (true, true)),
        ("another", (false, false)),
    ];
    assert_eq!(there, want);
    d.app.ctx.shutdown().await;
}

/// A Groww order without its segment reads as one on NSE, though it is in the
/// list of F&O orders.
#[tokio::test]
async fn an_order_that_groww_lists_without_its_segment_may_be_the_order() {
    let d = at_groww().await;
    let row = json!({"groww_order_id": "GMK9", "trading_symbol": d.contract(OPT).brsymbol,
        "exchange": "NSE", "segment": "FNO", "transaction_type": "SELL", "product": "MIS",
        "order_type": "MARKET", "quantity": 65, "filled_quantity": 0,
        "order_status": "OPEN", "created_at": "2026-10-03T09:42:05"});
    let other = with(&row, "trading_symbol", json!(d.contract(PUT).brsymbol));
    for (case, shown, there) in [
        ("whole", row.clone(), true),
        ("no segment", without(&row, "segment"), true),
        ("another", other, false),
    ] {
        let list = json!({"status": "SUCCESS", "payload": {"order_list": [shown]}});
        d.f.route(GROWW_FNO, 200, &list.to_string());
        let may_be = may_be_there(&d, &sold(OPT)).await;
        assert_eq!(may_be, (there, false), "{case}");
    }
    d.app.ctx.shutdown().await;
}

// ------------------------------------------------------------ 5paisa's times

/// 5paisa counts its times from 1970 in UTC, and may leave out the offset
/// that makes them India's.
#[tokio::test]
async fn a_5paisa_time_without_its_offset_is_the_same_time() {
    let f = fake().await;
    let symbols = SymbolResolver::new();
    let master = format!("{}/master.csv", f.base);
    let broker = FivepaisaBroker::with_urls(symbols.clone(), &f.base, master);
    let auth = "APPKEY:::50001234:::eyJhbGciOiJIUzI1NiJ9.e30.sig";
    let d = Desk::signed_in((f, "/PlaceOrderRequest"), symbols, broker, auth);
    let sent = session_time().timestamp_millis();
    let hour = 3_600_000;
    let mut there = Vec::new();
    for at in [
        format!("/Date({}+0530)/", sent + 5_000),
        format!("/Date({})/", sent + 5_000),
        format!("/Date({}+0530)/", sent - hour),
        format!("/Date({})/", sent - hour),
        // No date at all, which says nothing.
        "/Date(-62135596800000)/".to_string(),
    ] {
        let row = json!({"BrokerOrderId": 402189550, "ExchOrderID": "1100000012345699",
            "ExchangeTradeID": "5000009", "BrokerOrderTime": at, "ExchangeTradeTime": at,
            "BuySell": "S", "DelvIntra": "I", "Exch": "N", "ExchType": "D",
            "ScripCode": d.contract(OPT).token, "ScripName": "NIFTY", "AtMarket": "Y",
            "OrderStatus": "Fully Executed", "Qty": 65, "TradedQty": 65, "PendingQty": 0,
            "Rate": 94, "SLTriggerRate": 0});
        for (path, list) in [
            ("/OrderBook", "OrderBookDetail"),
            ("/TradeBook", "TradeBookDetail"),
        ] {
            let book = json!({"head": {"status": "0"}, "body": {"Status": 0, list: [row]}});
            d.f.route(path, 200, &book.to_string());
        }
        there.push(may_be_there(&d, &sold(OPT)).await);
    }
    let want = [true, true, false, false, true];
    assert_eq!(there, want.map(|may_be| (may_be, may_be)));
    d.app.ctx.shutdown().await;
}

// ------------------------------------------- what the trader reads meanwhile

const REFUSED: &str = r#"{"status":"FAILURE","error":{"code":"GA000","message":"Internal error"}}"#;
const NO_ORDERS: &str = r#"{"status":"SUCCESS","payload":{"order_list":[]}}"#;

/// What the one order on the Health page says.
fn says(d: &Desk) -> String {
    let held = d.app.ctx.reconciler.held_orders();
    assert_eq!(held.len(), 1, "{held:?}");
    held[0].message.clone()
}

/// While the part of the order book with the order is not read, the trader
/// reads that, and not that the order is missing from it. Once the book is
/// whole and does not show the order, they read that. They are alerted to
/// each, once.
#[tokio::test]
async fn an_order_whose_part_was_not_read_is_not_said_to_be_missing() {
    const NOT_READ: &str = "could not read the NFO part";
    for accepted in [true, false] {
        let d = at_groww().await;
        let alerts = Notices::of(&d.app.ctx);
        let alerted = |words: &str| (alerts.say(NOT_READ), alerts.say(words));
        let soon = Duration::from_secs(5);
        d.f.route(GROWW_FNO, 200, REFUSED);
        if accepted {
            d.is_out().await;
        } else {
            d.closes_without_an_answer("SELL").await;
        }
        let missing = if accepted {
            "no longer shows it"
        } else {
            "did not find it"
        };
        d.passes(30).await;
        let said = says(&d);
        assert!(said.contains(NOT_READ), "{said}");
        assert!(!said.contains(missing), "{said}");
        assert!(within(soon, || alerted(missing) == (1, 0)).await);
        d.f.route(GROWW_FNO, 200, NO_ORDERS);
        d.passes(40).await;
        let said = says(&d);
        assert!(said.contains(missing), "{said}");
        let both = within(soon, || alerted(missing) == (1, 1)).await;
        assert!(both, "{missing}: {:?}", alerted(missing));
        d.passes(40).await;
        assert_eq!(alerted(missing), (1, 1), "each once");
        d.app.ctx.shutdown().await;
    }
}

/// An OpenScript order from before the account was recorded, which the trader
/// marks as checked: a last look at half a book does not say that it is not
/// there.
#[tokio::test]
async fn a_last_look_at_half_a_book_sets_no_old_order_aside() {
    let d = at_groww().await;
    let row = format!(
        "INSERT INTO openscript_orders (deployment, mode, symbol, exchange, action, quantity,
            pricetype, product, status, placed_at, updated_at)
         VALUES ('gone', 'live', '{OPT}', 'NFO', 'SELL', 65, 'MARKET', 'MIS', 'unconfirmed',
            '2026-10-03T04:12:00+00:00', '2026-10-03T04:12:00+00:00')"
    );
    let conn = d.app.ctx.sqlite.conn().unwrap();
    conn.execute(&row, []).unwrap();
    drop(conn);
    let runner = d.app.ctx.trading.runner.clone();
    d.f.route(GROWW_FNO, 200, REFUSED);
    let why = runner.confirm_not_placed("1").await.unwrap_err();
    assert!(why.contains("Nothing was changed. Try again"), "{why}");
    d.f.route(GROWW_FNO, 200, NO_ORDERS);
    assert_eq!(runner.confirm_not_placed("1").await, Ok(true));
    d.app.ctx.shutdown().await;
}
