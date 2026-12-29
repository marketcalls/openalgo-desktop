//! A whole run, live, that sells a straddle and then buys its call back, over
//! a broker that takes some of the legs only (web openalgo#2973). The node
//! behind the Multi-Leg node stands for the workflow's own stop or
//! square-off: a leg that is in the market must not lose it.

use super::w6_run::{history, save};
use super::*;
use crate::agent::tools::testkit::Kit;
use crate::brokers::mock::{AfterSend, MockCall};
use crate::brokers::types::Quote;

const CALL: &str = "NIFTY13OCT2624500CE";
const PUT: &str = "NIFTY13OCT2624500PE";

/// One run: its answer, its record, and the orders the broker got.
struct Ran {
    answer: Value,
    status: String,
    error: String,
    orders: Vec<String>,
}

impl Ran {
    /// Run the straddle and its exit over the broker `script` sets up.
    async fn over(script: impl FnOnce(&Kit)) -> Self {
        let kit = Kit::new();
        kit.mock.set_quote(Quote {
            symbol: "NIFTY".into(),
            exchange: "NSE_INDEX".into(),
            ltp: 24510.0,
            ..Default::default()
        });
        script(&kit);
        let nodes = json!([
            node("start", "start", json!({})),
            node(
                "legs",
                "optionsMultiOrder",
                json!({"strategy": "straddle", "underlying": "NIFTY", "expiryType": "current_week",
                    "action": "SELL", "quantity": 1, "priceType": "MARKET", "product": "NRML"})
            ),
            node(
                "exit",
                "placeOrder",
                json!({"symbol": CALL, "exchange": "NFO", "action": "BUY", "quantity": 75,
                    "priceType": "MARKET", "product": "NRML"})
            ),
        ]);
        let edges = json!([edge("start", "legs", None), edge("legs", "exit", None)]);
        let id = save(kit.app(), "Straddle", nodes, edges);
        let request = RunRequest {
            api_key: Some(Secret::new(kit.key.clone())),
            ..Default::default()
        };
        let answer = execute(kit.app(), id, request).await;
        let runs = history(kit.app(), id);
        assert_eq!(runs.len(), 1, "{answer}");
        let orders = kit.mock.calls().into_iter().filter_map(|c| match c {
            MockCall::PlaceOrder(o) => Some(format!("{} {}", o.action.as_str(), o.symbol)),
            _ => None,
        });
        Self {
            status: runs[0].status.clone(),
            error: runs[0].error.clone().unwrap_or_default(),
            orders: orders.collect(),
            answer,
        }
    }

    /// The run failed, its record begins with `said`, and the broker got both
    /// legs, and after them the exit when `with_exit`.
    fn failed(&self, said: &str, with_exit: bool) {
        assert_eq!(self.answer["status"], "error", "{}", self.answer);
        assert_eq!(self.status, "failed", "{}", self.answer);
        assert!(self.error.starts_with(said), "{}", self.error);
        assert_eq!(self.orders, self.expected(with_exit), "{}", self.answer);
    }

    fn expected(&self, with_exit: bool) -> Vec<String> {
        let mut all = vec![format!("SELL {CALL}"), format!("SELL {PUT}")];
        all.extend(with_exit.then(|| format!("BUY {CALL}")));
        all
    }
}

fn refuse() -> Result<String, String> {
    Err("Insufficient margin".into())
}

/// The call is sold and the put refused: the run is a failure that names the
/// put, and the exit of the short call still goes out.
#[tokio::test]
async fn a_short_leg_keeps_its_exit_when_the_other_leg_is_refused() {
    let ran = Ran::over(|kit| {
        let answers = [Ok("1".to_string()), refuse()];
        kit.mock.order_ids.lock().extend(answers);
    })
    .await;
    ran.failed("optionsMultiOrder: Leg 2 was not placed in full.", true);
    let log = ran.answer["logs"].to_string();
    assert!(log.contains("the nodes after it still run"), "{log}");
    assert!(!log.contains("Stopping this branch"), "{log}");
}

/// The answer to the call is lost and the put is sold: the call may be there,
/// the put is, and the run goes on to the exit.
#[tokio::test]
async fn a_short_leg_keeps_its_exit_when_the_other_has_no_answer() {
    let ran = Ran::over(|kit| {
        let lost = (AfterSend::Dropped, "open");
        kit.mock.after_send.lock().push_back(lost);
    })
    .await;
    ran.failed(
        "optionsMultiOrder: Leg 1 was not placed in full, or the broker did not confirm it. \
         It may be placed: check the order book",
        true,
    );
}

/// No leg is known to be placed: the exit would open a position of its own, so
/// the branch stops, as it does after a Place Order that failed or had no
/// answer (FR-FLOW-06, FR-FLOW-12).
#[tokio::test]
async fn nothing_follows_a_straddle_that_was_not_placed() {
    let ran = Ran::over(|kit| kit.mock.order_ids.lock().extend([refuse(), refuse()])).await;
    let both = "optionsMultiOrder: Leg 1 and leg 2 were not placed in full";
    ran.failed(&format!("{both}. Check the order book"), false);
    let ran = Ran::over(|kit| {
        let lost = (AfterSend::Dropped, "open");
        kit.mock.after_send.lock().extend([lost, lost]);
    })
    .await;
    ran.failed(
        &format!("{both}, or the broker did not confirm them."),
        false,
    );
}

/// Both legs placed: the run is a success and goes on.
#[tokio::test]
async fn a_straddle_placed_in_full_is_followed_by_its_exit() {
    let ran = Ran::over(|_| {}).await;
    assert_eq!(ran.answer["status"], "success", "{}", ran.answer);
    assert_eq!((ran.status.as_str(), ran.error.as_str()), ("completed", ""));
    assert_eq!(ran.orders, ran.expected(true));
}
