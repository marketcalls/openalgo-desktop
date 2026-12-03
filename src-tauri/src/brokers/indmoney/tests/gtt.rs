//! INDmoney GTT on smart orders (web openalgo#2529, c4d0642e3:
//! `api/gtt_api.py`, `mapping/gtt_data.py`). The web commit has no test of
//! its GTT mapping; these hold the desktop to those two files' behaviour
//! and to the three outcomes of a create (CLAUDE.md).

use super::super::gtt::{is_gtt_row, map_gtt_book, modify_body, place_body, place_outcome};
use super::super::{IndmoneyBroker, Reply};
use super::master;
use crate::brokers::common::mapping::{Action, PriceType, Product};
use crate::brokers::types::{GttRequest, GttTriggerType, QuoteKey};
use serde_json::{json, Value};

fn broker() -> IndmoneyBroker {
    IndmoneyBroker::new(master())
}

fn single(exchange: &str, symbol: &str, pricetype: PriceType) -> GttRequest {
    GttRequest {
        key: QuoteKey::new(exchange, symbol),
        trigger_type: GttTriggerType::Single,
        action: Action::Buy,
        product: Product::Cnc,
        quantity: 1,
        pricetype,
        price: 1401.0,
        trigger_price: 1400.0,
        triggerprice_sl: 0.0,
        stoploss: 0.0,
        triggerprice_tg: 0.0,
        target: 0.0,
        last_price: None,
        expires_at: None,
        strategy: Some("my strategy".into()),
    }
}

fn reply(status: u16, json: Value) -> Reply {
    Reply {
        status,
        text: json.to_string(),
        json,
    }
}

#[test]
fn single_limit_gtt_is_a_trigger_smart_order() {
    let body = place_body(&broker(), &single("NSE", "RELIANCE", PriceType::Limit)).unwrap();
    assert_eq!(
        body,
        json!({"txn_type":"BUY","exchange":"NSE","segment":"EQUITY","product":"CNC",
               "order_type":"TRIGGER","validity":"DAY","security_id":"2885","qty":1,
               "algo_id":"99999","trigger_price":1400.0,"trigger_limit_price":1401.0,
               "remarks":"my strategy"})
    );
}

/// No market-on-trigger at INDstocks: a MARKET GTT goes out with the
/// protective limit off its trigger, as an SL-M order does.
#[test]
fn market_gtt_takes_the_protective_limit() {
    let mut r = single("NSE", "RELIANCE", PriceType::Market);
    r.strategy = None;
    r.action = Action::Sell;
    let body = place_body(&broker(), &r).unwrap();
    let limit =
        super::super::orders::protective_limit(1400.0, Action::Sell, "RELIANCE", 0.1).unwrap();
    assert!(limit < 1400.0);
    assert_eq!(body["trigger_limit_price"], json!(limit));
    assert!(body.get("remarks").is_none());
}

#[test]
fn the_trigger_falls_back_to_either_leg_and_remarks_are_capped() {
    let mut r = single("MCX", "CRUDEOIL18DEC26FUT", PriceType::Limit);
    r.trigger_price = 0.0;
    r.triggerprice_tg = 7800.0;
    r.price = 0.0;
    r.product = Product::Nrml;
    r.strategy = Some("x".repeat(150));
    let body = place_body(&broker(), &r).unwrap();
    assert_eq!(
        (&body["exchange"], &body["segment"], &body["trigger_price"]),
        (&json!("MCX"), &json!("COMMODITY"), &json!(7800.0))
    );
    // No limit: none is sent.
    assert!(body.get("trigger_limit_price").is_none());
    assert_eq!(body["remarks"].as_str().unwrap().len(), 100);
}

#[test]
fn refusals_before_sending_use_the_webs_words() {
    let b = broker();
    let e = place_body(&b, &single("BSE", "SBIN", PriceType::Limit)).unwrap_err();
    assert_eq!(
        e.client_message(),
        "IndMoney offers GTT on NSE, NFO and MCX only, not on BSE."
    );
    let mut oco = single("NSE", "RELIANCE", PriceType::Limit);
    oco.trigger_type = GttTriggerType::Oco;
    let e = place_body(&b, &oco).unwrap_err();
    assert!(e
        .client_message()
        .starts_with("IndMoney does not offer a stand-alone two-leg (OCO) GTT."));
    let e = place_body(&b, &single("NSE", "NOPE", PriceType::Limit)).unwrap_err();
    assert_eq!(e.client_message(), "Symbol NOPE was not found on NSE.");
    let mut none = single("NSE", "RELIANCE", PriceType::Limit);
    none.trigger_price = 0.0;
    let e = place_body(&b, &none).unwrap_err();
    assert_eq!(
        e.client_message(),
        "A trigger price is required for a single GTT."
    );
}

/// The three outcomes of a create.
#[test]
fn a_create_is_accepted_refused_or_uncertain() {
    let ok = reply(
        200,
        json!({"status":"success","data":{"order_data":[{"order_id":"GTT-42","order_status":"PENDING"}]}}),
    );
    assert_eq!(place_outcome(&ok).unwrap().trigger_id, "GTT-42");
    let flat = reply(
        201,
        json!({"status":"success","data":{"order_id":"GTT-43"}}),
    );
    assert_eq!(place_outcome(&flat).unwrap().trigger_id, "GTT-43");
    // INDstocks' own no: refused, with its reason.
    let failed = reply(
        200,
        json!({"status":"success","data":{"order_data":[{"order_id":"GTT-44","order_status":"FAILED","reason":"Trigger must be above LTP"}]}}),
    );
    let e = place_outcome(&failed).unwrap_err();
    assert_eq!(
        (e.code(), e.client_message()),
        ("BROKER_ERROR", "Trigger must be above LTP".to_string())
    );
    let refused = reply(
        400,
        json!({"status":"failure","error":{"msg":"Invalid security"}}),
    );
    assert_eq!(
        place_outcome(&refused).unwrap_err().client_message(),
        "Invalid security"
    );
    // Sent with no definite answer: uncertain, never placed again.
    for r in [
        reply(200, json!({"status":"success","data":{"order_data":[]}})),
        reply(502, json!({"message":"bad gateway"})),
        reply(200, Value::Null),
        reply(200, json!({"data":{}})),
    ] {
        assert_eq!(
            place_outcome(&r).unwrap_err().code(),
            "ORDER_UNCERTAIN",
            "{:?}",
            r.json
        );
    }
}

#[test]
fn modify_an_oco_leg_pair_needs_all_four_prices() {
    let b = broker();
    let oco = json!({"id":"GTT-9","security_id":"51012","exchange":"NSE","segment":"DERIVATIVE",
                     "order_type":"OCO","sl_trigger_price":"100","tgt_trigger_price":"140"});
    let mut r = single("NFO", "NIFTY27OCT2625000CE", PriceType::Limit);
    r.quantity = 75;
    r.triggerprice_sl = 98.0;
    r.stoploss = 97.0;
    r.triggerprice_tg = 142.0;
    r.target = 141.0;
    assert_eq!(
        modify_body(&b, &oco, &r).unwrap(),
        json!({"order_id":"GTT-9","segment":"DERIVATIVE","algo_id":"99999","qty":75,
               "sl_trigger_price":98.0,"sl_limit_price":97.0,"tgt_trigger_price":142.0,"tgt_limit_price":141.0})
    );
    r.target = 0.0;
    let e = modify_body(&b, &oco, &r).unwrap_err();
    assert!(e
        .client_message()
        .starts_with("This GTT has a stop-loss and a target leg."));
}

#[test]
fn modify_a_one_sided_leg_or_a_standalone_trigger() {
    let b = broker();
    let leg = json!({"id":"GTT-10","security_id":"2885","exchange":"NSE","segment":"EQUITY",
                     "order_type":"GTT_LIMIT","parent_order_id":"EQ-5","sl_trigger_price":"1390"});
    let r = single("NSE", "RELIANCE", PriceType::Limit);
    assert_eq!(
        modify_body(&b, &leg, &r).unwrap(),
        json!({"order_id":"GTT-10","segment":"EQUITY","algo_id":"99999","qty":1,
               "sl_trigger_price":1400.0,"sl_limit_price":1401.0})
    );
    let mut no_limit = r.clone();
    no_limit.price = 0.0;
    let e = modify_body(&b, &leg, &no_limit).unwrap_err();
    assert_eq!(
        e.client_message(),
        "A limit price is required to modify a stop-loss or target leg."
    );
    // A standalone TRIGGER, its segment from map_segment when the row has none.
    let trigger = json!({"id":"GTT-11","security_id":"3045","exchange":"NSE","segment":"",
                         "order_type":"GTT_LIMIT","tgt_trigger_price":"1420"});
    assert_eq!(
        modify_body(&b, &trigger, &r).unwrap(),
        json!({"order_id":"GTT-11","segment":"EQUITY","algo_id":"99999","qty":1,
               "trigger_price":1400.0,"trigger_limit_price":1401.0})
    );
    let mut none = r;
    none.trigger_price = 0.0;
    let e = modify_body(&b, &trigger, &none).unwrap_err();
    assert_eq!(
        e.client_message(),
        "A trigger price is required to modify a single GTT."
    );
}

fn book() -> Vec<Value> {
    json!([
        {"id":"GTT-1","security_id":"2885","exchange":"NSE","segment":"EQUITY","txn_type":"sell",
         "product":"CNC","order_type":"GTT_LIMIT","status":"SL-PENDING","requested_qty":5,
         "requested_price":"","tgt_trigger_price":"1420.0","tgt_limit_price":"1418.0",
         "created_at":"2026-10-03 10:00:00","updated_at":"2026-10-03 10:01:00"},
        {"id":"GTT-2","security_id":"51012","exchange":"NSE","segment":"DERIVATIVE","txn_type":"SELL",
         "product":"MARGIN","order_type":"OCO","status":"PENDING","requested_qty":"75",
         "requested_price":"120","sl_trigger_price":"100","sl_limit_price":"","tgt_trigger_price":"140",
         "tgt_limit_price":"139","parent_order_id":"DRV-7"},
        {"id":"GTT-3","security_id":"999","exchange":"NSE","segment":"EQUITY","name":"UNLISTED",
         "txn_type":"BUY","product":"CNC","order_type":"TRIGGER","status":"CANCELLED","requested_qty":1,
         "sl_trigger_price":"50","sl_limit_price":"51"},
        {"id":"EQ-4","security_id":"3045","exchange":"NSE","segment":"EQUITY","order_type":"GTT_LIMIT",
         "status":"SL-PENDING"},
        {"id":"GTT-5","security_id":"3045","exchange":"NSE","segment":"EQUITY","order_type":"LIMIT",
         "status":"PENDING"}
    ])
    .as_array()
    .unwrap()
    .clone()
}

#[test]
fn the_book_lists_gtt_rows_by_status() {
    let book = book();
    assert!(is_gtt_row(&book[0]) && is_gtt_row(&book[1]) && is_gtt_row(&book[2]));
    // Not GTT- ids, or not a GTT order type.
    assert!(!is_gtt_row(&book[3]) && !is_gtt_row(&book[4]));
    let b = broker();
    let active = map_gtt_book(&b, &book, false);
    assert_eq!(active.len(), 2);
    let one = &active[0];
    assert_eq!(
        (
            one.trigger_id.as_str(),
            one.trigger_type.as_str(),
            one.status.as_str(),
            one.symbol.as_str(),
            one.exchange.as_str()
        ),
        ("GTT-1", "single", "active", "RELIANCE", "NSE")
    );
    assert_eq!(one.trigger_prices, [1420.0]);
    assert_eq!(
        (
            one.legs[0].action.as_str(),
            one.legs[0].quantity,
            one.legs[0].price,
            one.legs[0].product.as_str()
        ),
        ("SELL", 5, 1418.0, "CNC")
    );
    assert_eq!(one.parent_order_id.as_deref(), Some(""));
    let two = &active[1];
    assert_eq!(
        (
            two.trigger_type.as_str(),
            two.symbol.as_str(),
            two.exchange.as_str()
        ),
        ("two-leg", "NIFTY27OCT2625000CE", "NFO")
    );
    assert_eq!(two.trigger_prices, [100.0, 140.0]);
    // A leg without its own limit takes the requested price.
    assert_eq!((two.legs[0].price, two.legs[1].price), (120.0, 139.0));
    assert_eq!(
        (two.legs[0].quantity, two.legs[0].product.as_str()),
        (75, "NRML")
    );
    assert_eq!(two.parent_order_id.as_deref(), Some("DRV-7"));
    // With history: the cancelled one too, its symbol from the row's name.
    let all = map_gtt_book(&b, &book, true);
    assert_eq!(all.len(), 3);
    assert_eq!(
        (all[2].status.as_str(), all[2].symbol.as_str()),
        ("cancelled", "UNLISTED")
    );
    assert_eq!(all[2].trigger_prices, [50.0]);
}
