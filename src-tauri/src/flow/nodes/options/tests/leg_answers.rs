//! What the Multi-Leg node makes of its legs' rows. `optionsmultiorder`
//! answers `success` with a row for each leg, whatever became of them (web
//! openalgo#2973), and the node went by that word alone: the run logged a
//! spread as placed when its hedge was refused. Each leg's row says it, and so
//! does each order of a leg that was split.

use super::*;
use crate::flow::contract::client::UNKNOWN_OUTCOME;
use crate::flow::contract::model::Graph;
use crate::flow::executor::walk::Walk;
use crate::flow::nodes::NodeRegistry;

/// A run of a bull call spread with a Log node behind it.
struct Spread {
    /// What the nodes that read the result find.
    kept: Value,
    /// The failure the run has, if any.
    said: Option<String>,
    /// The node behind it ran.
    went_on: bool,
    log: Vec<(String, String)>,
}

impl Spread {
    async fn answered(reply: Value) -> Self {
        let run = Run::new();
        run.reply(
            "expiry",
            json!({"status": "success", "data": ["04-NOV-26", "11-NOV-26"]}),
        )
        .reply("optionsmultiorder", reply);
        let nodes = json!([
            {"id": "legs", "type": "optionsMultiOrder", "data": {"underlying": "NIFTY",
                "strategy": "bull_call_spread", "quantity": 1, "expiryType": "current_week",
                "outputVariable": "multi"}},
            {"id": "after", "type": "log", "data": {"message": "after"}}]);
        let edges = json!([{"id": "e", "source": "legs", "target": "after"}]);
        let graph = Graph::parse(&nodes, &edges).unwrap();
        let registry = NodeRegistry::default();
        let mut walk = Walk::new(&graph, &registry, &run.ctx);
        walk.visit("legs", 0).await.unwrap();
        assert!(walk.errors.len() < 2, "{:?}", walk.errors);
        let said = walk.errors.first().map(|e| pyfmt::str(&e["message"]));
        Self {
            kept: run.ctx.vars.get("multi").unwrap_or_default(),
            said,
            went_on: run.messages().iter().any(|m| m == "[LOG] after"),
            log: run.log(),
        }
    }

    /// The reply the client gives when every order had an answer.
    async fn with_rows(rows: Value) -> Self {
        Self::answered(json!({"status": "success", "underlying": "NIFTY", "results": rows})).await
    }

    /// How often the result is in the log as an error, and as a plain line.
    fn result_lines(&self) -> (usize, usize) {
        let count = |level: &str| {
            self.log
                .iter()
                .filter(|(l, m)| l == level && m.starts_with("Options multi-order result"))
                .count()
        };
        (count("error"), count("info"))
    }
}

/// The rows of a spread: its BUY leg and its SELL leg.
fn legs(buy: &Value, sell: &Value) -> Value {
    let row = |leg: i64, action: &str, more: &Value| {
        let mut row = json!({"leg": leg, "option_type": "CE", "action": action, "offset": "ATM"});
        if let (Some(row), Some(more)) = (row.as_object_mut(), more.as_object()) {
            row.extend(more.clone());
        }
        row
    };
    json!([row(1, "BUY", buy), row(2, "SELL", sell)])
}

fn placed() -> Value {
    json!({"status": "success", "orderid": "1"})
}

fn refused() -> Value {
    json!({"status": "error", "message": "Insufficient margin"})
}

/// A leg of two orders, of which the second has `second`'s answer.
fn split(second: Value) -> Value {
    let mut last = json!({"order_num": 2, "quantity": 10});
    if let (Some(last), Some(more)) = (last.as_object_mut(), second.as_object()) {
        last.extend(more.clone());
    }
    json!({"status": "success", "split_results": [
        {"order_num": 1, "quantity": 65, "status": "success", "orderid": "1"}, last]})
}

/// A spread with a leg that is missing, or placed in part, is a failure that
/// names the leg. The nodes behind it run when a leg is in the market: they
/// may be its stop or its square-off, and without them it stood there alone.
#[tokio::test]
async fn a_spread_with_a_missing_leg_fails_and_what_is_placed_keeps_its_exit() {
    for (buy, sell, named, goes_on) in [
        (refused(), refused(), "Leg 1 and leg 2 were", false),
        (refused(), placed(), "Leg 1 was", true),
        (placed(), refused(), "Leg 2 was", true),
        (split(refused()), placed(), "Leg 1 was", true),
        (split(refused()), refused(), "Leg 1 and leg 2 were", true),
    ] {
        let rows = legs(&buy, &sell);
        let spread = Spread::with_rows(rows.clone()).await;
        assert_eq!(
            spread.said,
            Some(format!(
                "{named} not placed in full. Check the order book, then place what is missing yourself."
            ))
        );
        assert_eq!(spread.went_on, goes_on, "{:?}", spread.log);
        // The rows are there for the nodes that read them.
        assert_eq!(spread.kept["results"], rows);
        assert_eq!(spread.kept["status"], "error");
        assert_eq!(spread.result_lines(), (1, 0), "{:?}", spread.log);
    }
}

/// An order the broker did not confirm may be placed. The client marks such a
/// reply, but not which row it is, and gives it no message of its own: the run
/// said "node failed". It says now that the leg may be there, and never that
/// it is missing: a trader who sold it again would be short twice.
#[tokio::test]
async fn a_leg_without_an_answer_may_be_placed_and_the_run_says_so() {
    let lost = json!({"status": "error", "message":
        "The broker did not confirm whether this order was placed."});
    let one = "was not placed in full, or the broker did not confirm it. It may be placed: \
               check the order book before you place it again.";
    let both = "were not placed in full, or the broker did not confirm them. They may be placed: \
                check the order book before you place them again.";
    for (buy, sell, said, goes_on) in [
        (placed(), lost.clone(), format!("Leg 2 {one}"), true),
        (split(lost.clone()), placed(), format!("Leg 1 {one}"), true),
        (
            refused(),
            lost.clone(),
            format!("Leg 1 and leg 2 {both}"),
            false,
        ),
        (
            lost.clone(),
            lost.clone(),
            format!("Leg 1 and leg 2 {both}"),
            false,
        ),
    ] {
        let rows = legs(&buy, &sell);
        let spread = Spread::answered(json!({"status": "error", "error": null, "code": 200,
            "error_type": UNKNOWN_OUTCOME, "underlying": "NIFTY", "results": rows}))
        .await;
        assert_eq!(spread.said, Some(said));
        assert_eq!(spread.went_on, goes_on, "{:?}", spread.log);
        assert_eq!(spread.kept["results"], rows);
        assert_eq!(spread.kept["error_type"], UNKNOWN_OUTCOME);
        assert_eq!(spread.result_lines(), (1, 0), "{:?}", spread.log);
    }
}

/// Every leg placed, each order of a split one too, is a success as before,
/// and so is an order that waits in the Action Center, which has no rows.
#[tokio::test]
async fn a_spread_with_every_leg_placed_is_a_success() {
    for rows in [legs(&split(placed()), &placed()), Value::Null, json!([])] {
        let spread = Spread::with_rows(rows).await;
        assert_eq!(spread.said, None);
        assert!(spread.went_on, "{:?}", spread.log);
        assert_eq!(spread.kept["status"], "success");
        assert!(spread.kept.get("message").is_none(), "{}", spread.kept);
        assert_eq!(spread.result_lines(), (0, 1), "{:?}", spread.log);
    }
}

/// A reply without rows says why itself, and nothing behind it runs.
#[tokio::test]
async fn a_refused_multi_order_keeps_its_own_words() {
    let why = "No legs provided in the request";
    let spread = Spread::answered(json!({"status": "error", "error": why, "code": 400})).await;
    assert_eq!(spread.said.as_deref(), Some(why));
    assert!(!spread.went_on, "{:?}", spread.log);
}
