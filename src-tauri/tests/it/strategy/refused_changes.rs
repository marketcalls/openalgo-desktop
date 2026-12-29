//! Nuvama pushes a cancel or a change that it refused as the order's own
//! status, and 5paisa's order book, which is polled for order updates,
//! shows it so too. Both read as rejected, as on the web. The exit itself
//! works on, so a strategy keeps its claim on the position: read as dead, a
//! second exit went out beside the first (scalping review A:X5).

use super::*;
use crate::broker_support::{fake, symbols};
use axum::http::StatusCode;
use openalgo_desktop_lib::brokers::common::streaming::OrderUpdate as Pushed;
use openalgo_desktop_lib::brokers::mock::MockCall;
use openalgo_desktop_lib::brokers::nuvama::streaming::order_update;
use openalgo_desktop_lib::brokers::types::{AuthToken, Order, TaggedOrder};
use openalgo_desktop_lib::clock::Clock;
use openalgo_desktop_lib::events::Event;
use openalgo_desktop_lib::services::broker_runtime::order_event;
use openalgo_desktop_lib::services::live_owner::LiveOwner;
use openalgo_desktop_lib::services::order_reconciler::BookSnapshot;
use openalgo_desktop_lib::strategy::dispatch::{BookOrder, RunMode};
use openalgo_desktop_lib::strategy::store::OrderRow;

/// A run whose leg is being closed: its exit went out as the order returned.
async fn closing() -> (T, i64, String) {
    let t = t();
    let sid = t.default_strategy();
    let run = t.start_filled(sid, 100.0).await;
    assert!(t.m.close_leg(run, 1, USER).await.ok);
    let exit = exit(&t, run).broker_order_id.unwrap();
    (t, run, exit)
}

fn exit(t: &T, run: i64) -> OrderRow {
    let rows = t.orders(run);
    rows.into_iter().find(|o| o.kind != "entry").unwrap()
}

/// The update as the session's relay publishes it, to the strategies.
async fn publish(t: &T, broker: &str, u: &Pushed) {
    let Event::OrderUpdate(u) = order_event(u, broker, 1) else {
        panic!("an order update");
    };
    t.m.apply_update(&u.orderid.clone(), u).await;
}

/// The exit still holds the position, and closing the leg again sends
/// nothing more.
async fn assert_still_closing(t: &T, run: i64, at: &str) {
    assert!(t.leg(run, 1).exit_order_id.is_some(), "{at}: the claim");
    let row = exit(t, run);
    assert_eq!(
        (row.status.as_str(), row.reject_reason),
        ("open", None),
        "{at}"
    );
    let sent = t.gw.placed().len();
    t.m.close_leg(run, 1, USER).await;
    assert_eq!(t.gw.placed().len(), sent, "{at}: no second exit");
}

#[tokio::test]
async fn a_refused_cancel_pushed_by_nuvama_keeps_the_exit() {
    let packet = |id: &str, status: &str, filled: &str| {
        let p = json!({"pTyp": "ORDER_UPDATE", "oID": id, "sym": "3045", "exc": "NFO",
            "tSym": "X", "tTyp": "SELL", "oTyp": "MARKET", "pCode": "NRML", "tQty": "65",
            "fQty": filled, "avgPrc": "95.5", "sts": status, "rRsn": "Order in exchange"});
        order_update(&p, &symbols()).unwrap()
    };
    for status in ["cancel rejected", "Modify Rejected"] {
        let (t, run, id) = closing().await;
        let u = packet(&id, status, "0");
        assert_eq!(u.order_status, "rejected", "{status}: the web's word stays");
        publish(&t, "nuvama", &u).await;
        assert_still_closing(&t, run, status).await;
        // Partly filled, then all of it, with the last refusal still shown.
        publish(&t, "nuvama", &packet(&id, status, "25")).await;
        assert_eq!(t.leg(run, 1).qty, 40, "{status}");
        assert_still_closing(&t, run, status).await;
        publish(&t, "nuvama", &packet(&id, status, "65")).await;
        assert_eq!(exit(&t, run).status, "complete", "{status}");
        assert!(t.run(run).stopped_at.is_some(), "{status}: the run is flat");
    }
    // The order's own rejection gives the position back.
    let (t, run, id) = closing().await;
    publish(&t, "nuvama", &packet(&id, "rejected", "0")).await;
    assert!(t.leg(run, 1).exit_order_id.is_none());
    assert_eq!(exit(&t, run).status, "rejected");
}

#[tokio::test]
async fn a_refused_change_in_5paisas_polled_book_keeps_the_exit() {
    use openalgo_desktop_lib::brokers::fivepaisa::{FivepaisaBroker, Session};
    let session = Session {
        api_key: "APPKEY".into(),
        client_code: "50001234".into(),
        access_token: "eyJhbGciOiJIUzI1NiJ9.e30.sig".into(),
    };
    let auth = AuthToken::new(session.encode());
    for (status, works_on) in [
        ("Modification Rejected By Exch", true),
        ("Rejected By 5P", false),
    ] {
        let (t, run, id) = closing().await;
        let book = |status: &str| {
            let row = json!({"BrokerOrderId": id, "OrderStatus": status, "Exch": "N",
                "ExchType": "C", "ScripCode": 3045, "ScripName": "SBIN-EQ", "BuySell": "S",
                "DelvIntra": "I", "AtMarket": "Y", "Qty": 65, "TradedQty": 0});
            json!({"head": {"status": "0", "statusDescription": "Success"},
                "body": {"Status": 0, "Message": "Success", "OrderBookDetail": [row]}})
            .to_string()
        };
        let f = fake().await;
        f.reply(200, &book("Pending"));
        let b = FivepaisaBroker::with_urls(symbols(), &f.base, format!("{}/m.csv", f.base));
        let mut rx = b
            .start_order_updates(&auth, std::time::Duration::from_secs(1))
            .unwrap();
        // The first read only records the book.
        while f.sent("") == 0 {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        f.reply(200, &book(status));
        let u = rx.recv().await.unwrap();
        assert_eq!(u.order_status, "rejected", "{status}: the web's word stays");
        publish(&t, "fivepaisa", &u).await;
        if works_on {
            assert_still_closing(&t, run, status).await;
        } else {
            assert!(t.leg(run, 1).exit_order_id.is_none(), "{status}");
        }
        b.stop_order_updates();
    }
}

/// HDFC Sky's row of the run's order `o`, as the reconciler reads it.
fn hdfcsky_row(o: &OrderRow, shown: &str, filled: i32) -> BookOrder {
    let status = match shown {
        "OPEN" => "open",
        _ => "rejected",
    };
    let order = Order {
        order_id: o.broker_order_id.clone().unwrap(),
        exchange_order_id: None,
        symbol: o.symbol.clone(),
        exchange: o.exchange.clone(),
        side: o.action.clone(),
        quantity: o.qty as i32,
        filled_quantity: filled,
        pending_quantity: o.qty as i32 - filled,
        price: 0.0,
        trigger_price: 0.0,
        average_price: 95.5,
        order_type: "MARKET".into(),
        product: "NRML".into(),
        status: status.into(),
        validity: "DAY".into(),
        order_timestamp: String::new(),
        exchange_timestamp: None,
        rejection_reason: None,
        order_tag: None,
        reported_filled_quantity: None,
    };
    BookOrder::from_tagged(TaggedOrder::shown_as(order, shown), &[]).unwrap()
}

/// The critical events that say an order may work on behind a refusal.
fn told(events: Vec<Value>) -> Vec<String> {
    let of_kind = |e: &&Value| e["kind"] == "order_change_refused" && e["severity"] == "critical";
    let text = |e: &Value| e["message"].as_str().unwrap().to_string();
    events.iter().filter(of_kind).map(text).collect()
}

/// The exit's cancel was refused at HDFC Sky and the exit may have ended
/// since: the leg waits for it, whatever its stop-loss says, and neither the
/// events nor Health said so. The trader is told once, a Close says what
/// holds the leg, and nothing more is sent.
#[tokio::test]
async fn an_exit_behind_a_refused_cancel_is_told_once() {
    let a = app();
    // Passes run by hand here.
    a.ctx.reconciler.stop();
    let m = &a.ctx.strategy;
    let cfg = config("Live", json!([short_call_leg()]), json!({}));
    let sid = m.store.create_strategy(USER, &cfg).unwrap().0.id;
    m.store.set_live_enabled(sid, USER, true).unwrap();
    a.ctx.sqlite.set_analyze_mode(false).unwrap();
    let started = m.start_run(sid, USER, "live", "manual", None).await;
    let run = started.run_id.unwrap();
    m.apply_fill(run, 1, Some(100.0), true, FillOpts::default())
        .await;
    let page = format!("/strategy/api/strategies/{sid}/legs/1/close");
    let (s, b) = a.post(&page, json!({})).await;
    assert_eq!(s, StatusCode::OK, "{b}");
    let exit = || {
        let rows = m.store.list_orders(run).unwrap();
        rows.into_iter().find(|o| o.kind != "entry").unwrap()
    };
    let id = exit().broker_order_id.unwrap();
    let events = || {
        told(
            m.store
                .list_events(sid, Some(run), None, None, 100)
                .unwrap(),
        )
    };
    let pass = async |row: BookOrder| {
        let book =
            BookSnapshot::new(vec![row], a.clock.now()).with_session(LiveOwner::of_session(&a.ctx));
        m.reconcile_book(RunMode::Live, &book).await.unwrap();
    };
    let on_health = async || {
        let (_, alerts) = a.get("/health/api/alerts").await;
        let rows = alerts.as_array().unwrap().clone();
        let ours = |r: &Value| r["message"].as_str().unwrap().contains(&id);
        rows.into_iter().filter(ours).collect::<Vec<_>>()
    };

    pass(hdfcsky_row(&exit(), "OPEN", 0)).await;
    for shown in ["CANCEL_REJECTED", "CANCEL_REJECTED", "MODIFY_REJECTED"] {
        pass(hdfcsky_row(&exit(), shown, 0)).await;
        m.process_tick(ATM_CE, "NFO", 150.0).await;
    }
    let said = events();
    assert_eq!(said.len(), 1, "{said:?}");
    for part in [
        format!("Strategy Live, leg 1: the broker refused a cancel or a change of exit order {id}"),
        "The exit is not sent again".into(),
        "if it has ended and the position is still open, close the position yourself".into(),
    ] {
        assert!(said[0].contains(&part), "{part}: {said:?}");
    }
    let alerts = on_health().await;
    assert_eq!(alerts.len(), 1, "{alerts:?}");
    assert_eq!(alerts[0]["message"], said[0]);
    assert_eq!(alerts[0]["resolvable"], true, "the trader resolves it");

    // Close again: the page says what holds the leg, the API the web's words.
    let (s, b) = a.post(&page, json!({})).await;
    assert_eq!(s, StatusCode::CONFLICT);
    let why = b["message"].as_str().unwrap();
    assert!(why.contains("already under way"), "{why}");
    assert!(why.contains("check the order at your broker"), "{why}");
    let leg = json!({"strategy_id": sid, "leg_id": 1});
    let (s, b) = a.api("/api/v1/strategy/close_leg", leg).await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(b["message"], "That leg is not open", "as on the web");
    let sent = a.mock.calls();
    let sent = sent.iter().filter(|c| matches!(c, MockCall::PlaceOrder(_)));
    assert_eq!(sent.count(), 2, "the entry and one exit");

    // It worked on and filled: the leg closes, and nothing more is said.
    pass(hdfcsky_row(&exit(), "CANCEL_REJECTED", 65)).await;
    assert_eq!(exit().status, "complete");
    assert_eq!(events().len(), 1);
    a.ctx.shutdown().await;
}

/// An entry waits in the same way, and its leg cannot be exited until it
/// ends. The order's own rejection and one that has filled are not told.
#[tokio::test]
async fn an_entry_behind_a_refused_cancel_is_told_once() {
    for (shown, filled, times) in [
        ("CANCEL_REJECTED", 25, 1),
        ("CANCEL_REJECTED", 65, 0),
        ("REJECTED", 0, 0),
    ] {
        let t = t();
        let sid = t.default_strategy();
        let run = t.start(sid).await.run_id.unwrap();
        for _ in 0..3 {
            let row = hdfcsky_row(&t.orders(run)[0], shown, filled);
            let book = BookSnapshot::new(vec![row], t.clock.now());
            t.m.reconcile_book(RunMode::Sandbox, &book).await.unwrap();
        }
        let said = told(t.events(sid));
        assert_eq!(said.len(), times, "{shown} {filled}: {said:?}");
        for text in said {
            assert!(text.contains("of entry order SB-1 (SELL 65 "), "{text}");
            assert!(text.contains("this leg sends no exit"), "{text}");
        }
    }
}

/// "Not open" stays the answer for a leg that is not: closed, or unknown.
/// In sandbox mode an exit on its way is not looked up at a broker.
#[tokio::test]
async fn a_close_names_an_exit_only_when_one_holds_the_leg() {
    let (t, run, _) = closing().await;
    let again = t.m.close_leg(run, 1, USER).await;
    assert_eq!(again.error.as_deref(), Some("That leg is not open"));
    let page = again.page_error.unwrap();
    assert!(page.contains("already under way"), "{page}");
    assert!(!page.contains("broker"), "{page}");
    let unknown = t.m.close_leg(run, 7, USER).await;
    assert_eq!(unknown.error.as_deref(), Some("That leg is not open"));
    assert_eq!(unknown.page_error, None);
}

/// Once the row says that the order itself was rejected, the reconciler gives
/// the position back, and the leg can be closed again.
#[tokio::test]
async fn an_exit_rejected_after_a_refused_cancel_gives_the_leg_back() {
    let (t, run, _) = closing().await;
    for (shown, held) in [("CANCEL_REJECTED", true), ("REJECTED", false)] {
        let book = BookSnapshot::new(vec![hdfcsky_row(&exit(&t, run), shown, 0)], t.clock.now());
        t.m.reconcile_book(RunMode::Sandbox, &book).await.unwrap();
        assert_eq!(t.leg(run, 1).exit_order_id.is_some(), held, "{shown}");
    }
    let sent = t.gw.placed().len();
    assert!(t.m.close_leg(run, 1, USER).await.ok);
    assert_eq!(t.gw.placed().len(), sent + 1);
}
