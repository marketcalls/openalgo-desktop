//! Nuvama pushes a cancel or a change that it refused as the order's own
//! status, and 5paisa's order book, which is polled for order updates,
//! shows it so too. Both read as rejected, as on the web. The exit itself
//! works on, so a strategy keeps its claim on the position: read as dead, a
//! second exit went out beside the first (scalping review A:X5).

use super::*;
use crate::broker_support::{fake, symbols};
use openalgo_desktop_lib::brokers::common::streaming::OrderUpdate as Pushed;
use openalgo_desktop_lib::brokers::nuvama::streaming::order_update;
use openalgo_desktop_lib::brokers::types::AuthToken;
use openalgo_desktop_lib::events::Event;
use openalgo_desktop_lib::services::broker_runtime::order_event;

/// A run whose leg is being closed: its exit went out as the order returned.
async fn closing() -> (T, i64, String) {
    let t = t();
    let sid = t.default_strategy();
    let run = t.start_filled(sid, 100.0).await;
    assert!(t.m.close_leg(run, 1, USER).await.ok);
    let exit = exit(&t, run).broker_order_id.unwrap();
    (t, run, exit)
}

fn exit(t: &T, run: i64) -> openalgo_desktop_lib::strategy::store::OrderRow {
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
