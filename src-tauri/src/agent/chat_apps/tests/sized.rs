//! Orders that are sized from the position held, approved from a phone: a smart
//! order goes out from the position its request named and from no other
//! (security review, 2026-10-27), and a close brings one position to zero.

use super::deciding::{sent_to, waiting, WAITS};
use super::telegram_kit::{button, press, Telegram, TRADER};
use crate::agent::chat::approval::ONLY_THERE;
use crate::agent::chat::tests::{bots::live, within};
use crate::agent::chat::Caller;
use crate::agent::chat_apps::store;
use crate::agent::inbox::answering;
use crate::agent::testing::Reply;
use crate::brokers::mock::{MockBroker, MockCall, PlaceGate};
use crate::brokers::types::Position;
use crate::messaging::channels::ChannelName;
use crate::session::of_the_app;
use axum::http::StatusCode;
use serde_json::{json, Value};
use std::sync::Arc;

const SMART: &str = r#"{"symbol":"SBIN","exchange":"NSE","action":"BUY","quantity":0,"position_size":4,"product":"MIS"}"#;
const CLOSE: &str = r#"{"symbol":"SBIN","exchange":"NSE","product":"MIS"}"#;
const NOT_READ: &str = "The position held now could not be read";

/// A trader who may trade from Telegram, whose bot asks for an order that is
/// sized from what they hold of SBIN at their broker.
struct Asking {
    t: Telegram,
    broker: Arc<MockBroker>,
}

fn holds(broker: &MockBroker, quantity: i32) {
    let held = Position {
        symbol: "SBIN".into(),
        exchange: "NSE".into(),
        product: "MIS".into(),
        quantity,
        overnight_quantity: 0,
        average_price: 800.0,
        ltp: 800.0,
        pnl: 0.0,
        realized_pnl: 0.0,
        unrealized_pnl: 0.0,
        buy_quantity: quantity.max(0),
        buy_value: 0.0,
        sell_quantity: (-quantity).max(0),
        sell_value: 0.0,
        average_price_basis: None,
    };
    broker.positions.lock().replace(Ok(vec![held]));
}

fn cannot_be_read(broker: &MockBroker) {
    let refused = Err("The positions are not available".to_string());
    broker.positions.lock().replace(refused);
}

impl Asking {
    /// `tool` is what the bot will ask for.
    async fn new(tool: &'static str, args: &'static str) -> Asking {
        let asks = Reply::Calls(vec![("c9", tool, args.into())]);
        let live = live(vec![asks, Reply::Text(vec!["Done."])]).await;
        let t = Telegram::over(live.h).await;
        t.pair().await;
        t.switch(json!({"trading": true})).await;
        Asking {
            t,
            broker: live.mock,
        }
    }

    /// The bot's request, as it was sent.
    async fn asks(&self) -> Value {
        self.t.says("Take SBIN there").await;
        let sent = self.t.fake.asked("sendMessage", 2).await.swap_remove(1);
        self.t.settled().await;
        sent
    }

    /// The side and the size of each order that reached the broker, after a
    /// press of Approve.
    async fn approved(&self, request: &Value) -> Vec<(String, i64)> {
        let approve = button(request, "Approve").unwrap();
        let mut update = press(TRADER, TRADER, 7, &approve);
        update["callback_query"]["message"]["text"] = request["text"].clone();
        self.t.gets(update).await;
        let edited = self.t.fake.asked("editMessageText", 1).await.swap_remove(0);
        let taken = text(&edited).ends_with("Approved. Your bot goes on.");
        assert!(taken, "{}", edited);
        self.t.settled().await;
        self.orders()
    }

    fn orders(&self) -> Vec<(String, i64)> {
        let calls = self.broker.calls();
        let placed = calls.iter().filter_map(|call| match call {
            MockCall::PlaceOrder(o) => Some((o.action.as_str().into(), o.quantity)),
            _ => None,
        });
        placed.collect()
    }

    /// The preview the page reads for the card of the same order.
    async fn page_shows(&self, run: &Value) -> Value {
        let path = format!(
            "/agent/api/orders/preview?run_id={}&symbol=SBIN&exchange=NSE&product=MIS&position_size=4&quantity=0&action=BUY",
            run.as_str().unwrap()
        );
        let (s, v) = self.t.h.json("GET", &path, None).await;
        assert_eq!(s, StatusCode::OK, "{}", v);
        v["data"].clone()
    }

    async fn run(&self) -> Value {
        waiting(&self.t.h).await.swap_remove(0)["run_id"].take()
    }

    /// What the bot was told of its order.
    fn told_the_bot(&self) -> String {
        self.t.h.fake.sent().last().unwrap().to_string()
    }
}

fn text(request: &Value) -> &str {
    request["text"].as_str().unwrap()
}

#[tokio::test]
async fn a_smart_order_is_approved_as_the_order_it_sends() {
    let s = Asking::new("place_smart_order", SMART).await;
    holds(&s.broker, 10);
    let request = s.asks().await;
    let says = "You hold 10. This sends: Sell 6.";
    let said = text(&request).lines().any(|line| line == says);
    assert!(said, "{}", text(&request));
    assert!(s.orders().is_empty());
    assert_eq!(s.approved(&request).await, [("SELL".to_string(), 6)]);
}

/// The position moves between the message and the press.
#[tokio::test]
async fn a_smart_order_whose_position_moved_is_not_sent() {
    let s = Asking::new("place_smart_order", SMART).await;
    holds(&s.broker, 10);
    let request = s.asks().await;
    holds(&s.broker, 15);
    assert!(s.approved(&request).await.is_empty());
    let told = s.told_the_bot();
    assert!(told.contains("changed from long 10 to long 15"), "{}", told);
}

/// The page shows the same request later, from a position that has moved: the
/// press on the phone is still for the one the phone named.
#[tokio::test]
async fn what_the_page_shows_later_is_not_what_the_phone_approves() {
    let s = Asking::new("place_smart_order", SMART).await;
    holds(&s.broker, 10);
    let request = s.asks().await;
    holds(&s.broker, 15);
    assert_eq!(s.page_shows(&s.run().await).await["quantity"], 11);
    assert!(s.approved(&request).await.is_empty());
}

/// A page that reads the position again once the approval was given leaves the
/// approved one as it is.
#[tokio::test]
async fn a_page_does_not_replace_the_position_that_was_approved() {
    let s = Asking::new("place_smart_order", SMART).await;
    holds(&s.broker, 10);
    s.asks().await;
    let run = s.run().await;
    let recorded = || {
        let conn = s.t.h.ctx().sqlite.conn().unwrap();
        let held = "SELECT held FROM ag_order_preview";
        conn.query_row(held, [], |r| r.get::<_, i64>(0)).ok()
    };
    assert_eq!(recorded(), None, "a phone's is recorded with its approval");
    s.page_shows(&run).await;
    assert_eq!(recorded(), Some(10));
    let conn = s.t.h.ctx().sqlite.conn().unwrap();
    let taken = "UPDATE ag_paused_run SET state = 'resuming'";
    assert_eq!(conn.execute(taken, []).unwrap(), 1);
    drop(conn);
    holds(&s.broker, 15);
    assert_eq!(s.page_shows(&run).await["held"], 15);
    assert_eq!(recorded(), Some(10));
}

/// What a smart order sends is not known, or is nothing: it is denied there
/// only, also by a made-up press.
#[tokio::test]
async fn a_smart_order_that_cannot_be_sized_is_not_approved_from_a_phone() {
    type Before = fn(&MockBroker);
    let cases: [(Before, &str); 2] = [
        (cannot_be_read, NOT_READ),
        (|b| holds(b, 4), "You hold 4. Nothing would be sent."),
    ];
    for (before, why) in cases {
        let s = Asking::new("place_smart_order", SMART).await;
        before(&s.broker);
        let request = s.asks().await;
        assert!(text(&request).contains(why), "{}", text(&request));
        assert_eq!(button(&request, "Approve"), None, "{}", why);
        holds(&s.broker, 10);
        let deny = button(&request, "Deny").unwrap();
        let forged = deny.replace("agent:no:", "agent:ok:");
        s.t.presses(7, &forged).await;
        assert_eq!(s.t.fake.told(3).await[2], ONLY_THERE);
        s.t.settled().await;
        assert!(s.orders().is_empty(), "{}", why);
        assert_eq!(waiting(&s.t.h).await.len(), 1, "it waits in OpenAlgo");
    }
}

/// The claim takes no smart order without the position it was shown with,
/// whatever its request looked like.
#[tokio::test]
async fn the_claim_asks_for_the_position_of_a_smart_order() {
    let s = Asking::new("place_smart_order", SMART).await;
    holds(&s.broker, 10);
    s.asks().await;
    let app = s.t.h.ctx();
    let pairing = {
        let conn = app.sqlite.conn().unwrap();
        let paired = store::in_app(&conn, "trader", ChannelName::Telegram);
        paired.unwrap().unwrap()
    };
    let (session, user) = of_the_app(app).unwrap();
    let caller = Caller {
        user,
        session,
        app: Some(pairing.account.clone()),
    };
    let id = waiting(&s.t.h).await[0]["id"].as_i64().unwrap();
    let refused = answering::press(app, &caller, id, true, sent_to(&pairing)).await;
    assert_eq!(refused.err().unwrap().message(), ONLY_THERE);
    s.t.settled().await;
    assert!(s.orders().is_empty());
    assert_eq!(waiting(&s.t.h).await.len(), 1, "it waits in OpenAlgo");
}

/// A position that cannot be kept leaves nothing to hold the order to, so the
/// approval is not taken.
#[tokio::test]
async fn an_approval_whose_position_cannot_be_kept_is_not_taken() {
    let s = Asking::new("place_smart_order", SMART).await;
    holds(&s.broker, 10);
    let request = s.asks().await;
    let conn = s.t.h.ctx().sqlite.conn().unwrap();
    conn.execute_batch(
        "CREATE TRIGGER no_room BEFORE INSERT ON ag_order_preview
         BEGIN SELECT RAISE(ABORT, 'no room'); END;",
    )
    .unwrap();
    drop(conn);
    let approve = button(&request, "Approve").unwrap();
    s.t.presses(7, &approve).await;
    let told = s.t.fake.told(3).await.swap_remove(2);
    assert!(!told.starts_with("Approved"), "{}", told);
    s.t.settled().await;
    assert!(s.orders().is_empty());
    assert_eq!(waiting(&s.t.h).await.len(), 1, "it waits on");
}

/// Trading is switched off for the app while the position is read: nothing of
/// the order leaves.
#[tokio::test]
async fn a_pairing_that_changed_while_the_position_was_read_is_shown_nothing() {
    let s = Asking::new("place_smart_order", SMART).await;
    holds(&s.broker, 10);
    let gate = Arc::new(PlaceGate::default());
    s.broker.positions_gate.lock().replace(gate.clone());
    s.t.says("Take SBIN there").await;
    within("the position to be read", gate.entered.notified()).await;
    s.t.switch(json!({"trading": false})).await;
    gate.release.notify_one();
    let request = s.t.fake.asked("sendMessage", 2).await.swap_remove(1);
    assert_eq!(request["text"], WAITS);
    assert!(request.get("reply_markup").is_none(), "{}", request);
}

/// A close says what it closes. It is for whatever is held when it is sent, and
/// can only bring that one position to zero, so it may be approved unread too.
#[tokio::test]
async fn a_close_brings_one_position_to_zero() {
    type Before = fn(&MockBroker);
    let cases: [(Before, &str, i32, (&str, i64)); 4] = [
        (
            |b| holds(b, 10),
            "You hold 10. This sells all",
            10,
            ("SELL", 10),
        ),
        (
            |b| holds(b, 10),
            "You hold 10. This sells all",
            15,
            ("SELL", 15),
        ),
        (
            |b| holds(b, -10),
            "You are short 10. This buys back all",
            -10,
            ("BUY", 10),
        ),
        (cannot_be_read, NOT_READ, 10, ("SELL", 10)),
    ];
    for (before, says, then, sends) in cases {
        let s = Asking::new("close_position", CLOSE).await;
        before(&s.broker);
        let request = s.asks().await;
        assert!(text(&request).contains(says), "{}", text(&request));
        holds(&s.broker, then);
        let sent = s.approved(&request).await;
        assert_eq!(sent, [(sends.0.to_string(), sends.1)], "{}", says);
    }
}
