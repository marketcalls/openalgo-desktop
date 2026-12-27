//! A stop-loss exit whose answer may belong to a placed order is sent once,
//! whatever words or status the broker chose for it (scalping review A:A1
//! and A:X5).

use super::*;
use crate::broker_support::{app_at_angel, fake, App, Fake};
use openalgo_desktop_lib::brokers::hdfcsky::HdfcSkyBroker;
use openalgo_desktop_lib::brokers::types::AuthToken;
use openalgo_desktop_lib::brokers::Broker;
use openalgo_desktop_lib::services::live_owner::LiveOwner;

/// The app signed in to Angel One, which answers from `f`: 65 of `OPT`
/// long, an empty order book, and a Live stop at 95.
async fn a_stop_at_angel(f: &Fake) -> App {
    let app = app_at_angel(f);
    let contract = app.ctx.brokers.symbols().by_symbol("NFO", OPT).unwrap();
    let position = json!({"status": true, "message": "SUCCESS", "errorcode": "", "data": [{
        "tradingsymbol": contract.brsymbol, "symboltoken": contract.token, "exchange": "NFO",
        "producttype": "INTRADAY", "netqty": "65", "buyqty": "65", "sellqty": "0",
    }]});
    f.route("getPosition", 200, &position.to_string());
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
        app.clock.advance(chrono::Duration::seconds(4));
    }
    assert_eq!(ctx.scalping.monitor.leg_count(), 1, "still protected");
    let sent = f.sent("placeOrder");
    ctx.shutdown().await;
    sent
}

/// A:A1: Angel One has answered "Something Went Wrong" (AB1004, HTTP 200)
/// for orders that it had taken. The exit is not sent again after the 3 s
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

/// An exit order of 65 at HDFC Sky: its number, contract, status and what
/// has filled.
type SkyRow<'a> = (&'a str, &'a str, &'a str, i64);

/// HDFC Sky's order book, as the reconciler reads it.
async fn hdfcsky_book(rows: &[SkyRow<'_>], now: chrono::DateTime<chrono::Utc>) -> BookSnapshot {
    let f = fake().await;
    let none = r#"{"status":"success","data":{"orders":[]}}"#;
    f.route("type=completed", 200, none);
    let row = |(id, symbol, status, filled): &SkyRow| {
        json!({
            "oms_order_id": id, "order_status": status, "exchange": "NFO",
            "trading_symbol": symbol, "order_side": "SELL", "order_type": "MARKET",
            "product": "MIS", "quantity": 65, "filled_quantity": filled,
            "pending_quantity": 65 - filled,
        })
    };
    let rows: Vec<Value> = rows.iter().map(row).collect();
    let body = json!({"status": "success", "data": {"orders": rows}});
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
            let book = hdfcsky_book(&[("X1", OPT, status, 0)], m.clock.now()).await;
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

/// Two stops wait behind refused cancels at the same time. Each has an alert
/// of its own on the Health page: with one between them, the stop named
/// first waited without the trader being told. The end of one exit leaves the
/// other's alert as it is.
#[tokio::test]
async fn two_exits_behind_refused_cancels_are_an_alert_each() {
    const PUT: &str = "NIFTY06OCT2622000PE";
    let h = H::new().await;
    // Passes run by hand here.
    h.ctx.reconciler.stop();
    let (cookie, _) = session(&h);
    let long = |call: i32| {
        Some(Ok(vec![
            pos(OPT, "NFO", "MIS", call),
            pos(PUT, "NFO", "MIS", 65),
        ]))
    };
    *h.mock.positions.lock() = long(65);
    let owner = LiveOwner::of_session(&h.ctx);
    let monitor = &h.ctx.scalping.monitor;
    let mut exits = Vec::new();
    for symbol in [OPT, PUT] {
        let mut stop = leg("live");
        stop.symbol = symbol.into();
        stop.owner = owner.clone();
        h.ctx.scalping.store.upsert_sl(&stop).unwrap();
        monitor.sync().await;
        monitor.process_tick(symbol, "NFO", 94.0).await;
        monitor.wait_idle().await;
        let exit = monitor.exit_attempt("live", symbol, "NFO", "MIS").unwrap();
        exits.push(exit.children[0].order_id.clone().unwrap());
    }
    let pass = async |call_filled: i64| {
        let refused = "CANCEL_REJECTED";
        let rows = [
            (&*exits[0], OPT, refused, call_filled),
            (&*exits[1], PUT, refused, 0),
        ];
        let book = hdfcsky_book(&rows, h.clock.now()).await;
        monitor
            .reconcile_book(RunMode::Live, &book.with_session(owner.clone()))
            .await;
    };
    // The open alerts that name the exit order `id`.
    let naming = async |id: &str| {
        let alerts = req(Method::GET, "/health/api/alerts", None, Some(&cookie), None);
        let (_, open) = call(&h, alerts).await;
        let order = format!("exit order {id} ");
        let ours = |a: &&Value| a["message"].as_str().unwrap().contains(&order);
        let open = open.as_array().unwrap().iter().filter(ours).cloned();
        open.collect::<Vec<Value>>()
    };

    pass(0).await;
    pass(0).await;
    for (id, symbol) in exits.iter().zip([OPT, PUT]) {
        let told = naming(id).await;
        assert_eq!(told.len(), 1, "{symbol}, order {id}: {told:?}");
        assert!(
            told[0]["message"].as_str().unwrap().contains(symbol),
            "{told:?}"
        );
        assert_eq!(told[0]["resolvable"], true, "the trader resolves it");
    }
    let put = naming(&exits[1]).await;

    // The call's exit fills after all, and its stop is cleared.
    *h.mock.positions.lock() = long(0);
    pass(65).await;
    assert_eq!(monitor.leg_count(), 1, "the put is still protected");
    assert_eq!(naming(&exits[1]).await, put);
    h.shutdown().await;
}

/// The order's own rejection still ends the exit, and the next breach sends
/// it again.
#[tokio::test]
async fn an_exit_the_broker_rejected_is_sent_again() {
    let m = monitor();
    m.store.upsert_sl(&leg("live")).unwrap();
    m.mon.sync().await;
    m.mon.process_tick(OPT, "NFO", 94.0).await;
    m.mon.wait_idle().await;
    let book = hdfcsky_book(&[("X1", OPT, "REJECTED", 0)], m.clock.now()).await;
    m.mon.reconcile_book(RunMode::Live, &book).await;
    m.clock.advance(chrono::Duration::seconds(4));
    m.mon.process_tick(OPT, "NFO", 93.0).await;
    m.mon.wait_idle().await;
    assert_eq!(m.gw.placed.lock().len(), 2);
    assert!(m.alerts.lock().is_empty());
}
