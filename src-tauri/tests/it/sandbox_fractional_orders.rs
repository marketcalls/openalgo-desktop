//! An order for a fraction of a coin through `/api/v1` in analyzer mode (web
//! test/test_sandbox_fractional_quantities.py, openalgo#2908).

use crate::api_v1_support::{master, H};
use crate::sandbox_support::HUNDREDTHS;

use openalgo_desktop_lib::agent::tools::orders;
use openalgo_desktop_lib::brokers::common::symbols::SymToken;
use openalgo_desktop_lib::brokers::types::{MasterContract, Quote};
use openalgo_desktop_lib::events::Event;
use openalgo_desktop_lib::quantity::Quantity;
use openalgo_desktop_lib::services::{gtt_service, order_service, Route};
use serde_json::{json, Value};

/// The app in analyzer mode, with a crypto contract in lots of 0.01.
async fn app() -> H {
    let h = H::new().await;
    let coin = SymToken {
        symbol: HUNDREDTHS.into(),
        brsymbol: HUNDREDTHS.into(),
        name: "LEDGERCO".into(),
        exchange: "CRYPTO".into(),
        brexchange: "CRYPTO".into(),
        token: "9990011".into(),
        expiry: "28-DEC-27".into(),
        strike: 0.0,
        lot_size: 1,
        instrument_type: "FUT".into(),
        tick_size: 0.0001,
    };
    let mut rows = master();
    rows.push(coin);
    let mut listed = MasterContract::new(rows);
    listed.lot_sizes.insert("9990011".into(), 0.01);
    h.ctx.symbols.load_master(listed);
    h.mock.set_quote(Quote {
        symbol: HUNDREDTHS.into(),
        exchange: "CRYPTO".into(),
        ltp: 100.0,
        close: 100.0,
        ..Quote::default()
    });
    h.analyze(true);
    h
}

fn order(extra: Value) -> Value {
    let mut body = json!({"strategy": "test", "symbol": HUNDREDTHS, "exchange": "CRYPTO",
        "action": "BUY", "pricetype": "MARKET", "product": "NRML"});
    for (key, value) in extra.as_object().unwrap() {
        body[key] = value.clone();
    }
    body
}

async fn post(h: &H, endpoint: &str, body: Value) -> (u16, Value) {
    let path = format!("/api/v1/{endpoint}");
    let (status, reply) = h.post(&path, h.with_key(body)).await;
    (status.as_u16(), reply)
}

/// What is held, as `openposition` answers it.
async fn held(h: &H) -> Value {
    let ask = json!({"strategy": "test", "symbol": HUNDREDTHS, "exchange": "CRYPTO",
        "product": "NRML"});
    post(h, "openposition", ask).await.1["quantity"].clone()
}

/// The sizes of the orders announced as placed.
async fn announced(h: &H) -> Vec<Quantity> {
    for _ in 0..200 {
        let sizes: Vec<Quantity> = h
            .recorder
            .events
            .lock()
            .iter()
            .filter_map(|event| match &**event {
                Event::OrderPlaced { quantity, .. } => Some(*quantity),
                _ => None,
            })
            .collect();
        if !sizes.is_empty() {
            return sizes;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    Vec::new()
}

fn size(text: &str) -> Quantity {
    Quantity::read(&json!(text)).unwrap()
}

/// Web test_the_reported_order_goes_through_the_api_and_is_announced
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_order_for_a_fraction_goes_through_and_is_announced() {
    let h = app().await;
    let (status, reply) = post(&h, "placeorder", order(json!({"quantity": 0.01}))).await;
    assert_eq!(status, 200, "{reply}");
    assert_eq!(held(&h).await, json!(0.01));
    assert_eq!(announced(&h).await, [size("0.01")]);
    h.shutdown().await;
}

/// Web test_a_smart_order_for_a_fraction_is_announced_with_it. The agent's
/// approval card counts the fraction held too.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_smart_order_for_a_fraction_is_announced_with_it() {
    let h = app().await;
    let body = order(json!({"quantity": 0.25, "position_size": 0.5}));
    let (status, reply) = post(&h, "placesmartorder", body).await;
    assert_eq!(status, 200, "{reply}");
    assert_eq!(held(&h).await, json!(0.5));
    assert_eq!(announced(&h).await, [size("0.25")]);

    let target = order(json!({"quantity": 0, "position_size": 1}));
    let args = target.as_object().cloned().unwrap();
    assert_eq!(
        orders::smart_order_preview(&h.ctx, "trader", None, args).await,
        json!({"held": 0.5, "target": 1, "action": "BUY", "quantity": 0.5})
    );
    h.shutdown().await;
}

/// Web test_what_is_no_quantity_is_refused_in_plain_words_by_every_order.
/// What JSON cannot write (NaN, infinity) arrives as text.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_is_no_quantity_is_refused_in_plain_words_by_every_order() {
    let h = app().await;
    let resting = order(json!({"quantity": 2, "pricetype": "LIMIT", "price": 90.0}));
    let (status, reply) = post(&h, "placeorder", resting).await;
    assert_eq!(status, 200, "{reply}");
    let orderid = reply["orderid"].as_str().unwrap().to_string();
    let before = h.ctx.sandbox.order_row(&orderid).await.unwrap();

    for quantity in [
        json!("nan"),
        json!("inf"),
        json!("-inf"),
        json!("1e30"),
        json!(1e30),
        json!(1_000_000_000_000_000_i64),
        json!("1e999999999"),
        json!("0.1234567890123456"),
    ] {
        let sized = order(json!({"quantity": quantity, "position_size": 1,
            "price": 0.0, "trigger_price": 0.0}));
        let target = order(json!({"quantity": 1, "position_size": quantity}));
        let modify = order(json!({"quantity": quantity, "orderid": orderid,
            "pricetype": "LIMIT", "price": 90.0, "trigger_price": 0.0}));
        let gtt = order(json!({"quantity": quantity, "trigger_type": "SINGLE",
            "pricetype": "LIMIT", "price": 111.0, "triggerprice_tg": 110.0}));
        for (name, refused) in [
            (
                "order",
                order_service::place_order(&h.ctx, &sized, Route::API).await,
            ),
            (
                "smart order",
                order_service::place_smart_order(&h.ctx, &sized, Route::API).await,
            ),
            (
                "target",
                order_service::place_smart_order(&h.ctx, &target, Route::API).await,
            ),
            (
                "modify",
                order_service::modify_order(&h.ctx, &modify, Route::API).await,
            ),
            ("GTT", gtt_service::place_gtt(&h.ctx, &gtt).await),
        ] {
            assert_eq!(refused.status, 400, "{name} {quantity}: {}", refused.body);
            assert!(
                refused.message().contains("at most 15 digits"),
                "{name} {quantity}: {}",
                refused.body
            );
        }
    }
    assert_eq!(h.ctx.sandbox.order_row(&orderid).await.unwrap(), before);
    assert_eq!(held(&h).await, json!(0));
    h.shutdown().await;
}

/// Web test_a_split_order_refuses_a_sandbox_fraction and
/// test_a_split_order_of_whole_coins_places_each_part
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_split_takes_whole_coins_only() {
    let h = app().await;
    for quantity in [0.5, 1.5] {
        let body = order(json!({"quantity": quantity, "splitsize": 1}));
        let (status, reply) = post(&h, "splitorder", body).await;
        assert_eq!(status, 400, "{reply}");
        assert_eq!(reply["message"], "A split order takes a whole quantity");
    }
    assert_eq!(held(&h).await, json!(0));

    let body = order(json!({"quantity": 3, "splitsize": 2}));
    let (status, reply) = post(&h, "splitorder", body).await;
    assert_eq!(status, 200, "{reply}");
    let parts = reply["results"].as_array().unwrap();
    let sizes: Vec<&Value> = parts.iter().map(|part| &part["quantity"]).collect();
    assert_eq!(sizes, [&json!(2), &json!(1)]);
    assert_eq!(held(&h).await, json!(3));
    h.shutdown().await;
}
