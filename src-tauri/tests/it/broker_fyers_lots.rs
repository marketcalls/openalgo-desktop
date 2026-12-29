//! Fyers counts MCX and currency quantities in lots (web openalgo#2929),
//! through every way an order quantity reaches it or comes back: the real
//! app, signed in to the real adapter against a local fake Fyers.
//!
//! OpenAlgo stays in units everywhere above the adapter, so a position of
//! two lots of CRUDEOIL is 200 to a smart order, to a close and to the
//! check that looks for an order whose answer was lost, and the order that
//! leaves for Fyers says 2.

use crate::broker_support::app::App;
use crate::broker_support::{fake, sbin};
use axum::http::StatusCode;
use openalgo_desktop_lib::brokers::common::mapping::{Action, PriceType, Product};
use openalgo_desktop_lib::brokers::common::symbols::SymToken;
use openalgo_desktop_lib::brokers::fyers::{FyersBroker, FyersUrls};
use openalgo_desktop_lib::brokers::types::*;
use openalgo_desktop_lib::brokers::Broker;
use openalgo_desktop_lib::services::order_reconciler::{find_placed, Found, Unconfirmed};
use openalgo_desktop_lib::services::ui_order_service;
use openalgo_desktop_lib::strategy::dispatch::{AppGateway, OrderGateway, RunMode};
use serde_json::{json, Value};
use std::sync::Arc;

const ORDERS: &str = "/api/v3/orders/sync";
const POSITIONS: &str = "/api/v3/positions";
const GTT: &str = "/api/v3/gtt/orders/sync";
const MARGIN: &str = "/api/v3/multiorder/margin";
const CRUDE: &str = "CRUDEOIL19OCT26FUT";
const USDINR: &str = "USDINR27OCT26FUT";
const NIFTY: &str = "NIFTY27OCT26FUT";

fn contract(symbol: &str, brsymbol: &str, exchange: &str, lot_size: i32) -> SymToken {
    SymToken {
        symbol: symbol.into(),
        brsymbol: brsymbol.into(),
        name: symbol.into(),
        exchange: exchange.into(),
        brexchange: exchange.into(),
        token: brsymbol.into(),
        expiry: "27-OCT-26".into(),
        lot_size,
        instrument_type: "FUT".into(),
        ..sbin()
    }
}

/// The app signed in to a fake Fyers that accepts every order. One lot of
/// CRUDEOIL is `crude_lot` in its master.
async fn app(crude_lot: i32) -> App {
    let f = fake().await;
    f.reply(200, r#"{"s":"ok","code":1101,"id":"26100300000009"}"#);
    let app = App::open(
        f,
        |s, base| {
            // Nothing here ever leaves this computer: the feeds too.
            let nowhere = || "ws://127.0.0.1:1".to_string();
            Arc::new(FyersBroker::with_urls(
                s,
                FyersUrls {
                    api: base.to_string(),
                    public: base.to_string(),
                    hsm: nowhere(),
                    tbt: nowhere(),
                    order_ws: nowhere(),
                },
            ))
        },
        "APPID-100:access-token".into(),
        ORDERS,
    )
    .await;
    app.ctx.load_symbol_cache(vec![
        contract(CRUDE, "MCX:CRUDEOIL26OCTFUT", "MCX", crude_lot),
        contract(USDINR, "NSE:USDINR26OCTFUT", "CDS", 1000),
        contract(NIFTY, "NSE:NIFTY26OCTFUT", "NFO", 65),
        SymToken {
            brsymbol: "NSE:SBIN-EQ".into(),
            ..sbin()
        },
    ]);
    app
}

/// A net position of `lots` in CRUDEOIL, as Fyers reports it.
fn holds_crude(app: &App, lots: i64) {
    let book = json!({"s": "ok", "code": 200, "netPositions": [
        {"symbol": "MCX:CRUDEOIL26OCTFUT", "exchange": 11, "segment": 20,
         "productType": "MARGIN", "netQty": lots, "netAvg": 9000.0, "ltp": 9010.0,
         "pl": 1000.0 * lots as f64, "buyQty": lots, "buyVal": 900_000.0 * lots as f64},
    ]});
    app.fake.route(POSITIONS, 200, &book.to_string());
}

fn an_order(symbol: &str, exchange: &str, quantity: i64) -> Value {
    json!({"strategy": "lots", "symbol": symbol, "exchange": exchange, "action": "BUY",
           "product": "NRML", "pricetype": "MARKET", "quantity": quantity})
}

/// The `qty` of every order sent to Fyers, in order.
fn sent(app: &App) -> Vec<Value> {
    let bodies = app.fake.bodies_to(ORDERS);
    bodies.iter().map(|b| b["qty"].clone()).collect()
}

fn message(v: &Value) -> &str {
    v["message"].as_str().unwrap_or_default()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_kind_of_order_reaches_fyers_in_its_own_count() {
    let app = app(100).await;
    for (symbol, exchange, units) in [
        (CRUDE, "MCX", 100),
        (USDINR, "CDS", 2000),
        (NIFTY, "NFO", 65),
        ("SBIN", "NSE", 7),
    ] {
        let (status, v) = app
            .post("/api/v1/placeorder", an_order(symbol, exchange, units))
            .await;
        assert_eq!(status, StatusCode::OK, "{} {}", symbol, v);
    }
    assert_eq!(sent(&app), [1, 2, 65, 7], "placeorder");

    let leg = |symbol: &str, exchange: &str, quantity: i64| {
        json!({"symbol": symbol, "exchange": exchange, "action": "BUY", "product": "NRML",
               "pricetype": "MARKET", "quantity": quantity})
    };
    let basket = json!({"strategy": "lots", "orders": [
        leg(CRUDE, "MCX", 200),
        leg(NIFTY, "NFO", 130),
    ]});
    let (status, v) = app.post("/api/v1/basketorder", basket).await;
    assert_eq!(status, StatusCode::OK, "{}", v);
    let mut basket: Vec<i64> = sent(&app)[4..].iter().filter_map(Value::as_i64).collect();
    // The legs of a batch go out together, in either order.
    basket.sort_unstable();
    assert_eq!(basket, [2, 130], "basketorder");

    let mut split = an_order(CRUDE, "MCX", 500);
    split["splitsize"] = json!(200);
    let (status, v) = app.post("/api/v1/splitorder", split).await;
    assert_eq!(status, StatusCode::OK, "{}", v);
    // The reply keeps the units the trader asked for.
    assert_eq!(v["total_quantity"], 500, "{}", v);
    assert_eq!(sent(&app)[6..], [2, 2, 1], "splitorder");

    let mut modify = an_order(CRUDE, "MCX", 300);
    modify["orderid"] = json!("26100300000009");
    modify["pricetype"] = json!("LIMIT");
    modify["price"] = json!(9050.0);
    modify["trigger_price"] = json!(0);
    modify["disclosed_quantity"] = json!(0);
    let (status, v) = app.post("/api/v1/modifyorder", modify).await;
    assert_eq!(status, StatusCode::OK, "{}", v);
    let last = app.fake.bodies_to(ORDERS).pop().unwrap();
    assert_eq!(last["id"], "26100300000009");
    assert_eq!(
        (&last["qty"], &last["limitPrice"]),
        (&json!(3), &json!(9050.0))
    );
    app.shutdown().await;
}

/// A script that sent 1 for one lot of a commodity bought a lot before this
/// change; it is told what to send now, and Fyers hears nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_part_of_a_lot_is_refused_before_anything_is_sent() {
    let app = app(100).await;
    let (status, v) = app
        .post("/api/v1/placeorder", an_order(CRUDE, "MCX", 1))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{}", v);
    assert_eq!(
        v,
        json!({"status": "error", "message": "Quantity 1 is not a whole number of lots of CRUDEOIL19OCT26FUT. One lot is 100, so send 100 for one lot or 200 for two. This was not sent to Fyers."})
    );
    let mut modify = an_order(CRUDE, "MCX", 150);
    modify["orderid"] = json!("26100300000009");
    modify["price"] = json!(0);
    modify["trigger_price"] = json!(0);
    modify["disclosed_quantity"] = json!(0);
    let (status, v) = app.post("/api/v1/modifyorder", modify).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{}", v);
    assert!(message(&v).contains("One lot is 100"), "{}", v);
    // Each order of a split is judged on its own, as on the web.
    let mut split = an_order(CRUDE, "MCX", 100);
    split["splitsize"] = json!(50);
    let (_, v) = app.post("/api/v1/splitorder", split).await;
    for row in v["results"].as_array().unwrap() {
        assert_eq!(row["status"], "error", "{}", v);
        assert!(message(row).contains("One lot is 100"), "{}", v);
    }
    assert_eq!(app.fake.calls.lock().len(), 0, "Fyers was asked");
    app.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_smart_order_and_a_close_count_the_position_in_units() {
    let app = app(100).await;
    holds_crude(&app, 2);
    let (_, v) = app
        .post(
            "/api/v1/openposition",
            json!({"strategy": "lots", "symbol": CRUDE, "exchange": "MCX", "product": "NRML"}),
        )
        .await;
    assert_eq!(v["quantity"], 200, "{}", v);
    let (_, v) = app.post("/api/v1/positionbook", json!({})).await;
    let row = &v["data"][0];
    assert_eq!(
        (&row["quantity"], &row["pnl"]),
        (&json!(200), &json!(2000.0)),
        "{}",
        v
    );

    let smart = |target: i64| {
        let mut o = an_order(CRUDE, "MCX", 100);
        o["position_size"] = json!(target);
        o
    };
    // Already there: nothing to do.
    let (_, v) = app.post("/api/v1/placesmartorder", smart(200)).await;
    assert_eq!(app.fake.sent(ORDERS), 0, "{}", v);
    // One lot more, then out of both.
    app.post("/api/v1/placesmartorder", smart(300)).await;
    app.post("/api/v1/placesmartorder", smart(0)).await;
    let reply = ui_order_service::close_position(&app.ctx, CRUDE, "MCX", "NRML", None).await;
    assert_eq!(reply.body["status"], "success", "{}", reply.body);
    let orders: Vec<(Value, Value)> = app
        .fake
        .bodies_to(ORDERS)
        .iter()
        .map(|b| (b["side"].clone(), b["qty"].clone()))
        .collect();
    let buy = |lots: i64| (json!(1), json!(lots));
    let sell = |lots: i64| (json!(-1), json!(lots));
    assert_eq!(orders, [buy(1), sell(2), sell(2)]);

    // Close all is one request that names no quantity.
    let (status, v) = app
        .post("/api/v1/closeposition", json!({"strategy": "lots"}))
        .await;
    assert_eq!(status, StatusCode::OK, "{}", v);
    assert_eq!(app.fake.bodies_to(POSITIONS), [json!({"exit_all": 1})]);
    app.shutdown().await;
}

/// A master without the lot size: the size of the position is not known, so
/// no order is made from it. Close all needs no size and still works.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_position_of_unknown_lot_size_is_not_traded_on() {
    let app = app(0).await;
    holds_crude(&app, 2);
    let mut smart = an_order(CRUDE, "MCX", 100);
    smart["position_size"] = json!(0);
    let (status, v) = app.post("/api/v1/placesmartorder", smart).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{}", v);
    assert!(message(&v).contains("does not know its lot size"), "{}", v);
    let (status, v) = app
        .post("/api/v1/placeorder", an_order(CRUDE, "MCX", 100))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{}", v);
    assert!(message(&v).contains("is not known"), "{}", v);
    assert_eq!(app.fake.sent(ORDERS), 0);
    let (status, v) = app
        .post("/api/v1/closeposition", json!({"strategy": "lots"}))
        .await;
    assert_eq!(status, StatusCode::OK, "{}", v);
    assert_eq!(app.fake.bodies_to(POSITIONS), [json!({"exit_all": 1})]);
    app.shutdown().await;
}

/// The check that looks for an order whose answer was lost compares units:
/// it finds the order in the book Fyers counts in lots, with its fill.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_order_whose_answer_was_lost_is_found_in_the_book() {
    let app = app(100).await;
    let book = json!({"s": "ok", "code": 200, "orderBook": [
        {"id": "26100300000012", "symbol": "MCX:CRUDEOIL26OCTFUT", "exchange": 11, "segment": 20,
         "side": 1, "type": 2, "status": 2, "qty": 2, "filledQty": 2, "remainingQuantity": 0,
         "tradedPrice": 9001.0, "productType": "MARGIN", "orderDateTime": "03-Oct-2026 09:42:05"},
    ]});
    app.fake.route("/api/v3/orders", 200, &book.to_string());
    let gateway = AppGateway::new(Arc::downgrade(&app.ctx));
    let rows = gateway.order_book_rows(RunMode::Live).await.unwrap();
    let placed = Unconfirmed {
        symbol: CRUDE,
        exchange: "MCX",
        action: "BUY",
        quantity: 200,
        product: Some("NRML"),
        placed_at: Some(app.ctx.now()),
        pricetype: Some("MARKET"),
        ..Default::default()
    };
    match find_placed(&rows, &placed, &|_| false, false) {
        Found::Order(o) => assert_eq!(
            (o.order_id.as_str(), o.filled_quantity),
            ("26100300000012", 200)
        ),
        other => panic!("the order was not found: {:?} in {:?}", other, rows),
    }
    // The order status a strategy follows its fill by, with the average of
    // its two trades.
    let fill = |price: f64| {
        json!({"symbol": "MCX:CRUDEOIL26OCTFUT", "exchange": 11, "segment": 20, "side": 1,
               "productType": "MARGIN", "tradedQty": 1, "tradePrice": price,
               "tradeValue": price * 100.0, "orderNumber": "26100300000012"})
    };
    let trades = json!({"s": "ok", "code": 200, "tradeBook": [fill(9000.0), fill(9002.0)]});
    app.fake
        .route("/api/v3/tradebook", 200, &trades.to_string());
    let (_, v) = app
        .post(
            "/api/v1/orderstatus",
            json!({"strategy": "lots", "orderid": "26100300000012"}),
        )
        .await;
    assert_eq!(v["data"]["quantity"], 200, "{}", v);
    assert_eq!(v["data"]["average_price"], 9001.0, "{}", v);
    app.shutdown().await;
}

/// A fill of one lot that Fyers gave as 100: its size is in doubt, so no
/// strategy is told of it, and the trader reads why and what to do.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_fill_of_doubtful_size_reaches_no_strategy() {
    let app = app(100).await;
    let book = json!({"s": "ok", "code": 200, "orderBook": [
        {"id": "26100300000012", "symbol": "MCX:CRUDEOIL26OCTFUT", "exchange": 11, "segment": 20,
         "side": 1, "type": 2, "status": 2, "qty": 1, "filledQty": 100, "remainingQuantity": 0,
         "tradedPrice": 9001.0, "productType": "MARGIN", "orderDateTime": "03-Oct-2026 09:42:05"},
    ]});
    app.fake.route("/api/v3/orders", 200, &book.to_string());
    let why = "Fyers reports more filled on order 26100300000012 (CRUDEOIL19OCT26FUT) than was ordered, so OpenAlgo cannot tell how much was traded and does not show the order book. A strategy that placed this order may have no stop on it. Check the position in the Fyers app, and close it there if you need to.";
    let gateway = AppGateway::new(Arc::downgrade(&app.ctx));
    let rows = gateway.order_book_rows(RunMode::Live).await;
    assert_eq!(rows.unwrap_err(), why);
    let status = gateway.order_status(RunMode::Live, "26100300000012").await;
    assert_eq!((status.ok, status.error.as_deref()), (false, Some(why)));
    let (status, v) = app.post("/api/v1/orderbook", json!({})).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{}", v);
    assert_eq!(message(&v), why);
    app.shutdown().await;
}

#[tokio::test]
async fn gtt_and_margin_requests_carry_lots_or_are_not_sent() {
    let f = fake().await;
    f.reply(
        200,
        r#"{"s":"ok","code":1101,"id":"25100300000009","data":{"margin_new_order":131000.0}}"#,
    );
    let symbols = openalgo_desktop_lib::brokers::common::symbols::SymbolResolver::new();
    symbols.load(vec![
        contract(CRUDE, "MCX:CRUDEOIL26OCTFUT", "MCX", 100),
        contract(NIFTY, "NSE:NIFTY26OCTFUT", "NFO", 65),
    ]);
    let b = FyersBroker::with_urls(
        symbols,
        FyersUrls {
            api: f.base.clone(),
            ..FyersUrls::default()
        },
    );
    let auth = AuthToken::new("APPID-100:access-token");
    let gtt = |quantity: i64| GttRequest {
        key: QuoteKey::new("MCX", CRUDE),
        trigger_type: GttTriggerType::Oco,
        action: Action::Sell,
        product: Product::Nrml,
        quantity,
        pricetype: PriceType::Limit,
        price: 0.0,
        trigger_price: 0.0,
        triggerprice_sl: 8900.0,
        stoploss: 8890.0,
        triggerprice_tg: 9200.0,
        target: 9190.0,
        last_price: None,
        expires_at: None,
        strategy: None,
    };
    let leg = |symbol: &str, exchange: &str, quantity: i64| MarginLeg {
        key: QuoteKey::new(exchange, symbol),
        action: Action::Buy,
        quantity,
        product: Product::Nrml,
        pricetype: PriceType::Market,
        price: 0.0,
        trigger_price: 0.0,
    };
    // A part of a lot: the whole basket's margin is refused, not that of
    // the legs that are left.
    let nifty = leg(NIFTY, "NFO", 65);
    let refused = [
        b.place_gtt(&auth, &gtt(150)).await.err(),
        b.modify_gtt(&auth, "25100300000009", &gtt(150)).await.err(),
        b.calculate_margin(&auth, &[nifty.clone(), leg(CRUDE, "MCX", 150)])
            .await
            .err(),
    ];
    for e in refused {
        let e = e.expect("a part of a lot is refused");
        assert_eq!(e.code(), "VALIDATION_ERROR");
        assert!(e.client_message().contains("One lot is 100"), "{}", e);
    }
    assert!(f.calls.lock().is_empty(), "Fyers was asked");

    b.place_gtt(&auth, &gtt(200)).await.unwrap();
    b.modify_gtt(&auth, "25100300000009", &gtt(300))
        .await
        .unwrap();
    let legs: Vec<(Value, Value)> = f
        .bodies_to(GTT)
        .iter()
        .map(|b| {
            let leg = |n: &str| b["orderInfo"][n]["qty"].clone();
            (leg("leg1"), leg("leg2"))
        })
        .collect();
    assert_eq!(legs, [(json!(2), json!(2)), (json!(3), json!(3))]);

    let m = b
        .calculate_margin(&auth, &[nifty, leg(CRUDE, "MCX", 100)])
        .await
        .unwrap();
    assert_eq!(m.total_margin_required, 131_000.0);
    let data = f.bodies_to(MARGIN)[0]["data"].clone();
    assert_eq!((&data[0]["qty"], &data[1]["qty"]), (&json!(65), &json!(1)));
}
