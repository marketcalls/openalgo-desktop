//! Price and order watches, from the call that sets one to the answer it
//! starts (the web's `test/test_agent_watches.py` and
//! `test_agent_order_watches.py`): that each fires once, for its own
//! instrument and its own order, whatever else happens at that moment, and
//! that what it brings back places nothing by itself.

use super::bots::change;
use super::check_backs::{inbox, later, says, told};
use super::live::{chat_of, idle, order};
use super::session_end::{times_sent, ORDERS};
use super::unattended::{approve, connect, sign_in_again, Trades};
use super::*;
use crate::agent::bots::tests::page;
use crate::agent::contract::tool::Capability;
use crate::agent::tools::testkit::Kit;
use crate::agent::tools::{memory, watch};
use crate::agent::unattended::clock::look;
use crate::agent::unattended::line::TRY_AGAIN;
use crate::agent::watches::orders::Orders;
use crate::agent::watches::store::{self, NewWatch, Target, WatchedOrder};
use crate::brokers::common::streaming::{FeedEvent, NormalizedTick};
use crate::brokers::mock::MockBroker;
use crate::brokers::types::Order;
use crate::events::{Event, OrderUpdate};
use crate::quantity::Quantity;
use crate::services::broker_runtime::OrderSource;
use chrono::Duration;
use std::time::Duration as Wait;

const TOOLS: &[ToolGroup] = &[
    watch::GROUP,
    ToolGroup {
        key: "orders",
        requires: &[Capability::Trading],
        ..ORDERS[0]
    },
    ToolGroup {
        key: "page",
        requires: &[],
        build: page::page,
        ..ORDERS[0]
    },
    memory::GROUP,
];

/// A trader with a broker connected, whose chats a bot watches prices and
/// orders for.
struct Desk {
    h: Harness,
    mock: Arc<MockBroker>,
    key: String,
}

/// [`desk`], where the trader's order tools are off.
async fn quiet_desk(script: Vec<Reply>) -> Desk {
    let kit = Kit::new();
    kit.price("NIFTY", "NSE_INDEX", 24_380.0);
    kit.price("SBIN", "NSE", 800.0);
    let Kit { t, mock, key } = kit;
    t.ctx.runtime.pretend_order_source(OrderSource::Adapter);
    let h = signed_in(t, script).await;
    h.ctx().agent.set_toolkits(TOOLS);
    Desk { h, mock, key }
}

async fn desk(script: Vec<Reply>) -> Desk {
    let d = quiet_desk(script).await;
    d.h.ctx().agent.set_policy(Arc::new(Trades));
    d
}

/// Wait for something the app's own tasks do, at most ten seconds.
async fn wait_for(what: &str, mut is_so: impl FnMut() -> bool) {
    for _ in 0..1000 {
        if is_so() {
            return;
        }
        tokio::time::sleep(Wait::from_millis(10)).await;
    }
    panic!("waited for {}", what);
}

impl Desk {
    /// Ask, with trading on; the chat.
    async fn ask(&self, chat: Option<i64>, message: &str) -> i64 {
        let mut body = json!({"message": message, "trading_enabled": true});
        if let Some(chat) = chat {
            body["conversation_id"] = json!(chat);
        }
        let (_, f, raw) = self.h.chat("/agent/api/chat/stream", body).await;
        idle(&self.h).await;
        f[0]["conversation_id"].as_i64().expect(&raw)
    }

    /// The feed says a price of NIFTY.
    fn tick(&self, price: f64) {
        let tick = NormalizedTick {
            symbol: "NIFTY".into(),
            exchange: "NSE_INDEX".into(),
            ltp: price,
            ..Default::default()
        };
        self.h.ctx().websocket.emit(Arc::new(FeedEvent::Tick(tick)));
    }

    /// Until the app follows `n` instruments for the bots.
    async fn follows(&self, n: usize) {
        let prices = &self.h.ctx().agent.watches().prices;
        wait_for("the prices to be followed", || prices.keys().len() == n).await;
    }

    /// Until the model was asked `n` times in all, and has answered.
    async fn asked(&self, n: usize) {
        let asked = || self.h.fake.sent().len() >= n;
        wait_for("the bot to come back", asked).await;
        idle(&self.h).await;
        assert_eq!(self.h.fake.sent().len(), n);
    }

    async fn rows(&self, chat: i64) -> Vec<Value> {
        let path = format!("/agent/api/conversations/{}/watches", chat);
        let (s, v) = self.h.json("GET", &path, None).await;
        assert_eq!(s, StatusCode::OK, "{}", v);
        v["data"].as_array().unwrap().clone()
    }

    async fn one(&self, chat: i64) -> Value {
        let rows = self.rows(chat).await;
        assert_eq!(rows.len(), 1, "{:?}", rows);
        rows[0].clone()
    }

    /// The last thing the app said in the chat by itself.
    async fn opening(&self, chat: i64) -> (String, String) {
        let messages = chat_of(&self.h, chat).await["messages"].clone();
        let mut all = messages.as_array().unwrap().iter().rev();
        let own = all.find(|m| m["origin"].is_string()).unwrap();
        let text = |name: &str| own[name].as_str().unwrap().to_string();
        (text("origin"), text("content"))
    }

    /// The broker's order book holds order 2504 and no other, as `status`.
    fn book(&self, status: &str) {
        *self.mock.order_book.lock() = Some(Ok(vec![broker_order("2504", status)]));
    }

    /// An order's update arrives.
    fn update(&self, change: impl FnOnce(&mut OrderUpdate)) {
        let mut update = OrderUpdate {
            mode: "live".into(),
            orderid: "2504".into(),
            symbol: "SBIN".into(),
            exchange: "NSE".into(),
            action: "BUY".into(),
            quantity: Quantity::from(50),
            order_status: "complete".into(),
            filled_quantity: Quantity::from(50),
            average_price: 801.5,
            ..Default::default()
        };
        change(&mut update);
        self.h.ctx().bus.publish(Event::OrderUpdate(update));
    }

    /// A watch on `orderid`, without a model that sets it.
    fn watch_order(&self, chat: i64, orderid: &str, sandbox: bool) -> i64 {
        let app = self.h.ctx();
        let account = crate::agent::unattended::ties::account_now(app);
        let order = Target::Order(WatchedOrder {
            orderid: orderid.into(),
            sandbox,
            account: account.filter(|_| !sandbox),
        });
        let now = app.now();
        let new = NewWatch {
            user: USER,
            bot: None,
            conversation: chat,
            symbol: "SBIN",
            exchange: "NSE",
            target: &order,
            note: "Place the stop",
            price: None,
            expires_at: now + Duration::days(1),
            set_with: &Default::default(),
            outside: false,
        };
        let conn = app.sqlite.conn().unwrap();
        store::add(&conn, &new, now).unwrap().unwrap()
    }

    /// What waits in the Inbox, once what is watched was looked at again and
    /// it is `n`.
    async fn inbox_has(&self, n: usize) -> Vec<Value> {
        for _ in 0..100 {
            self.h.ctx().agent.watches().changed();
            tokio::time::sleep(Wait::from_millis(100)).await;
            let items = inbox(&self.h).await;
            if items.len() == n {
                return items;
            }
        }
        panic!("waited for {} in the Inbox", n);
    }

    fn orders(&self) -> &Orders {
        &self.h.ctx().agent.watches().orders
    }

    /// An answer that was due while the chat still wrote one is tried again a
    /// while later: that while has passed.
    fn tries_again(&self) {
        self.h
            .t
            .clock
            .advance(Duration::from_std(TRY_AGAIN).unwrap());
        self.h.ctx().agent.unattended().ring();
    }

    /// Give the app's tasks the time to do what they should not.
    async fn nothing_comes(&self, asked: usize) {
        self.orders().look();
        tokio::time::sleep(Wait::from_millis(300)).await;
        look(self.h.ctx()).await;
        idle(&self.h).await;
        assert_eq!(self.h.fake.sent().len(), asked);
    }
}

pub(super) fn broker_order(id: &str, status: &str) -> Order {
    Order {
        order_id: id.into(),
        exchange_order_id: None,
        symbol: "SBIN".into(),
        exchange: "NSE".into(),
        side: "BUY".into(),
        quantity: 50,
        filled_quantity: 0,
        pending_quantity: 50,
        price: 800.0,
        trigger_price: 0.0,
        average_price: 0.0,
        order_type: "LIMIT".into(),
        product: "MIS".into(),
        status: status.into(),
        validity: "DAY".into(),
        order_timestamp: "09-Oct-2026 09:30:00".into(),
        exchange_timestamp: None,
        rejection_reason: None,
        order_tag: None,
        reported_filled_quantity: None,
    }
}

fn price_watch() -> Value {
    json!({
        "symbol": "NIFTY", "exchange": "NSE_INDEX", "when": "above 24,450",
        "note": "Check the straddle",
    })
}

fn order_watch() -> Value {
    json!({"order_id": "2504", "note": "Place the stop"})
}

/// A chat in which the bot set a watch on NIFTY, and a model that answers
/// `after` from there on.
async fn with_price_watch(after: Vec<Reply>) -> (Desk, i64) {
    let mut script = vec![page::calls("watch_price", price_watch()), says("I watch.")];
    script.extend(after);
    let d = desk(script).await;
    let chat = d.ask(None, "tell me when NIFTY crosses 24,450").await;
    d.follows(1).await;
    (d, chat)
}

/// The same with a watch on the broker's order 2504, which is open.
async fn with_order_watch(after: Vec<Reply>) -> (Desk, i64) {
    let mut script = vec![page::calls("watch_order", order_watch()), says("I watch.")];
    script.extend(after);
    let d = desk(script).await;
    d.book("open");
    let chat = d.ask(None, "place the stop once my order fills").await;
    (d, chat)
}

/// The price was there for a moment, between two of the web's looks.
#[tokio::test]
async fn a_price_that_is_met_brings_the_bot_back_once() {
    let (d, chat) = with_price_watch(vec![says("It broke out.")]).await;
    let row = d.one(chat).await;
    assert_eq!(
        told(&d.h, 1),
        format!("Watch #{}: NIFTY at or above 24,450.00 (now 24,380.00), until 10:00 IST on Fri 16 Oct. You come back to this chat when it is met; the trader can cancel it.", row["id"])
    );
    for price in [24_449.95, 24_452.3, 24_390.0, 24_460.0] {
        d.tick(price);
    }
    d.h.ctx().agent.unattended().ring();
    tokio::join!(look(d.h.ctx()), look(d.h.ctx()));
    d.asked(3).await;
    let (origin, said) = d.opening(chat).await;
    assert_eq!(origin, "watch");
    assert_eq!(said, "[Watch] NIFTY (NSE_INDEX) is at 24,452.30, at or above 24,450.00 as you watched for: Check the straddle");
    assert!(d.rows(chat).await.is_empty());
    d.tick(24_470.0);
    d.nothing_comes(3).await;
    d.follows(0).await;
}

/// The feed says nothing of the instrument: its price is asked for.
#[tokio::test]
async fn a_quiet_instrument_is_asked_for_over_the_api() {
    let (d, chat) = with_price_watch(vec![says("It broke out.")]).await;
    let first = d.one(chat).await["id"].as_i64().unwrap();
    let path = format!("/agent/api/conversations/{}/watches/{}", chat, first);
    assert_eq!(d.h.json("DELETE", &path, None).await.0, StatusCode::OK);
    d.follows(0).await;
    // A new one is asked for at once.
    let mut quote = d.mock.quotes.lock()["NSE_INDEX:NIFTY"].clone();
    quote.ltp = 24_460.0;
    d.mock.set_quote(quote);
    let app = d.h.ctx();
    let now = app.now();
    let level = crate::agent::watches::level::Level::parse("above 24450").unwrap();
    let new = NewWatch {
        user: USER,
        bot: None,
        conversation: chat,
        symbol: "NIFTY",
        exchange: "NSE_INDEX",
        target: &Target::Price(level),
        note: "Check the straddle",
        price: None,
        expires_at: now + Duration::days(1),
        set_with: &Default::default(),
        outside: false,
    };
    store::add(&app.sqlite.conn().unwrap(), &new, now)
        .unwrap()
        .unwrap();
    app.agent.watches().changed();
    d.asked(3).await;
    assert!(d.opening(chat).await.1.contains("is at 24,460.00"));
}

/// Nothing is watched while nobody is signed in, and it goes on at the next
/// sign-in.
#[tokio::test]
async fn nobody_watches_while_the_trader_is_signed_out() {
    let (mut d, chat) = with_price_watch(vec![says("It broke out.")]).await;
    d.h.ctx().sessions.clear();
    d.tick(24_452.3);
    d.nothing_comes(2).await;
    d.follows(0).await;
    d.tick(24_455.0);
    sign_in_again(&mut d.h);
    assert_eq!(d.one(chat).await["status"], "watching");
    d.follows(1).await;
    d.tick(24_460.0);
    d.asked(3).await;
    assert!(d.opening(chat).await.1.contains("is at 24,460.00"));
}

/// A watch places nothing: an order the bot asks for when it comes back
/// waits for the trader, and the Inbox shows it.
#[tokio::test]
async fn an_order_asked_for_when_it_is_met_waits_for_the_trader() {
    let (d, chat) = with_price_watch(vec![order(), says("Placed.")]).await;
    d.tick(24_452.3);
    d.asked(3).await;
    let waits = inbox(&d.h).await;
    assert_eq!(waits.len(), 1, "{:?}", waits);
    assert_eq!(
        (&waits[0]["kind"], &waits[0]["origin"]),
        (&json!("approval"), &json!("watch"))
    );
    let run = waits[0]["run_id"].clone();
    assert_eq!(times_sent(&run), 0, "nobody has approved it");
    let (s, v) = approve(&d.h, run.as_str().unwrap(), chat).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert_eq!(times_sent(&run), 1);
}

/// A watch whose time is over ends, and the price it waited for starts
/// nothing any more, also before anything looked.
#[tokio::test]
async fn one_whose_time_is_over_starts_nothing() {
    let (mut d, chat) = with_price_watch(vec![]).await;
    d.h.t.clock.advance(Duration::days(8));
    sign_in_again(&mut d.h);
    d.tick(24_452.3);
    d.nothing_comes(2).await;
    let row = d.one(chat).await;
    assert_eq!(row["status"], "expired");
    let path = format!("/agent/api/conversations/{}/watches/{}", chat, row["id"]);
    assert_eq!(d.h.json("DELETE", &path, None).await.0, StatusCode::OK);
    assert!(d.rows(chat).await.is_empty());
}

/// Web `TestRoutes`.
#[tokio::test]
async fn the_page_pauses_changes_and_cancels() {
    let (d, chat) = with_price_watch(vec![says("It broke out.")]).await;
    let row = d.one(chat).await;
    let pause = format!("/agent/api/watches/{}", row["id"]);
    let path = format!("/agent/api/conversations/{}/watches/{}", chat, row["id"]);
    let (s, v) =
        d.h.json("PATCH", &pause, Some(json!({"paused": true})))
            .await;
    assert_eq!(
        (s, &v["data"]["status"]),
        (StatusCode::OK, &json!("paused"))
    );
    d.follows(0).await;
    d.tick(24_452.3);
    d.nothing_comes(2).await;
    let all = d.h.json("GET", "/agent/api/bots/all/watches", None).await.1;
    assert_eq!(all["data"], json!([d.one(chat).await]));
    let go_on = Some(json!({"paused": false}));
    assert_eq!(
        d.h.json("PATCH", &pause, go_on.clone()).await.0,
        StatusCode::OK
    );
    d.follows(1).await;
    let (s, v) = d.h.json("PATCH", &path, Some(json!({}))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{}", v);
    let none = Some(json!({"send_to": []}));
    let (s, v) = d.h.json("PATCH", &path, none).await;
    assert_eq!((s, &v["data"]["send_to"]), (StatusCode::OK, &json!([])));
    for elsewhere in [
        format!(
            "/agent/api/conversations/{}/watches/{}",
            chat + 1,
            row["id"]
        ),
        format!("/agent/api/conversations/{}/watches/999", chat),
    ] {
        let (s, v) = d.h.json("DELETE", &elsewhere, None).await;
        assert_eq!(
            (s, &v["message"]),
            (StatusCode::NOT_FOUND, &json!("No such watch in this chat."))
        );
    }
    let (s, _) =
        d.h.json("GET", "/agent/api/conversations/77/watches", None)
            .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    d.tick(24_452.3);
    d.asked(3).await;
    let (s, v) = d.h.json("PATCH", &pause, go_on).await;
    assert_eq!(
        (s.as_u16(), &v["message"]),
        (
            409,
            &json!("This watch has already fired, expired or been cancelled.")
        )
    );
}

/// What sets no watch says why, so that the bot can do it right.
#[tokio::test]
async fn a_call_that_sets_nothing_says_why() {
    let price = |change: Value| {
        let mut args = price_watch();
        let changes = change.as_object().unwrap().clone();
        args.as_object_mut().unwrap().extend(changes);
        ("watch_price", args)
    };
    let of_order = |id: Value| ("watch_order", json!({"order_id": id, "note": "x"}));
    for ((tool, args), said) in [
        (
            price(json!({"when": "below 24,500"})),
            "Not set. NIFTY is at 24,380.00, already at or below 24,500.00.",
        ),
        (
            price(json!({"when": "crosses 24,500"})),
            "Not set. Say when as \"above <price>\" or \"below <price>\".",
        ),
        (
            price(json!({"note": " "})),
            "Not set. Say what to do when the price gets there.",
        ),
        (
            price(json!({"days": 31})),
            "Not set. A watch lasts 1 to 30 days.",
        ),
        (
            price(json!({"symbol": "NIFTEE"})),
            "Not set. NIFTEE is not listed on NSE_INDEX.",
        ),
        (
            ("watch_price", json!({"cancel": 999})),
            "No such watch in this chat.",
        ),
        (
            ("watch_price", json!({"change": 999, "send_to": []})),
            "Not changed. No such watch in this chat.",
        ),
        (
            of_order(json!("25 04")),
            "Not set. Give the order id as the broker gave it.",
        ),
        (
            of_order(json!("123")),
            "Not set. No order 123 is in today's order book.",
        ),
        (
            of_order(json!("2504")),
            "Not set. The order 2504 (BUY 50 SBIN, NSE) is already cancelled.",
        ),
    ] {
        let d = desk(vec![page::calls(tool, args.clone()), says("Ok.")]).await;
        d.book("cancelled");
        let chat = d.ask(None, "watch it").await;
        assert_eq!(told(&d.h, 1), said, "{}", args);
        assert!(d.rows(chat).await.is_empty());
    }
}

/// A broker that sends no order updates would bring nobody back.
#[tokio::test]
async fn an_order_is_not_watched_where_no_update_comes() {
    let script = vec![page::calls("watch_order", order_watch()), says("Ok.")];
    let d = desk(script).await;
    d.book("open");
    d.h.ctx()
        .runtime
        .pretend_order_source(OrderSource::NotStarted);
    d.ask(None, "watch it").await;
    let why = told(&d.h, 1);
    assert!(
        why.starts_with("Not set. The broker sends OpenAlgo no order updates"),
        "{}",
        why
    );
}

/// The order's own update brings the bot back, once, and only its own end.
#[tokio::test]
async fn an_order_that_ends_brings_the_bot_back_once() {
    let (d, chat) = with_order_watch(vec![says("The stop goes to 790.")]).await;
    let row = d.one(chat).await;
    assert_eq!(
        told(&d.h, 1),
        format!("Watch #{}: the order 2504 (BUY 50 SBIN, NSE), open now, until 10:00 IST on Sat 10 Oct. You come back to this chat when it completes, is rejected or is cancelled; the trader can cancel the watch.", row["id"])
    );
    // None of these is its end.
    d.update(|u| u.order_status = "open".into());
    d.update(|u| u.orderid = "2505".into());
    d.update(|u| u.mode = "analyze".into());
    d.update(|u| {
        u.order_status = "rejected".into();
        u.still_working = true;
    });
    d.update(|u| u.fill_only = true);
    d.nothing_comes(2).await;
    assert_eq!(d.one(chat).await["status"], "watching");
    d.update(|_| {});
    d.update(|_| {});
    d.asked(3).await;
    let (origin, said) = d.opening(chat).await;
    assert_eq!(origin, "watch");
    assert_eq!(said, "[Watch] Order 2504 (BUY 50 SBIN, NSE) is complete: 50 filled at 801.50. You watched it for: Place the stop");
    d.update(|_| {});
    d.nothing_comes(3).await;
}

/// Web `test_an_ending_seen_while_it_was_being_set_fires_it_at_once`: the
/// book still said open, and the update had come.
#[tokio::test]
async fn an_order_that_ends_while_its_watch_is_being_set_is_caught() {
    let script = vec![
        says("Hi."),
        page::calls("watch_order", order_watch()),
        says("I watch."),
        says("It is done."),
    ];
    let d = desk(script).await;
    d.book("open");
    let chat = d.ask(None, "hi").await;
    d.update(|u| u.order_status = "cancelled".into());
    d.ask(Some(chat), "tell me when 2504 ends").await;
    d.tries_again();
    d.asked(4).await;
    let said = d.opening(chat).await.1;
    assert!(
        said.contains("is cancelled, 50 of 50 filled first"),
        "{}",
        said
    );
}

/// One number may be an order of the sandbox's, of this account and of
/// another: each watch hears only its own.
#[tokio::test]
async fn an_order_number_of_another_book_ends_nothing() {
    let d = desk(vec![says("Hi."), says("Live."), says("Sandbox.")]).await;
    let chat = d.ask(None, "hi").await;
    let (live, sandbox) = (
        d.watch_order(chat, "2504", false),
        d.watch_order(chat, "2504", true),
    );
    let on =
        |rows: Vec<Value>| -> Vec<i64> { rows.iter().map(|r| r["id"].as_i64().unwrap()).collect() };
    connect(d.h.ctx(), "zerodha", "two");
    d.update(|_| {});
    d.nothing_comes(1).await;
    assert_eq!(on(d.rows(chat).await), [live, sandbox]);
    connect(d.h.ctx(), "zerodha", "AB1234");
    d.update(|_| {});
    d.asked(2).await;
    assert_eq!(on(d.rows(chat).await), [sandbox]);
    // Two starts are so far apart.
    d.h.t.clock.advance(Duration::seconds(3));
    d.update(|u| u.mode = "analyze".into());
    d.asked(3).await;
    assert!(d.rows(chat).await.is_empty());
}

/// An order that ended while nothing listened: at the next sign-in its book
/// is read, whether or not the broker's stream is up by then, and one it does
/// not show goes on being watched. So too where the stream was down before the
/// trader signed out, and no change of it says that something was missed.
#[tokio::test]
async fn an_end_that_was_missed_is_read_from_the_book() {
    for down_before in [false, true] {
        let mut d = desk(vec![says("Hi."), says("It is done.")]).await;
        d.book("open");
        let chat = d.ask(None, "hi").await;
        d.watch_order(chat, "2504", false);
        d.watch_order(chat, "777", false);
        let down = |d: &Desk| {
            let runtime = &d.h.ctx().runtime;
            runtime.pretend_order_source(OrderSource::NotStarted);
        };
        if down_before {
            down(&d);
            d.nothing_comes(1).await;
        }
        d.h.ctx().sessions.clear();
        d.nothing_comes(1).await;
        d.book("cancelled");
        down(&d);
        sign_in_again(&mut d.h);
        d.asked(2).await;
        let (_, told) = d.opening(chat).await;
        assert!(
            told.contains("2504 (BUY 50 SBIN, NSE) is cancelled"),
            "{}",
            told
        );
        assert_eq!(d.one(chat).await["orderid"], "777");
        // Read again, the book tells nothing new.
        d.orders().read_again();
        d.nothing_comes(2).await;
    }
}

/// A paused one does not start, and its order's end is not lost.
#[tokio::test]
async fn an_order_that_ended_while_its_watch_was_paused_is_told_when_it_goes_on() {
    let (d, chat) = with_order_watch(vec![says("It is done.")]).await;
    let pause = format!("/agent/api/watches/{}", d.one(chat).await["id"]);
    let set = |paused: bool| d.h.json("PATCH", &pause, Some(json!({"paused": paused})));
    assert_eq!(set(true).await.0, StatusCode::OK);
    d.update(|_| {});
    d.nothing_comes(2).await;
    assert_eq!(set(false).await.0, StatusCode::OK);
    d.asked(3).await;
    assert!(d.opening(chat).await.1.contains("is complete: 50 filled"));
}

/// The sandbox's own order, from its placement to its end.
#[tokio::test]
async fn a_sandbox_order_is_watched_without_a_brokers_stream() {
    let d = desk(vec![]).await;
    let app = d.h.ctx();
    app.runtime.pretend_order_source(OrderSource::None);
    app.sqlite.set_analyze_mode(true).unwrap();
    let placed = json!({
        "apikey": d.key, "strategy": "test", "symbol": "SBIN", "exchange": "NSE",
        "action": "BUY", "quantity": "1", "pricetype": "LIMIT", "product": "MIS",
        "price": "700",
    });
    let (s, v) = d.h.json("POST", "/api/v1/placeorder", Some(placed)).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    let id = v["orderid"].as_str().unwrap().to_string();
    let watch = json!({"order_id": id, "note": "Say so"});
    for reply in [
        page::calls("watch_order", watch),
        says("I watch."),
        says("Gone."),
    ] {
        d.h.fake.push(reply);
    }
    let chat = d.ask(None, "watch my order").await;
    assert!(told(&d.h, 1).contains("open now"), "{}", told(&d.h, 1));
    let cancel = json!({"apikey": d.key, "strategy": "test", "orderid": id});
    let (s, v) = d.h.json("POST", "/api/v1/cancelorder", Some(cancel)).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    d.asked(3).await;
    let said = d.opening(chat).await.1;
    assert!(
        said.contains(&format!("Order {} (BUY 1 SBIN, NSE) is cancelled", id)),
        "{}",
        said
    );
}

/// What a page said reaches a note, and what a broker said reaches the words
/// of a watch that fires. The trader edits the message above, and only these
/// stay: a save asked for in the trader's own turn still waits for them.
#[tokio::test]
async fn a_note_and_a_brokers_words_keep_the_chat_marked() {
    for (case, page_read, reason, waits) in [
        ("a page's note", true, "", true),
        ("a broker's words", false, page::PLANTED, true),
        ("neither", false, "", false),
    ] {
        let set = ("c1", "watch_order", order_watch().to_string());
        let mut first = vec![set];
        if page_read {
            first.insert(0, ("p", "read_page", "{}".to_string()));
        }
        let keep = json!({"action": "append", "text": page::PLANTED});
        let d = quiet_desk(vec![
            says("Hi."),
            Reply::Calls(first),
            says("I watch."),
            says("It is done."),
            page::calls("memory_update", keep),
            says("Kept."),
        ])
        .await;
        d.book("open");
        let h = &d.h;
        let chat = page::chat_of(&page::say(h, None, "Hi", json!([])).await);
        let asked = page::say(h, Some(chat), "Watch my order", json!([])).await;
        let above = format!(
            "/agent/api/conversations/{}/messages/{}",
            chat, asked[0]["user_message_id"]
        );
        let edit = async || {
            let (s, v) = h.json("DELETE", &above, None).await;
            assert_eq!(s, StatusCode::OK, "{}", v);
        };
        if page_read {
            edit().await;
        }
        d.update(|u| {
            u.order_status = "rejected".into();
            u.rejection_reason = reason.into();
        });
        d.asked(4).await;
        if !page_read {
            edit().await;
        }
        let saves = page::say(h, Some(chat), "Keep what you noted", json!([])).await;
        let cards = page::cards(&saves).len();
        assert_eq!(cards, usize::from(waits), "{}", case);
    }
}

/// Nobody reads the prices without a broker: the Inbox says so once, when it
/// has lasted, and settles it when one is connected again.
#[tokio::test]
async fn a_broker_that_is_gone_is_told_once() {
    let (d, _) = with_price_watch(vec![]).await;
    let app = d.h.ctx();
    app.set_broker_session(None);
    app.agent.watches().changed();
    tokio::time::sleep(Wait::from_millis(300)).await;
    assert!(inbox(&d.h).await.is_empty(), "it may come back");
    d.h.t.clock.advance(Duration::minutes(10));
    let told = d.inbox_has(1).await;
    assert_eq!(
        (&told[0]["kind"], &told[0]["origin"], &told[0]["subject"]),
        (
            &json!("failed"),
            &json!("watch"),
            &json!("The prices your bots watch for")
        )
    );
    let why = told[0]["text"].as_str().unwrap();
    assert!(why.contains("Log in to your broker"), "{}", why);
    app.agent.watches().changed();
    tokio::time::sleep(Wait::from_millis(300)).await;
    assert_eq!(inbox(&d.h).await.len(), 1, "said once");
    connect(app, "zerodha", "AB1234");
    d.inbox_has(0).await;
}

/// While the trader has an order to answer in the chat, what was met waits.
#[tokio::test]
async fn what_was_met_waits_while_the_chat_has_a_card() {
    let (d, chat) = with_price_watch(vec![order(), says("It broke out.")]).await;
    d.ask(Some(chat), "buy 1 SBIN").await;
    d.tick(24_452.3);
    d.nothing_comes(3).await;
    assert!(d.rows(chat).await.is_empty(), "it is a check-back now");
    let card = inbox(&d.h).await[0]["run_id"].clone();
    let no = json!({
        "run_id": card, "conversation_id": chat, "decisions": {"c9": false},
        "trading_enabled": true,
    });
    d.h.fake.push(says("And it is at 24,452."));
    let (s, v) = d.h.json("POST", "/agent/api/chat/confirm", Some(no)).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    idle(&d.h).await;
    later(&d.h, Duration::seconds(20)).await;
    d.asked(5).await;
    assert_eq!(d.opening(chat).await.0, "watch");
}

/// A bot whose account tools are off watches no order, which would be read
/// to it.
#[tokio::test]
async fn an_order_is_not_watched_without_the_account_tools() {
    let script = vec![page::calls("watch_order", order_watch()), says("Ok.")];
    let d = desk(script).await;
    d.book("open");
    change(&d.h, "builtin", json!({"toolkits": ["watch"]})).await;
    let chat = d.ask(None, "watch it").await;
    assert_eq!(
        told(&d.h, 1),
        format!("Not set. {}", crate::agent::tools::service::ACCOUNT_OFF)
    );
    assert!(d.rows(chat).await.is_empty());
}

/// They were switched off after it was set: the bot comes back as it said it
/// would, and is not told how the order ended.
#[tokio::test]
async fn an_order_watched_before_the_account_tools_went_tells_no_outcome() {
    let (d, chat) = with_order_watch(vec![says("It has ended.")]).await;
    change(&d.h, "builtin", json!({"toolkits": ["watch"]})).await;
    d.update(|_| {});
    d.asked(3).await;
    assert_eq!(
        d.opening(chat).await.1,
        "[Watch] Order 2504 has ended, and this bot's account tools are off, so how it ended is not told here. You watched it for: Place the stop"
    );
    assert!(d.rows(chat).await.is_empty());
}
