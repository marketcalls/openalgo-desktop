//! A stop-loss exit whose answer may belong to a placed order is sent once,
//! whatever words or status the broker chose for it (scalping review A:A1
//! and A:X5).

use super::*;
use crate::broker_support::{app_at_angel, fake, App, Fake};
use openalgo_desktop_lib::brokers::hdfcsky::HdfcSkyBroker;
use openalgo_desktop_lib::brokers::types::AuthToken;
use openalgo_desktop_lib::brokers::Broker;
use openalgo_desktop_lib::scalping::service;
use openalgo_desktop_lib::services::live_owner::LiveOwner;

/// The app signed in to Angel One, which answers from `f`: `qty` of `OPT`
/// long and an empty order book.
fn long_at_angel(f: &Fake, qty: i64) -> App {
    let app = app_at_angel(f);
    let contract = app.ctx.brokers.symbols().by_symbol("NFO", OPT).unwrap();
    let position = json!({"status": true, "message": "SUCCESS", "errorcode": "", "data": [{
        "tradingsymbol": contract.brsymbol, "symboltoken": contract.token, "exchange": "NFO",
        "producttype": "INTRADAY", "netqty": qty.to_string(), "buyqty": qty.to_string(),
        "sellqty": "0",
    }]});
    f.route("getPosition", 200, &position.to_string());
    app
}

/// 65 long there, and a Live stop at 95.
async fn a_stop_at_angel(f: &Fake) -> App {
    let app = long_at_angel(f, 65);
    let mut stop = leg("live");
    stop.owner = LiveOwner::of_session(&app.ctx);
    app.ctx.scalping.store.upsert_sl(&stop).unwrap();
    app.ctx.scalping.monitor.sync().await;
    app
}

/// How many exits Angel One received for ticks at and after the breach,
/// each past the cooldown, answering every one with `said`.
async fn exits_sent(said: Value) -> usize {
    let f = fake().await;
    let app = a_stop_at_angel(&f).await;
    let ctx = &app.ctx;
    f.route("placeOrder", 200, &said.to_string());
    for ltp in [94.0, 93.0, 92.0] {
        ctx.scalping.monitor.process_tick(OPT, "NFO", ltp).await;
        ctx.scalping.monitor.wait_idle().await;
        // Longer than the pauses after one and two refusals (3 s, 6 s).
        app.clock.advance(chrono::Duration::seconds(7));
    }
    assert_eq!(ctx.scalping.monitor.leg_count(), 1, "still protected");
    let sent = f.sent("placeOrder");
    ctx.shutdown().await;
    sent
}

/// A:A1: Angel One has answered "Something Went Wrong" (AB1004, HTTP 200)
/// for orders that it had taken. The exit is not sent again after the
/// cooldown while the position book still shows the position.
#[tokio::test]
async fn an_exit_answered_with_something_went_wrong_is_sent_once() {
    let sent = exits_sent(json!({
        "status": false, "message": "Something Went Wrong, Please Try After Sometime",
        "errorcode": "AB1004", "data": null,
    }))
    .await;
    assert_eq!(sent, 1, "the first exit may be at the broker");
}

/// The other direction: a stated reason proves that nothing is at the
/// broker, so the stop keeps trying.
#[tokio::test]
async fn an_exit_refused_for_a_stated_reason_is_sent_again_after_the_cooldown() {
    let sent = exits_sent(json!({
        "status": false, "message": "RMS:Margin Exceeds, Insufficient Funds",
        "errorcode": "AB1007", "data": null,
    }))
    .await;
    assert_eq!(sent, 3, "one exit for each breach after the cooldown");
}

/// A Close of three orders stops at the first one in doubt, whatever the
/// broker said of it, and pressed again it sends nothing: that order may have
/// taken its part off already. A stated reason ends it too, and then the
/// trader may press it again.
#[tokio::test]
async fn a_close_stops_at_an_order_in_doubt_and_is_not_sent_again() {
    let doubt = r#"{"status":false,"message":"Something Went Wrong, Please Try After Sometime","errorcode":"AB1004","data":null}"#;
    let reason =
        r#"{"status":false,"message":"RMS:Margin Exceeds","errorcode":"AB1007","data":null}"#;
    for (status, said, sent) in [
        (200, doubt, [1, 1]),
        (408, reason, [1, 1]),
        (502, "", [1, 1]),
        (200, reason, [1, 2]),
    ] {
        let f = fake().await;
        let app = long_at_angel(&f, 1755 * 3);
        f.route("placeOrder", status, said);
        let row = json!({"symbol": OPT, "exchange": "NFO", "product": "MIS",
            "action": "SELL", "quantity": 1755 * 3});
        for sent in sent {
            let r = service::close_leg(&app.ctx, row.as_object().unwrap()).await;
            assert!(!r.is_success(), "{status} {said}: {}", r.body);
            assert_eq!(f.sent("placeOrder"), sent, "{status} {said}: {}", r.body);
        }
        app.ctx.shutdown().await;
    }
}

/// HDFC Sky's order book for the exit order X1, as the reconciler reads it.
async fn hdfcsky_book(status: &str, now: chrono::DateTime<chrono::Utc>) -> BookSnapshot {
    let f = fake().await;
    let none = r#"{"status":"success","data":{"orders":[]}}"#;
    f.route("type=completed", 200, none);
    let row = json!({
        "oms_order_id": "X1", "order_status": status, "exchange": "NFO",
        "trading_symbol": OPT, "order_side": "SELL", "order_type": "MARKET",
        "product": "MIS", "quantity": 65, "filled_quantity": 0, "pending_quantity": 65,
    });
    let body = json!({"status": "success", "data": {"orders": [row]}});
    f.reply(200, &body.to_string());
    let b = HdfcSkyBroker::with_base_url(
        SymbolResolver::new(),
        &f.base,
        format!("{}/master.zip", f.base),
        "ws://127.0.0.1:1",
    );
    let auth = AuthToken::new("APPKEY:eyJhbGciOiJIUzI1NiJ9.e30.signature");
    let rows = b.get_order_book_tagged(&auth).await.unwrap();
    let rows = rows
        .into_iter()
        .filter_map(|t| BookOrder::from_tagged(t, &[]));
    BookSnapshot::new(rows.collect(), now)
}

/// A:X5: the trader changed or cancelled the working exit at HDFC Sky, and
/// the exchange refused that. The order works on, so no second exit is
/// sent, and the trader is told once why the stop waits.
#[tokio::test]
async fn an_exit_whose_change_or_cancel_was_refused_is_not_sent_again() {
    for status in ["MODIFY_REJECTED", "CANCEL_REJECTED"] {
        let m = monitor();
        m.store.upsert_sl(&leg("live")).unwrap();
        m.mon.sync().await;
        m.mon.process_tick(OPT, "NFO", 94.0).await;
        m.mon.wait_idle().await;
        assert_eq!(m.gw.placed.lock().len(), 1);
        for ltp in [93.0, 92.0] {
            let book = hdfcsky_book(status, m.clock.now()).await;
            m.mon.reconcile_book(RunMode::Live, &book).await;
            let a = m.mon.exit_attempt("live", OPT, "NFO", "MIS").unwrap();
            assert_eq!(a.children[0].state, ChildState::Working, "{status}");
            m.clock.advance(chrono::Duration::seconds(4));
            m.mon.process_tick(OPT, "NFO", ltp).await;
            m.mon.wait_idle().await;
            assert_eq!(m.gw.placed.lock().len(), 1, "{status}: no second exit");
        }
        let told = m.alerts.lock().clone();
        assert_eq!(told.len(), 1, "{status}: {told:?}");
        assert!(
            told[0].contains("X1") && told[0].contains("not sent again"),
            "{told:?}"
        );
    }
}

/// The order's own rejection still ends the exit, and the next breach sends
/// it again. The trader is told of the rejection, not of a refused cancel.
#[tokio::test]
async fn an_exit_the_broker_rejected_is_sent_again() {
    let m = monitor();
    m.store.upsert_sl(&leg("live")).unwrap();
    m.mon.sync().await;
    m.mon.process_tick(OPT, "NFO", 94.0).await;
    m.mon.wait_idle().await;
    let book = hdfcsky_book("REJECTED", m.clock.now()).await;
    m.mon.reconcile_book(RunMode::Live, &book).await;
    m.clock.advance(chrono::Duration::seconds(4));
    m.mon.process_tick(OPT, "NFO", 93.0).await;
    m.mon.wait_idle().await;
    assert_eq!(m.gw.placed.lock().len(), 2);
    let told = m.alerts.lock().clone();
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("rejected it"), "{told:?}");
    assert!(!told[0].contains("refused a cancel"), "{told:?}");
}
