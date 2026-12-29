//! The SELL legs of an options multi-order go out only after every BUY leg
//! was placed in full (web openalgo#2973). The BUY legs go first because they
//! hedge the SELL legs; a refused hedge was reported and the option was sold
//! all the same, which left the trader short without it. A SELL that is held
//! back says so in its own row; the reply keeps its form.

use crate::api_v1_support::H;
use openalgo_desktop_lib::brokers::mock::{AfterSend, MockCall};
use openalgo_desktop_lib::db::sqlite::action_center;
use openalgo_desktop_lib::services::action_center_service as center;
use openalgo_desktop_lib::services::apikey_service::ApiKeyService;
use serde_json::{json, Value};

const PATH: &str = "/api/v1/optionsmultiorder";

fn leg(option_type: &str, action: &str) -> Value {
    json!({"offset": "ATM", "option_type": option_type, "action": action,
        "quantity": 65, "product": "NRML"})
}

/// `leg` with `fields` instead of its own.
fn with(mut leg: Value, fields: Value) -> Value {
    let fields = fields.as_object().unwrap().clone();
    leg.as_object_mut().unwrap().extend(fields);
    leg
}

fn order(legs: &[Value]) -> Value {
    json!({"strategy": "t", "underlying": "NIFTY", "exchange": "NSE_INDEX",
        "expiry_date": "06OCT26", "legs": legs})
}

/// The orders that reached the broker, by side.
fn sent(h: &H) -> Vec<&'static str> {
    let calls = h.mock.calls();
    let orders = calls.iter().filter_map(|c| match c {
        MockCall::PlaceOrder(o) => Some(o.action.as_str()),
        _ => None,
    });
    orders.collect()
}

/// What each leg's row says of it, in the order of the request.
fn statuses(reply: &Value) -> Vec<&str> {
    let rows = reply["results"].as_array().unwrap().iter();
    rows.map(|r| r["status"].as_str().unwrap()).collect()
}

/// The row of a SELL that was held back because of the BUY of leg `because`:
/// what every leg that failed has, and why in words a trader can act on.
fn held_back(row: &Value, leg_no: i64, because: i64) {
    assert_eq!(row["leg"], leg_no, "{row}");
    assert_eq!(row["action"], "SELL", "{row}");
    assert_eq!(row["status"], "error", "{row}");
    assert_eq!(row["offset"], "ATM", "{row}");
    assert!(row.get("orderid").is_none(), "{row}");
    assert!(row.as_object().unwrap().contains_key("strike"), "{row}");
    let why = row["message"].as_str().unwrap();
    for word in ["Not sent", "BUY", &format!("leg {because}"), "order book"] {
        assert!(why.contains(word), "{word}: {why}");
    }
}

/// The reply in analyzer mode or live: HTTP 200 and `status: success` with a
/// row for each leg, as the web answered until now.
async fn post(h: &H, legs: &[Value]) -> Value {
    let (s, v) = h.post(PATH, h.with_key(order(legs))).await;
    assert_eq!(s.as_u16(), 200, "{v}");
    assert_eq!(v["status"], "success", "{v}");
    assert_eq!(v["results"].as_array().unwrap().len(), legs.len(), "{v}");
    v
}

async fn live() -> H {
    let h = H::new().await;
    h.analyze(false);
    h
}

/// The broker answers the next order with a refusal.
fn refuses(h: &H) {
    let mut answers = h.mock.order_ids.lock();
    answers.push_back(Err("Insufficient margin".into()));
}

fn takes(h: &H, id: &str) {
    h.mock.order_ids.lock().push_back(Ok(id.into()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_leg_is_sold_after_a_refused_hedge() {
    let h = live().await;
    refuses(&h);
    let v = post(&h, &[leg("CE", "SELL"), leg("PE", "BUY")]).await;
    assert_eq!(sent(&h), ["BUY"], "{v}");
    assert_eq!(statuses(&v), ["error", "error"], "{v}");
    held_back(&v["results"][0], 1, 2);
    let why = v["results"][1]["message"].as_str().unwrap();
    assert!(why.contains("Insufficient margin"), "{why}");
    h.shutdown().await;
}

/// The hedge has no contract, so nothing at all is sent.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_leg_is_sold_when_the_hedge_has_no_contract() {
    let h = live().await;
    let hedge = with(leg("PE", "BUY"), json!({"offset": "BAD"}));
    let v = post(&h, &[leg("CE", "SELL"), hedge, leg("PE", "SELL")]).await;
    assert_eq!(sent(&h), [""; 0], "{v}");
    held_back(&v["results"][0], 1, 2);
    held_back(&v["results"][2], 3, 2);
    h.shutdown().await;
}

/// One of two hedges is refused. The other one is sent all the same: it
/// costs its premium, and nothing is sold against it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_hedge_has_to_be_placed() {
    let h = live().await;
    refuses(&h);
    takes(&h, "HEDGE-2");
    let v = post(&h, &[leg("CE", "BUY"), leg("CE", "SELL"), leg("PE", "BUY")]).await;
    assert_eq!(sent(&h), ["BUY", "BUY"], "{v}");
    assert_eq!(statuses(&v), ["error", "error", "success"], "{v}");
    held_back(&v["results"][1], 2, 1);
    assert_eq!(v["results"][2]["orderid"], "HEDGE-2", "{v}");
    h.shutdown().await;
}

/// A hedge in two orders, of which the broker takes the first alone. Its row
/// still says `success`, as on the web until now, with both orders below it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hedge_placed_in_part_is_no_hedge() {
    let h = live().await;
    takes(&h, "HALF");
    refuses(&h);
    let hedge = with(leg("PE", "BUY"), json!({"quantity": 130, "splitsize": 65}));
    let v = post(&h, &[leg("CE", "SELL"), hedge]).await;
    assert_eq!(sent(&h), ["BUY", "BUY"], "{v}");
    held_back(&v["results"][0], 1, 2);
    let hedge = &v["results"][1];
    assert_eq!(hedge["status"], "success", "{v}");
    assert_eq!(hedge["split_results"][0]["orderid"], "HALF", "{v}");
    assert_eq!(hedge["split_results"][1]["status"], "error", "{v}");
    h.shutdown().await;
}

/// More orders than a leg may have: nothing of it is sent, and no SELL.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_leg_is_sold_when_the_hedge_needs_too_many_orders() {
    let h = live().await;
    let hedge = with(leg("PE", "BUY"), json!({"quantity": 6565, "splitsize": 65}));
    let v = post(&h, &[leg("CE", "SELL"), hedge]).await;
    assert_eq!(sent(&h), [""; 0], "{v}");
    held_back(&v["results"][0], 1, 2);
    h.shutdown().await;
}

/// The answer to the hedge is lost. It may be at the broker, which is no
/// ground to sell, and the row does not say that it was refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_leg_is_sold_after_a_hedge_without_an_answer() {
    let h = live().await;
    let lost = (AfterSend::Dropped, "open");
    h.mock.after_send.lock().push_back(lost);
    let v = post(&h, &[leg("CE", "SELL"), leg("PE", "BUY")]).await;
    assert_eq!(sent(&h), ["BUY"], "{v}");
    held_back(&v["results"][0], 1, 2);
    let why = v["results"][0]["message"].as_str().unwrap();
    assert!(!why.contains("refused"), "{why}");
    h.shutdown().await;
}

/// Sandbox mode holds the same legs back: a hedge that is no whole lot.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sandbox_mode_sells_no_leg_after_a_refused_hedge() {
    let h = H::new().await;
    h.analyze(true);
    let hedge = with(leg("PE", "BUY"), json!({"quantity": 10}));
    let v = post(&h, &[leg("CE", "SELL"), hedge]).await;
    assert_eq!(v["mode"], "analyze", "{v}");
    assert_eq!(statuses(&v), ["error", "error"], "{v}");
    held_back(&v["results"][0], 1, 2);
    let why = v["results"][1]["message"].as_str().unwrap();
    assert!(why.contains("multiples of lot size"), "{why}");
    let book = serde_json::to_value(h.ctx.sandbox.orderbook().await.unwrap()).unwrap();
    let orders = book["data"]["orders"].as_array().map_or(0, Vec::len);
    assert_eq!(orders, 0, "{book}");
    assert_eq!(sent(&h), [""; 0]);
    h.shutdown().await;
}

/// The legs that never waited for one another still do not: a spread whose
/// hedge was placed, SELL legs alone, and a BUY after a SELL in the request.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_legs_are_sold_once_every_hedge_is_placed() {
    let split = with(leg("PE", "BUY"), json!({"quantity": 130, "splitsize": 65}));
    for (legs, want) in [
        (vec![leg("CE", "SELL"), split], vec!["BUY", "BUY", "SELL"]),
        (
            vec![leg("CE", "SELL"), leg("PE", "SELL")],
            vec!["SELL", "SELL"],
        ),
        (
            vec![leg("CE", "SELL"), leg("PE", "BUY")],
            vec!["BUY", "SELL"],
        ),
    ] {
        let h = live().await;
        let v = post(&h, &legs).await;
        assert_eq!(sent(&h), want, "{v}");
        assert!(statuses(&v).iter().all(|s| *s == "success"), "{v}");
        h.shutdown().await;
    }
}

/// A SELL that is refused holds nothing else back.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_sell_leg_holds_no_other_back() {
    let h = live().await;
    refuses(&h);
    takes(&h, "SOLD");
    let v = post(&h, &[leg("CE", "SELL"), leg("PE", "SELL")]).await;
    assert_eq!(sent(&h), ["SELL", "SELL"], "{v}");
    assert_eq!(statuses(&v), ["error", "success"], "{v}");
    h.shutdown().await;
}

/// Semi-Auto queues the order as one: no leg of it is sent while it waits,
/// and an approval sends the legs by the same rule. The queue then has
/// nothing more to send for it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_order_in_the_action_center_waits_and_sells_as_a_whole() {
    let h = live().await;
    ApiKeyService::set_order_mode(&h.ctx, "semi_auto").unwrap();
    let mut queued = Vec::new();
    for _ in 0..2 {
        let legs = [leg("CE", "SELL"), leg("PE", "BUY")];
        let (s, v) = h.post(PATH, h.with_key(order(&legs))).await;
        assert_eq!((s.as_u16(), &v["mode"]), (200, &json!("semi_auto")), "{v}");
        queued.push(v["pending_order_id"].as_i64().unwrap());
    }
    assert_eq!(sent(&h), [""; 0], "one request waits as one order");

    refuses(&h);
    let v = center::approve(&h.ctx, queued[0], "trader").await;
    assert_eq!(sent(&h), ["BUY"], "{}", v.body);
    let status = |id: i64| {
        let row = action_center::get(&h.ctx.sqlite.conn().unwrap(), id);
        row.unwrap().unwrap().broker_status
    };
    assert_eq!(status(queued[0]).as_deref(), Some("rejected"));

    center::approve(&h.ctx, queued[1], "trader").await;
    assert_eq!(sent(&h), ["BUY", "BUY", "SELL"]);
    assert_eq!(status(queued[1]).as_deref(), Some("open"));
    h.shutdown().await;
}
