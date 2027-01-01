//! An automation that an order starts, through the app's own tasks and a
//! whole answer: the trader's order starts it, and the order its own run
//! places starts nothing.

use super::bots::{said, sbin, tools_of};
use super::follow_ups::until;
use super::live::{chat_of, idle};
use super::watches::broker_order;
use super::*;
use crate::agent::bots::lasting::has_read_outside;
use crate::agent::bots::levels::{store as level_store, Level};
use crate::agent::bots::store::Owner;
use crate::agent::settings;
use crate::agent::tools::orders::AGENT_STRATEGY;
use crate::agent::tools::testkit::{map, Kit};
use crate::brokers::mock::{MockBroker, MockCall};
use crate::events::{Event, OrderUpdate};
use crate::quantity::Quantity;
use chrono::Duration;

/// A trader with a broker connected, whose built-in bot, which may do all
/// there is, has an automation for orders that fill.
struct Desk {
    h: Harness,
    mock: Arc<MockBroker>,
    key: String,
    routine: i64,
}

async fn desk(script: Vec<Reply>) -> Desk {
    let kit = Kit::new();
    kit.analyzer(false);
    kit.price("SBIN", "NSE", 800.0);
    settings::update(kit.app(), &map(json!({"trading_enabled": true}))).unwrap();
    let Kit { t, mock, key } = kit;
    let h = signed_in(t, script).await;
    {
        let conn = h.ctx().sqlite.conn().unwrap();
        let owner = Owner {
            user: USER.into(),
            bot: None,
        };
        level_store::set_bot(&conn, &owner, Level::Full).unwrap();
    }
    let body = json!({
        "name": "Fills", "task": "Buy one more.", "trigger": "event",
        "event": {"on": "order_filled"}, "options": {"trading_enabled": true},
    });
    let path = "/agent/api/bots/builtin/routines";
    let (s, v) = h.json("POST", path, Some(body)).await;
    assert_eq!(s, StatusCode::CREATED, "{}", v);
    assert_eq!(v["data"]["described"], "When an order of yours fills");
    h.t.clock.advance(Duration::minutes(1));
    Desk {
        routine: v["data"]["id"].as_i64().unwrap(),
        h,
        mock,
        key,
    }
}

impl Desk {
    /// The trader's own program places an order; its number.
    async fn places(&self) -> String {
        let body = json!({
            "apikey": self.key, "strategy": "My EMA", "symbol": "SBIN", "exchange": "NSE",
            "action": "BUY", "quantity": 50, "pricetype": "MARKET", "product": "MIS",
        });
        let (s, v) = self.h.json("POST", "/api/v1/placeorder", Some(body)).await;
        assert_eq!(s, StatusCode::OK, "{}", v);
        v["orderid"].as_str().unwrap().to_string()
    }

    /// The broker says an order filled, or one fill of it.
    fn fills(&self, orderid: &str, fill_only: bool) {
        self.h.ctx().bus.publish(Event::OrderUpdate(OrderUpdate {
            mode: "live".into(),
            orderid: orderid.into(),
            symbol: "SBIN".into(),
            exchange: "NSE".into(),
            action: "BUY".into(),
            quantity: Quantity::from(50),
            order_status: "complete".into(),
            filled_quantity: Quantity::from(50),
            fill_only,
            ..Default::default()
        }));
    }

    fn at_the_broker(&self) -> usize {
        let calls = self.mock.calls();
        let placed = calls
            .iter()
            .filter(|c| matches!(c, MockCall::PlaceOrder(_)));
        placed.count()
    }

    fn one<T: rusqlite::types::FromSql>(&self, sql: &str, of: &str) -> Option<T> {
        let conn = self.h.ctx().sqlite.conn().unwrap();
        conn.query_row(sql, [of], |r| r.get(0)).ok()
    }

    /// Until whether an order that filled starts anything is decided.
    async fn decided(&self, orderid: &str) {
        let sql = "SELECT 1 FROM ag_routine_noticed WHERE event LIKE 'order_filled:%:' || ?1";
        let is_so = || self.one::<i64>(sql, orderid).is_some();
        until("the order to be looked at", is_so).await;
    }

    /// Until the model was asked `n` times in all, and has answered.
    async fn asked(&self, n: usize) {
        until("the run", || self.h.fake.sent().len() >= n).await;
        idle(&self.h).await;
        assert_eq!(self.h.fake.sent().len(), n);
    }

    async fn runs(&self) -> Vec<Value> {
        let path = format!("/agent/api/routines/{}/runs", self.routine);
        let (s, v) = self.h.json("GET", &path, None).await;
        assert_eq!(s, StatusCode::OK, "{}", v);
        v["data"].as_array().unwrap().clone()
    }
}

/// Whatever level the bot has and whatever the automation may: its order
/// waits for the trader, and when it fills it starts no run.
#[tokio::test]
async fn the_traders_order_starts_it_and_its_own_order_starts_nothing() {
    let d = desk(vec![sbin(), said("Placed.")]).await;
    let first = d.places().await;
    d.fills(&first, false);
    d.asked(1).await;
    assert_eq!(d.at_the_broker(), 1, "the run's order waits");
    let run = d.runs().await.remove(0);
    assert_eq!(
        (&run["source"], &run["finished_at"]),
        (&json!("event"), &Value::Null)
    );
    let chat = run["conversation_id"].as_i64().unwrap();
    let shown = chat_of(&d.h, chat).await;
    let told = shown["messages"][0]["content"].as_str().unwrap();
    assert!(
        told.starts_with(&format!(
            "[Routine] Fills, started because order {} (BUY 50 SBIN) filled at ",
            first
        )),
        "{}",
        told
    );
    assert!(has_read_outside(&d.h.ctx().sqlite.conn().unwrap(), chat).unwrap());

    let yes = json!({
        "run_id": shown["open_requests"][0]["run_id"], "conversation_id": chat,
        "trading_enabled": true, "decisions": {"c9": true},
    });
    let (s, _, raw) = d.h.chat("/agent/api/chat/confirm", yes).await;
    assert_eq!(s, StatusCode::OK, "{}", raw);
    d.asked(2).await;
    assert_eq!(d.at_the_broker(), 2);
    let sql = "SELECT orderid FROM strategy_order_tags WHERE strategy = ?1";
    let own = || d.one::<String>(sql, AGENT_STRATEGY);
    until("its order to be written down", || own().is_some()).await;
    let own = own().unwrap();
    assert_ne!(own, first);
    d.fills(&own, false);
    d.decided(&own).await;
    // And it does so for the next one of the trader's.
    assert_eq!(d.runs().await.len(), 1);
    d.h.fake.push(said("Seen."));
    let second = d.places().await;
    d.fills(&second, false);
    d.asked(3).await;
    assert_eq!(d.runs().await.len(), 2);
}

/// One fill says nothing of the order: its broker is asked.
#[tokio::test]
async fn one_fill_of_an_order_is_not_the_orders() {
    let d = desk(vec![said("Seen.")]).await;
    let order = d.places().await;
    *d.mock.order_book.lock() = Some(Ok(vec![broker_order(&order, "open")]));
    d.fills(&order, true);
    let asked = || {
        let calls = d.mock.calls();
        calls.iter().any(|c| matches!(c, MockCall::OrderBook))
    };
    until("the broker to be asked", asked).await;
    assert!(d.runs().await.is_empty());
    *d.mock.order_book.lock() = Some(Ok(vec![broker_order(&order, "complete")]));
    d.h.t.clock.advance(Duration::seconds(31));
    d.asked(1).await;
    assert_eq!(d.runs().await.len(), 1);
}

/// Nothing happened, so there is nothing to place an order for.
#[tokio::test]
async fn run_now_of_it_is_a_test_without_order_tools() {
    let d = desk(vec![said("I would buy one more.")]).await;
    let path = format!("/agent/api/routines/{}/run", d.routine);
    let (s, v) = d.h.json("POST", &path, Some(json!({}))).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    d.asked(1).await;
    assert!(!tools_of(&d.h, 0).iter().any(|t| t.contains("order")));
    let chat = d.runs().await[0]["conversation_id"].as_i64().unwrap();
    let told = chat_of(&d.h, chat).await["messages"][0]["content"].clone();
    assert!(
        told.as_str()
            .unwrap()
            .contains("This is a test: no event happened."),
        "{}",
        told
    );
}
