//! What every resting order, GTT and position holds in used margin, through
//! placing, changing, filling and cancelling (web
//! test/test_sandbox_margin_ledger.py, openalgo#2891).
//!
//! Left out: the web's cases for a second thread or process that writes
//! between two statements. Every change here is one transaction behind one
//! connection, so there is no such moment.

use crate::sandbox_support;

use openalgo_desktop_lib::sandbox::{GttRequest, ModifyRequest, SbResult, Tick};
use rust_decimal::Decimal;
use sandbox_support::*;

const CAPITAL: &str = "10000000";

/// Two in the afternoon, when intraday orders are taken.
fn account() -> Env {
    Env::at("2026-10-12 14:00:00")
}

/// Place a limit order with the market at `ltp`; `what` is the symbol, its
/// exchange and the product.
async fn order(
    env: &Env,
    what: (&str, &str, &str),
    (action, quantity, price): (&str, i64, &str),
    ltp: &str,
) -> String {
    let (symbol, exchange, product) = what;
    env.ltp(symbol, exchange, ltp);
    let r = req(symbol, exchange, action, quantity, "LIMIT", product);
    place(env, limit(r, price)).await
}

const RELIANCE: (&str, &str, &str) = ("RELIANCE", "NSE", "MIS");
const RELIANCE_CNC: (&str, &str, &str) = ("RELIANCE", "NSE", "CNC");
const ZEEL: (&str, &str, &str) = ("ZEEL", "NSE", "MIS");

/// A limit order the market already meets, so it fills at `price`.
async fn trade(
    env: &Env,
    what: (&str, &str, &str),
    (action, quantity, price): (&str, i64, &str),
) -> String {
    let id = order(env, what, (action, quantity, price), price).await;
    assert_eq!(env.status(&id).await, "complete");
    id
}

async fn tick(env: &Env, ltp: &str) {
    env.sb
        .on_tick(Tick::new("RELIANCE", "NSE", d(ltp)))
        .await
        .unwrap();
}

async fn change(env: &Env, orderid: &str, m: ModifyRequest) -> SbResult<()> {
    env.sb.modify_order(orderid, m).await.map(drop)
}

fn quantity(q: i64) -> ModifyRequest {
    ModifyRequest {
        quantity: Some(q),
        ..ModifyRequest::default()
    }
}

fn price(p: &str) -> ModifyRequest {
    ModifyRequest {
        price: Some(d(p)),
        ..ModifyRequest::default()
    }
}

/// Signed quantity of a position and the margin it holds.
async fn held(env: &Env, (symbol, exchange, product): (&str, &str, &str)) -> (i64, Decimal) {
    let row = env.sb.position_row(symbol, exchange, product).await;
    let row = row.unwrap().unwrap();
    (row.quantity, row.margin_blocked)
}

/// Used margin is exactly this, and no money appeared or went missing.
async fn assert_books(env: &Env, used: &str, realized: &str) {
    let funds = env.sb.funds_row().await.unwrap().unwrap();
    assert_eq!(funds.used_margin, d(used), "used margin");
    assert_eq!(funds.realized_pnl, d(realized), "realized P&L");
    assert_eq!(
        funds.available_balance + funds.used_margin,
        d(CAPITAL) + d(realized)
    );
    env.assert_margin_consistent().await;
}

/// Web test_a_fill_elsewhere_leaves_a_resting_order_its_margin
#[tokio::test]
async fn a_fill_elsewhere_leaves_a_resting_order_its_margin() {
    for (kind, reserved, after) in [("LIMIT", "1000", "1200"), ("SL", "1010", "1210")] {
        let env = account();
        let resting = if kind == "SL" {
            env.ltp("RELIANCE", "NSE", "100");
            let r = req("RELIANCE", "NSE", "BUY", 50, "SL", "MIS");
            place(&env, limit(trigger(r, "101"), "102")).await
        } else {
            order(&env, RELIANCE, ("BUY", 50, "100"), "110").await
        };
        assert_books(&env, reserved, "0").await;

        trade(&env, ZEEL, ("BUY", 10, "100")).await;
        assert_books(&env, after, "0").await;

        env.sb.cancel_order(&resting).await.unwrap();
        assert_books(&env, "200", "0").await;
        env.shutdown().await;
    }
}

/// Web test_reservations_of_the_same_amount_are_each_counted
#[tokio::test]
async fn reservations_of_the_same_amount_are_each_counted() {
    let env = account();
    let first = order(&env, RELIANCE, ("BUY", 50, "100"), "110").await;
    order(&env, RELIANCE, ("BUY", 50, "100"), "110").await;
    trade(&env, ZEEL, ("BUY", 50, "100")).await;
    assert_books(&env, "3000", "0").await;

    env.sb.cancel_order(&first).await.unwrap();
    assert_books(&env, "2000", "0").await;
    env.shutdown().await;
}

/// Web test_orders_gtts_and_positions_are_counted_together
#[tokio::test]
async fn orders_gtts_and_positions_are_counted_together() {
    let env = account();
    order(&env, RELIANCE, ("BUY", 50, "100"), "110").await;
    env.sb
        .place_gtt(GttRequest {
            trigger_type: "SINGLE".into(),
            symbol: "RELIANCE".into(),
            exchange: "NSE".into(),
            action: "BUY".into(),
            product: "CNC".into(),
            quantity: 10,
            pricetype: "LIMIT".into(),
            price: Some(d("90")),
            triggerprice_sl: Some(d("90")),
            ..GttRequest::default()
        })
        .await
        .unwrap();
    trade(&env, ZEEL, ("BUY", 10, "100")).await;
    assert_books(&env, "2100", "0").await;
    env.shutdown().await;
}

/// Web test_a_reversal_holds_the_margin_of_the_quantity_it_opens
#[tokio::test]
async fn a_reversal_holds_the_margin_of_the_quantity_it_opens() {
    let future = "NIFTY27OCT26FUT";
    let option = "NIFTY27OCT2625000CE";
    for (opening, closing) in [("BUY", "SELL"), ("SELL", "BUY")] {
        for (what, unit, margin) in [
            (RELIANCE, 50, "1000"),
            ((future, "NFO", "NRML"), 65, "650"),
            ((future, "NFO", "MIS"), 65, "650"),
            ((option, "NFO", "NRML"), 65, "6500"),
            ((option, "NFO", "MIS"), 65, "6500"),
        ] {
            let env = account();
            trade(&env, what, (opening, 2 * unit, "100")).await;
            trade(&env, what, (closing, 3 * unit, "100")).await;
            let quantity = if closing == "BUY" { unit } else { -unit };
            assert_eq!(held(&env, what).await, (quantity, d(margin)), "{what:?}");
            assert_books(&env, margin, "0").await;
            env.shutdown().await;
        }
    }
}

/// Web test_a_partial_close_frees_the_closed_share
#[tokio::test]
async fn a_partial_close_frees_the_closed_share() {
    let env = account();
    trade(&env, RELIANCE, ("BUY", 100, "100")).await;
    trade(&env, RELIANCE, ("SELL", 40, "110")).await;
    assert_eq!(held(&env, RELIANCE).await, (60, d("1200")));
    assert_books(&env, "1200", "400").await;
    env.shutdown().await;
}

// ---------------------------------------------------------------------------
// The position changes while an order rests
// ---------------------------------------------------------------------------

/// Web test_an_exit_whose_position_went_away_takes_the_margin_it_now_needs
#[tokio::test]
async fn an_exit_whose_position_went_away_takes_the_margin_it_now_needs() {
    let env = account();
    trade(&env, RELIANCE, ("BUY", 100, "100")).await;
    order(&env, RELIANCE, ("SELL", 150, "110"), "100").await;
    assert_books(&env, "3100", "0").await;

    trade(&env, RELIANCE, ("SELL", 100, "100")).await;
    assert_books(&env, "1100", "0").await;
    tick(&env, "110").await;

    assert_eq!(held(&env, RELIANCE).await, (-150, d("3300")));
    assert_books(&env, "3300", "0").await;
    env.shutdown().await;
}

/// Web test_an_exit_whose_position_grew_gives_its_margin_back
#[tokio::test]
async fn an_exit_whose_position_grew_gives_its_margin_back() {
    let env = account();
    trade(&env, RELIANCE, ("BUY", 100, "100")).await;
    order(&env, RELIANCE, ("SELL", 150, "110"), "100").await;
    trade(&env, RELIANCE, ("BUY", 50, "100")).await;
    tick(&env, "110").await;

    assert_eq!(held(&env, RELIANCE).await, (0, Decimal::ZERO));
    assert_books(&env, "0", "1500").await;
    env.shutdown().await;
}

/// Web test_two_exits_resting_against_one_position_open_only_the_second
#[tokio::test]
async fn two_exits_resting_against_one_position_open_only_the_second() {
    let env = account();
    trade(&env, RELIANCE, ("BUY", 100, "100")).await;
    let first = order(&env, RELIANCE, ("SELL", 100, "110"), "100").await;
    let second = order(&env, RELIANCE, ("SELL", 100, "120"), "100").await;
    assert_books(&env, "2000", "0").await;

    tick(&env, "110").await;
    assert_eq!(env.status(&first).await, "complete");
    assert_books(&env, "0", "1000").await;
    tick(&env, "120").await;
    assert_eq!(env.status(&second).await, "complete");

    assert_eq!(held(&env, RELIANCE).await, (-100, d("2400")));
    assert_books(&env, "2400", "1000").await;
    env.shutdown().await;
}

/// A position takes what its quantity needs, not all its order reserved: an
/// order an earlier version let a trader cut to fewer shares still held the
/// margin of the first quantity.
#[tokio::test]
async fn a_fill_gives_back_what_its_order_reserved_beyond_its_need() {
    let env = account();
    trade(&env, RELIANCE, ("BUY", 10, "100")).await;
    order(&env, RELIANCE, ("BUY", 100, "90"), "100").await;
    assert_books(&env, "2000", "0").await;
    let cut = "UPDATE sandbox_orders SET quantity = 10, pending_quantity = 10
               WHERE order_status = 'open'";
    env.sb.db().with_conn(|c| c.execute_batch(cut)).unwrap();

    tick(&env, "90").await;
    assert_eq!(held(&env, RELIANCE).await, (20, d("380")));
    assert_books(&env, "380", "0").await;
    env.shutdown().await;
}

// ---------------------------------------------------------------------------
// Modify, cancel and reject
// ---------------------------------------------------------------------------

/// Web test_a_modified_order_reserves_what_it_now_needs
#[tokio::test]
async fn a_modified_order_reserves_what_it_now_needs() {
    let env = account();
    let resting = order(&env, RELIANCE, ("BUY", 50, "100"), "110").await;
    let both = ModifyRequest {
        price: Some(d("100")),
        ..quantity(10)
    };
    for (m, used) in [
        (quantity(100), "2000"),
        (price("90"), "1800"),
        (both, "200"),
    ] {
        change(&env, &resting, m).await.unwrap();
        assert_books(&env, used, "0").await;
    }
    env.sb.cancel_order(&resting).await.unwrap();
    assert_books(&env, "0", "0").await;
    env.shutdown().await;
}

/// A stop's margin follows its trigger, as when it was placed.
#[tokio::test]
async fn a_moved_trigger_moves_the_margin() {
    let env = account();
    env.ltp("RELIANCE", "NSE", "110");
    let r = req("RELIANCE", "NSE", "BUY", 50, "SL", "MIS");
    let stop = place(&env, limit(trigger(r, "130"), "131")).await;
    assert_books(&env, "1300", "0").await;
    let m = ModifyRequest {
        trigger_price: Some(d("120")),
        ..price("121")
    };
    change(&env, &stop, m).await.unwrap();
    assert_books(&env, "1200", "0").await;
    env.shutdown().await;
}

/// Web test_a_change_the_balance_cannot_cover_is_refused_whole
#[tokio::test]
async fn a_change_the_balance_cannot_cover_is_refused_whole() {
    let env = account();
    let resting = order(&env, RELIANCE, ("BUY", 50, "100"), "110").await;
    let refused = change(&env, &resting, quantity(10_000_000)).await;
    let refused = refused.unwrap_err();
    assert_eq!(refused.http_status, 400);
    assert_eq!(
        refused.message,
        "Insufficient funds. Required: \u{20b9}199999000.00. The order is unchanged."
    );
    let row = env.sb.order_row(&resting).await.unwrap().unwrap();
    assert_eq!(row.quantity, 50);
    assert_books(&env, "1000", "0").await;
    env.shutdown().await;
}

/// Web test_a_delivery_sale_cannot_be_raised_past_the_shares_held
#[tokio::test]
async fn a_delivery_sale_cannot_be_raised_past_the_shares_held() {
    let env = account();
    trade(&env, RELIANCE_CNC, ("BUY", 100, "100")).await;
    let resting = order(&env, RELIANCE_CNC, ("SELL", 50, "110"), "100").await;

    let refused = change(&env, &resting, quantity(101)).await.unwrap_err();
    assert_eq!(refused.http_status, 400);
    assert_eq!(
        refused.message,
        "Cannot sell 101 shares of RELIANCE in CNC. Only 100 shares available (Position: 100, Holdings: 0). The order is unchanged."
    );
    let row = env.sb.order_row(&resting).await.unwrap().unwrap();
    assert_eq!(row.quantity, 50);

    let both = ModifyRequest {
        price: Some(d("112")),
        ..quantity(100)
    };
    change(&env, &resting, both).await.unwrap();
    let row = env.sb.order_row(&resting).await.unwrap().unwrap();
    assert_eq!((row.quantity, row.price), (100, Some(d("112"))));
    assert_books(&env, "10000", "0").await;
    env.shutdown().await;
}

/// Web test_a_modify_to_a_quantity_that_cannot_be_ordered_changes_nothing
/// (a size that is not a number at all is refused before the sandbox).
#[tokio::test]
async fn a_modify_to_a_quantity_that_cannot_be_ordered_changes_nothing() {
    let env = account();
    let resting = order(&env, RELIANCE, ("BUY", 50, "100"), "110").await;
    let before = env.sb.order_row(&resting).await.unwrap();
    for q in [0, -50] {
        let both = ModifyRequest {
            price: Some(d("99")),
            ..quantity(q)
        };
        assert_eq!(
            change(&env, &resting, both).await.unwrap_err().http_status,
            400
        );
        assert_eq!(env.sb.order_row(&resting).await.unwrap(), before);
    }
    assert_books(&env, "1000", "0").await;
    env.shutdown().await;
}

// ---------------------------------------------------------------------------
// The order book shows whatever still holds margin
// ---------------------------------------------------------------------------

/// Web test_an_order_resting_from_an_earlier_day_is_listed_and_cancelled_with_the_rest
#[tokio::test]
async fn an_order_resting_from_an_earlier_day_is_listed_and_cancelled_with_the_rest() {
    let env = account();
    let resting = order(&env, RELIANCE_CNC, ("BUY", 100, "100"), "110").await;
    let r = req("RELIANCE", "NSE", "BUY", 10, "SL", "CNC");
    let stop = place(&env, limit(trigger(r, "120"), "121")).await;
    trade(&env, ZEEL, ("BUY", 10, "100")).await;
    let old = "UPDATE sandbox_orders SET order_timestamp = '2026-08-13 14:00:00.000000'";
    env.sb.db().with_conn(|c| c.execute_batch(old)).unwrap();

    let book = env.sb.orderbook().await.unwrap().data;
    let listed: Vec<_> = book.orders.iter().map(|o| o.orderid.as_str()).collect();
    assert_eq!(listed, [stop.as_str(), resting.as_str()]);
    assert_eq!(book.orders[1].timestamp, "2026-08-13 14:00:00");
    assert_eq!(book.statistics.total_open_orders, 2);
    assert_eq!(book.statistics.total_completed_orders, 0);

    let reply = env.sb.cancel_all_orders().await.unwrap();
    assert_eq!(reply.canceled_orders, [stop, resting]);
    assert!(reply.failed_cancellations.is_empty());
    assert_books(&env, "200", "0").await;
    assert!(env.sb.orderbook().await.unwrap().data.orders.is_empty());
    env.shutdown().await;
}

/// Web test_a_reservation_is_a_whole_number_of_paisa and
/// test_a_reservation_below_one_paisa_can_be_cancelled
#[tokio::test]
async fn a_reservation_is_a_whole_number_of_paisa() {
    let env = account();
    let resting = order(&env, RELIANCE, ("BUY", 1, "100.07"), "110").await;
    assert_books(&env, "20.01", "0").await;
    env.sb.cancel_order(&resting).await.unwrap();

    let coin = ("BTCUSD.P", "CRYPTO", "NRML");
    let resting = order(&env, coin, ("BUY", 1, "0.03"), "1").await;
    env.sb.cancel_order(&resting).await.unwrap();
    assert_books(&env, "0", "0").await;
    env.shutdown().await;
}

/// Web test_a_fill_keeps_the_margin_of_a_price_finer_than_a_paisa
#[tokio::test]
async fn a_fill_keeps_the_margin_of_a_price_finer_than_a_paisa() {
    let env = account();
    order(&env, RELIANCE, ("BUY", 1000, "100.124"), "110").await;
    assert_books(&env, "20024.80", "0").await;
    tick(&env, "100").await;
    assert_eq!(held(&env, RELIANCE).await, (1000, d("20024.80")));
    assert_books(&env, "20024.80", "0").await;
    env.shutdown().await;
}

/// Web test_a_rejected_fill_gives_its_margin_back
#[tokio::test]
async fn a_rejected_fill_gives_its_margin_back() {
    let env = account();
    let resting = order(&env, RELIANCE, ("BUY", 50, "100"), "110").await;
    let refuse = "CREATE TRIGGER refuse BEFORE INSERT ON sandbox_positions
                  BEGIN SELECT RAISE(ABORT, 'no position for you'); END;";
    env.sb.db().with_conn(|c| c.execute_batch(refuse)).unwrap();
    tick(&env, "100").await;
    assert_eq!(env.status(&resting).await, "rejected");
    assert!(env.sb.tradebook().await.unwrap().data.is_empty());
    assert_books(&env, "0", "0").await;
    env.shutdown().await;
}
