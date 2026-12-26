//! A stop-loss exit whose answer may belong to a placed order is sent once,
//! whatever words or status the broker chose for it (scalping review A:A1
//! and A:X5).

use super::*;
use crate::broker_support::{fake, Fake};
use openalgo_desktop_lib::brokers::angel::AngelBroker;
use openalgo_desktop_lib::brokers::hdfcsky::HdfcSkyBroker;
use openalgo_desktop_lib::brokers::types::AuthToken;
use openalgo_desktop_lib::brokers::{Broker, BrokerRegistry};
use openalgo_desktop_lib::security::keystore::MemoryKeyStore;
use openalgo_desktop_lib::services::auth_service::AuthService;
use openalgo_desktop_lib::services::broker_auth_service::BrokerAuthService;
use openalgo_desktop_lib::services::live_owner::LiveOwner;
use openalgo_desktop_lib::state::{AppState, BrokerSession, OpenOptions};

/// The app signed in to Angel One, which answers from `f`: 65 of `OPT`
/// long, an empty order book, and a Live stop at 95.
async fn app_at_angel(f: &Fake) -> (Arc<AppState>, Arc<ManualClock>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let clock = ManualClock::new(crate::api_v1_support::session_time());
    let symbols = SymbolResolver::new();
    let angel: Arc<dyn Broker> = Arc::new(AngelBroker::with_base_url(symbols.clone(), &f.base));
    let ctx = AppState::open(
        dir.path(),
        OpenOptions {
            keystore: Arc::new(MemoryKeyStore::new()),
            clock: clock.clone(),
            brokers: Arc::new(BrokerRegistry::with_symbols(symbols, vec![angel])),
        },
    )
    .unwrap();
    ctx.load_symbol_cache(crate::api_v1_support::master());
    AuthService::setup(&ctx, "trader", "trader@example.com", "Secret@123").unwrap();
    let session = BrokerSession {
        broker_id: "angel".into(),
        auth_token: "myapikey:jwt.token.sig".into(),
        feed_token: None,
        user_id: "AB1234".into(),
        user_name: None,
        authenticated_at: ctx.now(),
    };
    BrokerAuthService::persist(&ctx, &session).unwrap();
    let contract = ctx.brokers.symbols().by_symbol("NFO", OPT).unwrap();
    let envelope = |data: Value| {
        json!({"status": true, "message": "SUCCESS", "errorcode": "", "data": data}).to_string()
    };
    let row = json!([{
        "tradingsymbol": contract.brsymbol, "symboltoken": contract.token, "exchange": "NFO",
        "producttype": "INTRADAY", "netqty": "65", "buyqty": "65", "sellqty": "0",
    }]);
    f.route("getPosition", 200, &envelope(row));
    f.route("getOrderBook", 200, &envelope(Value::Null));
    f.route("getTradeBook", 200, &envelope(Value::Null));
    let mut stop = leg("live");
    stop.owner = LiveOwner::of_session(&ctx);
    ctx.scalping.store.upsert_sl(&stop).unwrap();
    ctx.scalping.monitor.sync().await;
    (ctx, clock, dir)
}

/// How many exits Angel One received for ticks at and after the breach,
/// each past the cooldown, answering every one with `said`.
async fn exits_sent(said: Value) -> usize {
    let f = fake().await;
    let (ctx, clock, _dir) = app_at_angel(&f).await;
    f.route("placeOrder", 200, &said.to_string());
    for ltp in [94.0, 93.0, 92.0] {
        ctx.scalping.monitor.process_tick(OPT, "NFO", ltp).await;
        ctx.scalping.monitor.wait_idle().await;
        clock.advance(chrono::Duration::seconds(4));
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
/// it again.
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
    assert!(m.alerts.lock().is_empty());
}
