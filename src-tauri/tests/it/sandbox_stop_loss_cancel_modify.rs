//! Stop-loss orders resting in the sandbox can be modified and cancelled
//! (web test/test_sandbox_stop_loss_cancel_modify.py, openalgo 1573abdb0).
//!
//! An SL or SL-M order whose trigger has not been touched is held as
//! `trigger pending`. The single cancel and modify paths accepted it, but
//! the web's Cancel All matched the status spelt with an underscore, which
//! the sandbox never stores, so it reported success and left every
//! stop-loss order working. The desktop's Cancel All always took both.
//! RELIANCE NSE CNC, quantity 10, the market at 2600, as the web's.

use crate::sandbox_support;

use openalgo_desktop_lib::sandbox::ModifyRequest;
use sandbox_support::*;

const T: &str = "2026-12-01 10:00:00";

/// A sandbox with the market at 2600: a BUY limit at 2500 rests in the
/// regular book and a BUY stop with its trigger above 2600 waits.
fn market() -> Env {
    let env = Env::at(T);
    env.ltp("RELIANCE", "NSE", "2600");
    env
}

async fn buy(env: &Env, price_type: &str, price: Option<&str>, trigger_at: Option<&str>) -> String {
    let mut r = req("RELIANCE", "NSE", "BUY", 10, price_type, "CNC");
    if let Some(p) = price {
        r = limit(r, p);
    }
    if let Some(t) = trigger_at {
        r = trigger(r, t);
    }
    place(env, r).await
}

async fn sl_m(env: &Env) -> String {
    buy(env, "SL-M", None, Some("2700")).await
}

async fn sl(env: &Env) -> String {
    buy(env, "SL", Some("2710"), Some("2700")).await
}

async fn limit_order(env: &Env) -> String {
    buy(env, "LIMIT", Some("2500"), None).await
}

/// Web test_an_untriggered_stop_rests_as_trigger_pending
#[tokio::test]
async fn an_untriggered_stop_rests_as_trigger_pending() {
    let env = market();
    let (sl_m, sl, limit) = (sl_m(&env).await, sl(&env).await, limit_order(&env).await);
    assert_eq!(env.status(&sl_m).await, "trigger pending");
    assert_eq!(env.status(&sl).await, "trigger pending");
    assert_eq!(env.status(&limit).await, "open");
    env.shutdown().await;
}

/// Web test_a_trigger_pending_sl_m_order_can_be_modified
#[tokio::test]
async fn a_trigger_pending_sl_m_order_can_be_modified() {
    let env = market();
    let target = sl_m(&env).await;
    env.sb
        .modify_order(
            &target,
            ModifyRequest {
                quantity: Some(20),
                trigger_price: Some(d("2750")),
                ..ModifyRequest::default()
            },
        )
        .await
        .unwrap();
    let row = env.sb.order_row(&target).await.unwrap().unwrap();
    assert_eq!(row.order_status.as_str(), "trigger pending");
    assert_eq!(row.quantity, 20);
    assert_eq!(row.trigger_price, Some(d("2750")));
    env.shutdown().await;
}

/// Web test_a_trigger_pending_sl_order_can_be_modified
#[tokio::test]
async fn a_trigger_pending_sl_order_can_be_modified() {
    let env = market();
    let target = sl(&env).await;
    env.sb
        .modify_order(
            &target,
            ModifyRequest {
                price: Some(d("2760")),
                trigger_price: Some(d("2750")),
                ..ModifyRequest::default()
            },
        )
        .await
        .unwrap();
    let row = env.sb.order_row(&target).await.unwrap().unwrap();
    assert_eq!(row.order_status.as_str(), "trigger pending");
    assert_eq!(row.price, Some(d("2760")));
    assert_eq!(row.trigger_price, Some(d("2750")));
    env.shutdown().await;
}

/// Web test_cancel_all_cancels_trigger_pending_orders_too: every margin
/// blocked at placement comes back.
#[tokio::test]
async fn cancel_all_cancels_trigger_pending_orders_too() {
    let env = market();
    let (sl_m, sl, limit) = (sl_m(&env).await, sl(&env).await, limit_order(&env).await);
    let reply = env.sb.cancel_all_orders().await.unwrap();
    let mut cancelled = reply.canceled_orders.clone();
    cancelled.sort();
    let mut placed = vec![sl_m.clone(), sl.clone(), limit.clone()];
    placed.sort();
    assert_eq!(cancelled, placed);
    assert!(reply.failed_cancellations.is_empty());
    for id in [&sl_m, &sl, &limit] {
        assert_eq!(env.status(id).await, "cancelled");
    }
    assert_eq!(env.used().await, d("0"));
    assert_eq!(env.available().await, d("10000000"));
    env.shutdown().await;
}
