//! INDmoney MCX trading (web openalgo#2529, c4d0642e3): exchange MCX with
//! segment COMMODITY, native MARKET orders, no IOC or AMO, stop orders on
//! NSE, NFO and MCX, `COM-` order ids, a `GTT-` id's segment from the order
//! book, commodity books, margin legs and the token host.
//!
//! The web commit has no test of these (only its count change in
//! test/test_position_read_failure.py, pinned by the integration test
//! `books_are_normalised`); the expectations are its `transform_data`,
//! `map_segment`, `map_segment_from_orderid`, `_order_segment`,
//! `_smart_algo_id` and `resolve_exchange`.

use super::super::funds::margin_leg;
use super::super::mapping::{resolve_exchange, segment, segment_from_order_id};
use super::super::orders::{
    cancel_body, modify_body, place_body, write_route, WriteRoute, POSITION_QUERIES,
};
use super::super::IndmoneyBroker;
use super::{master, order};
use crate::brokers::common::mapping::{Action, PriceType, Product, Validity};
use crate::brokers::common::symbols::SymbolResolver;
use crate::brokers::types::{MarginLeg, QuoteKey, ResolvedModify};
use serde_json::{json, Value};

fn crude(pricetype: &str, price: f64, trigger: f64) -> crate::brokers::types::ResolvedOrder {
    let mut o = order(
        "CRUDEOIL18DEC26FUT",
        "MCX",
        "BUY",
        pricetype,
        price,
        trigger,
    );
    o.quantity = 100;
    o.product = Product::Nrml;
    o
}

/// A MARKET order on MCX stays MARKET with no limit price: INDstocks
/// prices it to the tick and refuses one carrying `limit_price`. The quote
/// offered for the LTP +/- 0.1% conversion is not used.
#[test]
fn mcx_market_order_stays_native_market() {
    let (path, body) = place_body(&crude("MARKET", 0.0, 0.0), Some(7806.0)).unwrap();
    assert_eq!(path, "/order");
    assert_eq!(
        body,
        json!({"txn_type":"BUY","exchange":"MCX","segment":"COMMODITY","product":"MARGIN",
               "security_id":"447552","qty":100,"algo_id":"99999","order_type":"MARKET",
               "validity":"DAY"})
    );
}

#[test]
fn mcx_limit_order_drops_ioc_and_amo() {
    let mut o = crude("LIMIT", 7805.0, 0.0);
    o.validity = Validity::Ioc;
    o.amo = true;
    let (_, body) = place_body(&o, None).unwrap();
    assert_eq!(
        body,
        json!({"txn_type":"BUY","exchange":"MCX","segment":"COMMODITY","product":"MARGIN",
               "security_id":"447552","qty":100,"algo_id":"99999","order_type":"LIMIT",
               "validity":"DAY","limit_price":7805.0})
    );
    // An NSE order still carries both.
    let mut nse = order("SBIN", "NSE", "BUY", "LIMIT", 812.5, 0.0);
    nse.validity = Validity::Ioc;
    nse.amo = true;
    let (_, body) = place_body(&nse, None).unwrap();
    assert_eq!(
        (body["validity"].clone(), body["is_amo"].clone()),
        (json!("IOC"), json!(true))
    );
}

/// Smart orders run on NSE and MCX (web `SMART_ORDER_EXCHANGES`); BSE is
/// refused before sending with the web's words.
#[test]
fn stop_orders_on_nse_nfo_and_mcx_only() {
    let (path, body) = place_body(&crude("SL", 7790.0, 7800.0), None).unwrap();
    assert_eq!(path, "/smart/order");
    assert_eq!(
        body,
        json!({"txn_type":"BUY","exchange":"MCX","segment":"COMMODITY","product":"MARGIN",
               "security_id":"447552","qty":100,"algo_id":"99999","order_type":"TRIGGER",
               "validity":"DAY","trigger_price":7800.0,"trigger_limit_price":7790.0})
    );
    assert!(place_body(
        &order("NIFTY27OCT26FUT", "NFO", "BUY", "SL-M", 0.0, 25000.0),
        None
    )
    .is_ok());
    let e = place_body(&order("SBIN", "BSE", "BUY", "SL", 800.0, 801.0), None).unwrap_err();
    assert_eq!(
        e.client_message(),
        "INDmoney supports stop orders (SL/SL-M) on NSE, NFO and MCX only; BSE was requested for SBIN."
    );
}

/// web `SEGMENT_BY_ORDER_PREFIX`.
#[test]
fn order_id_prefix_names_the_segment() {
    assert_eq!(segment_from_order_id("EQ-1"), "EQUITY");
    assert_eq!(segment_from_order_id("DRV-1"), "DERIVATIVE");
    assert_eq!(segment_from_order_id("COM-1"), "COMMODITY");
    assert_eq!(segment_from_order_id("GTT-1"), "EQUITY");
    assert_eq!(segment_from_order_id("123"), "EQUITY");
    assert_eq!(segment("MCX"), "COMMODITY");
    assert_eq!(segment("NFO"), "DERIVATIVE");
}

fn book() -> Vec<Value> {
    json!([
        {"id": "GTT-7", "segment": "DERIVATIVE", "exchange": "NSE", "order_type": "GTT_LIMIT"},
        {"id": "GTT-8", "segment": "commodity", "exchange": "MCX", "order_type": "OCO"},
        {"id": "GTT-9", "segment": "EQUITY", "exchange": "BSE", "order_type": "GTT_MARKET"},
        {"id": "GTT-10", "segment": "", "exchange": "NSE", "order_type": "GTT_LIMIT"},
        {"id": "COM-5", "segment": "COMMODITY", "exchange": "MCX", "order_type": "LIMIT"}
    ])
    .as_array()
    .unwrap()
    .clone()
}

/// A `GTT-` id names no segment: its row in the order book does (a
/// derivative GTT leg was cancelled as EQUITY), and its exchange the
/// smart-order `algo_id` (web `_order_segment`, `_smart_algo_id`).
#[test]
fn gtt_id_takes_its_segment_from_the_book() {
    let book = book();
    let route = |id: &str| write_route(id, Some(book.as_slice()));
    assert_eq!(
        route("GTT-7"),
        WriteRoute {
            smart: true,
            segment: "DERIVATIVE",
            algo_id: "99999"
        }
    );
    assert_eq!(route("GTT-8").segment, "COMMODITY");
    assert_eq!(
        (route("GTT-9").segment, route("GTT-9").algo_id),
        ("EQUITY", "9999999999999999")
    );
    // Not in the book, a blank segment, or no book at all: EQUITY.
    assert_eq!(route("GTT-10").segment, "EQUITY");
    assert_eq!(route("GTT-99").segment, "EQUITY");
    assert_eq!(write_route("GTT-7", None).segment, "EQUITY");
    // Other ids by their prefix; the regular endpoint unless the book says
    // smart.
    assert_eq!(
        route("COM-5"),
        WriteRoute {
            smart: false,
            segment: "COMMODITY",
            algo_id: "99999"
        }
    );
    assert_eq!(
        cancel_body("GTT-7", &route("GTT-7")),
        json!({"segment":"DERIVATIVE","order_id":"GTT-7"})
    );
}

#[test]
fn smart_modify_of_a_gtt_leg_sends_its_segment_and_algo_id() {
    let book = book();
    let m = ResolvedModify::resolve(
        "GTT-9",
        &crate::brokers::types::ModifyOrderRequest {
            symbol: "SBIN".into(),
            exchange: "BSE".into(),
            action: "SELL".into(),
            product: "CNC".into(),
            pricetype: "SL".into(),
            quantity: 1,
            price: 799.0,
            trigger_price: 800.0,
            disclosed_quantity: 0,
        },
        &master(),
    )
    .unwrap();
    assert_eq!(
        modify_body(&m, &write_route("GTT-9", Some(book.as_slice()))),
        json!({"segment":"EQUITY","order_id":"GTT-9","qty":1,"algo_id":"9999999999999999",
               "trigger_price":800.0,"trigger_limit_price":799.0})
    );
}

/// web `_EXCHANGE_BY_SEGMENT` and `_COMMODITY_CANDIDATES`.
#[test]
fn commodity_rows_resolve_to_mcx() {
    let r: SymbolResolver = master();
    assert_eq!(resolve_exchange(&r, "1", "MCX", "COMMODITY"), "MCX");
    assert_eq!(resolve_exchange(&r, "1", "", "COMMODITY"), "MCX");
    assert_eq!(resolve_exchange(&r, "1", "MCX", ""), "MCX");
    // A COMMODITY row with another stated exchange probes MCX only.
    assert_eq!(resolve_exchange(&r, "447552", "X", "COMMODITY"), "MCX");
    // Nothing stated: the token is probed on MCX after the others.
    assert_eq!(resolve_exchange(&r, "447552", "", ""), "MCX");
}

#[test]
fn commodity_positions_are_read() {
    assert_eq!(
        POSITION_QUERIES,
        &[
            ("derivative", "margin"),
            ("derivative", "intraday"),
            ("equity", "cnc"),
            ("equity", "intraday"),
            ("commodity", "margin"),
            ("commodity", "intraday"),
        ]
    );
}

/// web margin_data `map_segment`: MCX sends COMMODITY.
#[test]
fn mcx_margin_leg_is_commodity() {
    let leg = MarginLeg {
        key: QuoteKey::new("MCX", "CRUDEOIL18DEC26FUT"),
        action: Action::Buy,
        quantity: 100,
        product: Product::Nrml,
        pricetype: PriceType::Limit,
        price: 7806.0,
        trigger_price: 0.0,
    };
    let body = margin_leg(&leg, "447552").unwrap();
    assert_eq!(
        (body["segment"].clone(), body["exchange"].clone()),
        (json!("COMMODITY"), json!("MCX"))
    );
}

/// TOTP tokens are generated on api.indmoney.com (web `_TOKEN_URL`).
#[test]
fn totp_token_host_is_api_indmoney_com() {
    let b = IndmoneyBroker::new(SymbolResolver::new());
    assert_eq!(b.token_url(), "https://api.indmoney.com/generate/token");
}
