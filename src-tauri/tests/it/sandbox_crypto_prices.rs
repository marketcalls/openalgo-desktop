//! A crypto price keeps every digit in the sandbox; an Indian one is reported
//! at two decimals, as before (web test/test_sandbox_crypto_prices.py,
//! openalgo#2908).
//!
//! Left out: the web's cases for a database that rounds as it saves
//! (PostgreSQL). Prices are stored here as exact text.

use crate::sandbox_support;

use openalgo_desktop_lib::sandbox::{GttRequest, ModifyRequest, Tick};
use rust_decimal::Decimal;
use sandbox_support::*;
use serde_json::{json, Value};

const T: &str = "2026-10-12 14:00:00";

fn coin(action: &str, kind: &str) -> openalgo_desktop_lib::sandbox::OrderRequest {
    req(COIN, "CRYPTO", action, 10, kind, "NRML")
}

/// Place with the market at `ltp`.
async fn at_market(
    env: &Env,
    ltp: &str,
    order: openalgo_desktop_lib::sandbox::OrderRequest,
) -> String {
    env.ltp(COIN, "CRYPTO", ltp);
    place(env, order).await
}

async fn tick(env: &Env, ltp: &str) {
    env.sb
        .on_tick(Tick::new(COIN, "CRYPTO", d(ltp)))
        .await
        .unwrap();
}

async fn fill(env: &Env, orderid: &str) -> Option<Decimal> {
    let row = env.sb.order_row(orderid).await.unwrap().unwrap();
    row.average_price
        .filter(|_| row.order_status.as_str() == "complete")
}

fn new_trigger(price: &str) -> ModifyRequest {
    ModifyRequest {
        trigger_price: Some(d(price)),
        ..ModifyRequest::default()
    }
}

async fn stop(env: &Env, ltp: &str, (trigger_at, price): (&str, &str)) -> String {
    let order = trigger(limit(coin("BUY", "SL"), price), trigger_at);
    at_market(env, ltp, order).await
}

#[tokio::test]
async fn a_crypto_stop_waits_for_its_own_trigger() {
    for (action, price, untouched, touched) in [
        ("BUY", "0.0900", "0.0812", "0.0850"),
        ("SELL", "0.0800", "0.0890", "0.0848"),
    ] {
        for kind in ["SL", "SL-M"] {
            let env = Env::at(T);
            let order = trigger(coin(action, kind), "0.0849");
            let order = if kind == "SL" {
                limit(order, price)
            } else {
                order
            };
            let id = at_market(&env, untouched, order).await;
            tick(&env, untouched).await;
            assert_eq!(fill(&env, &id).await, None, "{action} {kind}");
            tick(&env, touched).await;
            assert_eq!(fill(&env, &id).await, Some(d(touched)), "{action} {kind}");
            env.shutdown().await;
        }
    }
}

#[tokio::test]
async fn a_crypto_limit_below_the_market_rests_and_fills_at_its_price() {
    let env = Env::at(T);
    let id = at_market(&env, "0.0465", limit(coin("BUY", "LIMIT"), "0.0461")).await;
    tick(&env, "0.0462").await;
    assert_eq!(env.status(&id).await, "open");
    tick(&env, "0.0460").await;
    assert_eq!(fill(&env, &id).await, Some(d("0.0461")));
    env.shutdown().await;
}

/// Web test_a_small_change_to_a_crypto_trigger_is_a_change and
/// test_a_trigger_that_moves_within_a_cent_is_a_change
#[tokio::test]
async fn a_small_change_to_a_crypto_trigger_is_a_change() {
    let env = Env::at(T);
    let waiting = stop(&env, "0.0812", ("0.0849", "0.0900")).await;
    let moved = env.sb.modify_order(&waiting, new_trigger("0.0851")).await;
    moved.unwrap();
    tick(&env, "0.0850").await;
    assert_eq!(fill(&env, &waiting).await, None);

    for (trigger_at, ltp, changed) in [("0.0849", "0.0812", "0.0851"), ("0.08", "0.0750", "0.0811")]
    {
        let fired = stop(&env, ltp, (trigger_at, "0.0855")).await;
        tick(&env, "0.0870").await;
        assert_eq!(env.status(&fired).await, "open");
        let same = env.sb.modify_order(&fired, new_trigger(trigger_at)).await;
        same.unwrap();
        let refused = env.sb.modify_order(&fired, new_trigger(changed)).await;
        let refused = refused.unwrap_err();
        assert!(
            refused.message.contains("already triggered"),
            "{}",
            refused.message
        );
    }
    env.shutdown().await;
}

fn field(reply: impl serde::Serialize, path: &str) -> Value {
    let reply = serde_json::to_value(reply).unwrap();
    reply
        .pointer(path)
        .unwrap_or_else(|| panic!("{path} in {reply}"))
        .clone()
}

/// Web test_the_books_and_the_cost_report_show_the_price_in_full
#[tokio::test]
async fn the_books_and_the_cost_report_show_the_price_in_full() {
    let env = Env::at(T);
    let order = at_market(&env, "0.0461", limit(coin("BUY", "LIMIT"), "0.0461")).await;
    let resting = limit(trigger(coin("BUY", "SL"), "0.0512"), "0.0523");
    env.advance(1);
    at_market(&env, "0.0461", resting).await;

    let status = env.sb.order_status(&order).await.unwrap();
    assert_eq!(field(&status, "/data/average_price"), json!(0.0461));
    let book = env.sb.orderbook().await.unwrap();
    assert_eq!(field(&book, "/data/orders/0/price"), json!(0.0523));
    assert_eq!(field(&book, "/data/orders/0/trigger_price"), json!(0.0512));
    let trades = env.sb.tradebook().await.unwrap();
    assert_eq!(field(&trades, "/data/0/price"), json!(0.0461));
    assert_eq!(field(&trades, "/data/0/average_price"), json!(0.0461));
    let positions = env.sb.positionbook().await.unwrap();
    assert_eq!(field(&positions, "/data/0/average_price"), json!(0.0461));
    assert_eq!(field(&positions, "/data/0/ltp"), json!(0.0461));
    let pnl = env.sb.mypnl().await.unwrap();
    assert_eq!(
        field(&pnl, "/data/positions/0/average_price"),
        json!(0.0461)
    );
    let range = env.sb.report_range(None, None).unwrap();
    let report = env.sb.cost_report(range).await.unwrap();
    assert_eq!(field(&report, "/trades/0/price"), json!(0.0461));
    env.shutdown().await;
}

#[tokio::test]
async fn an_indian_price_is_reported_at_two_decimals_as_before() {
    let env = Env::at(T);
    env.ltp("NIFTY27OCT26FUT", "NFO", "85");
    let order = req("NIFTY27OCT26FUT", "NFO", "BUY", 65, "LIMIT", "NRML");
    place(&env, limit(order, "84.1275")).await;
    let book = env.sb.orderbook().await.unwrap();
    assert_eq!(field(&book, "/data/orders/0/price"), json!(84.13));
    env.shutdown().await;
}

/// The average of two fills far behind the eighth decimal place.
#[tokio::test]
async fn an_average_keeps_the_digits_of_a_very_small_price() {
    let env = Env::at(T);
    at_market(&env, "0.000000001", coin("BUY", "MARKET")).await;
    at_market(&env, "0.000000002", coin("BUY", "MARKET")).await;
    let row = env.sb.position_row(COIN, "CRYPTO", "NRML").await;
    assert_eq!(row.unwrap().unwrap().average_price, d("0.0000000015"));
    let book = env.sb.positionbook().await.unwrap();
    assert_eq!(field(&book, "/data/0/average_price"), json!(0.0000000015));
    env.shutdown().await;
}

/// Web test_a_crypto_gtt_fires_at_its_own_trigger
#[tokio::test]
async fn a_crypto_gtt_fires_at_its_own_trigger() {
    let env = Env::at(T);
    env.ltp(COIN, "CRYPTO", "0.0812");
    let gtt = GttRequest {
        trigger_type: "SINGLE".into(),
        symbol: COIN.into(),
        exchange: "CRYPTO".into(),
        action: "BUY".into(),
        product: "NRML".into(),
        quantity: 10.into(),
        pricetype: "LIMIT".into(),
        price: Some(d("0.0851")),
        triggerprice_tg: Some(d("0.0849")),
        ..GttRequest::default()
    };
    env.sb.place_gtt(gtt).await.unwrap();
    let book = env.sb.gtt_orderbook(None).await.unwrap();
    assert_eq!(field(&book, "/data/0/trigger_prices"), json!([0.0849]));
    assert_eq!(field(&book, "/data/0/last_price"), json!(0.0812));
    assert_eq!(field(&book, "/data/0/legs/0/price"), json!(0.0851));

    for (ltp, held) in [("0.0812", 0), ("0.0848", 0), ("0.0849", 10)] {
        tick(&env, ltp).await;
        assert_eq!(env.qty(COIN, "CRYPTO", "NRML").await, held, "{ltp}");
    }
    env.shutdown().await;
}
