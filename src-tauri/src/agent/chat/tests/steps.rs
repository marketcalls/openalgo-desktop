//! What a trader is told while an answer runs and of each of its steps,
//! through the chat route.

use super::live::{asked_until_words, chat_of, held, idle};
use super::*;
use crate::agent::tools::answer::wrapped;

/// The status frames of a stream, as (phrase, step).
fn line(raw: &str) -> Vec<(String, String)> {
    let text = |f: &Value, key: &str| f[key].as_str().unwrap().to_string();
    every_frame(raw)
        .iter()
        .filter(|f| f["type"] == "status")
        .map(|f| (text(f, "phrase"), text(f, "step")))
        .collect()
}

/// A tool that answers this payload.
struct Answers(ToolSpec, Value);

#[async_trait]
impl AgentTool for Answers {
    fn spec(&self) -> &ToolSpec {
        &self.0
    }
    async fn call(&self, _: &ToolCtx, _: Map<String, Value>) -> ToolOutcome {
        wrapped(self.0.name, &self.1, &[])
    }
}

/// A real order tool's name whose order the broker rejects.
fn rejected(_: &ToolCtx) -> Vec<Arc<dyn AgentTool>> {
    let spec = echo("place_order", true).spec().clone();
    let said = json!({"ok": false, "message": "RMS: margin short. Do not call the tool again."});
    vec![Arc::new(Answers(spec, said))]
}

/// [`rejected`], but the broker's answer was lost.
fn lost(_: &ToolCtx) -> Vec<Arc<dyn AgentTool>> {
    let spec = echo("place_order", true).spec().clone();
    let said = json!({"ok": false, "status": "unknown", "message": "It is not known."});
    vec![Arc::new(Answers(spec, said))]
}

const fn only(build: fn(&ToolCtx) -> Vec<Arc<dyn AgentTool>>) -> ToolGroup {
    ToolGroup {
        build,
        ..TEST_TOOLKITS[0]
    }
}

const REJECTED: &[ToolGroup] = &[only(rejected)];
const LOST: &[ToolGroup] = &[only(lost)];
const NO_ORDERS: &[ToolGroup] = &[only(|_| vec![echo("get_quote", false)])];

/// The web's `test_an_api_model_s_turn_says_what_it_does_and_stores_none_of_it`.
#[tokio::test]
async fn an_answer_says_what_it_does_and_stores_none_of_it() {
    let quote = ("c1", "get_quote", r#"{"symbol":"INFY"}"#.to_string());
    let h = harness(vec![
        Reply::Calls(vec![quote]),
        Reply::Text(vec!["It is up."]),
    ])
    .await;
    h.ctx().agent.set_toolkits(TEST_TOOLKITS);
    let (_, f, raw) = h
        .chat("/agent/api/chat/stream", json!({"message": "quote INFY"}))
        .await;
    let said = line(&raw);
    let pair = |phrase: &str, step: &str| (phrase.to_string(), step.to_string());
    assert!(
        said.contains(&pair("Checking the INFY price", "prices")),
        "{:?}",
        said
    );
    let all = types(&every_frame(&raw));
    let at = |kind: &str| all.iter().position(|t| t == kind).unwrap();
    assert_eq!(at("status"), at("tool_start") + 1, "{:?}", all);
    assert_eq!(all.last().unwrap(), "done");
    let v = chat_of(&h, f[0]["conversation_id"].as_i64().unwrap()).await;
    assert_eq!(v["messages"][1]["content"], "It is up.");
    assert!(!v.to_string().contains("Checking the INFY price"));
    assert_eq!(v["messages"][1]["tools"][0]["at"], 0);
}

/// The model goes quiet right after a change its gap held back.
#[tokio::test]
async fn a_line_held_back_goes_out_while_the_model_is_quiet() {
    let (reply, go_on) = held("One", Reply::Text(vec!["."]));
    let quote = ("c1", "get_quote", r#"{"symbol":"INFY"}"#.to_string());
    let h = harness(vec![Reply::Calls(vec![quote]), reply]).await;
    h.ctx().agent.set_toolkits(TEST_TOOLKITS);
    // The first words come right after the tool's end, inside the gap.
    let (_, mut body) = asked_until_words(&h, json!({"message": "quote INFY"})).await;
    let mut raw = String::new();
    while !line(&raw).iter().any(|(_, step)| step == "writing") {
        let next = within("the line", body.frame()).await.unwrap().unwrap();
        raw.push_str(&String::from_utf8_lossy(&next.into_data().unwrap()));
    }
    go_on.notify_one();
    drop(body);
    idle(&h).await;
}

async fn approve(h: &Harness, resumed_with: &'static [ToolGroup]) -> (Value, Value) {
    let (confirm, conv) = paused(h).await;
    h.ctx().agent.set_toolkits(resumed_with);
    let body = json!({
        "run_id": confirm["run_id"], "conversation_id": conv, "decisions": {"c9": true}
    });
    let (_, f, raw) = h.chat("/agent/api/chat/confirm", body).await;
    let end = f.iter().find(|f| f["type"] == "tool_end");
    let end = end.unwrap_or_else(|| panic!("{}", raw)).clone();
    let start = f.iter().find(|f| f["type"] == "tool_start").unwrap();
    assert_eq!(start["writes"], true, "{}", raw);
    let messages = chat_of(h, conv).await["messages"].clone();
    let last = messages.as_array().unwrap().last().unwrap().clone();
    (end, last["tools"][0].clone())
}

fn asks_to_buy() -> Vec<Reply> {
    let order = r#"{"symbol":"SBIN","quantity":1}"#.to_string();
    vec![
        Reply::Calls(vec![("c9", "place_order", order)]),
        Reply::Text(vec!["Done."]),
    ]
}

/// An order the broker rejected is said to have failed, live and in the
/// stored answer, whatever the model writes of it.
#[tokio::test]
async fn an_order_that_did_not_go_through_says_so_and_why() {
    let h = harness(asks_to_buy()).await;
    h.ctx().agent.set_toolkits(REJECTED);
    let (end, stored) = approve(&h, REJECTED).await;
    assert_eq!((&end["ok"], &end["failed"]), (&json!(true), &json!(true)));
    assert_eq!(end["reason"], "RMS: margin short.");
    assert!(end.get("unclear").is_none());
    for field in ["failed", "reason"] {
        assert_eq!(stored[field], end[field], "{}", stored);
    }
    assert_eq!(stored["writes"], true);
}

/// "It did not go through" would invite the trader to place it again.
#[tokio::test]
async fn an_order_whose_answer_was_lost_is_unclear_and_not_failed() {
    let h = harness(asks_to_buy()).await;
    h.ctx().agent.set_toolkits(LOST);
    let (end, stored) = approve(&h, LOST).await;
    assert_eq!(
        (&end["failed"], &end["unclear"], &end["reason"]),
        (&json!(false), &json!(true), &Value::Null)
    );
    assert_eq!(stored["unclear"], true, "{}", stored);
    assert!(stored.get("failed").is_none());
}

/// Trading was switched off between the card and Approve: nothing ran, and
/// the trader who approved it is told.
#[tokio::test]
async fn an_approved_order_that_may_no_longer_run_says_so() {
    let h = harness(asks_to_buy()).await;
    h.ctx().agent.set_toolkits(TEST_TOOLKITS);
    let (end, stored) = approve(&h, NO_ORDERS).await;
    assert_eq!((&end["ok"], &end["failed"]), (&json!(false), &json!(true)));
    assert_eq!(end["reason"], crate::agent::run::failures::SWITCHED_OFF);
    assert_eq!(stored["reason"], end["reason"]);
    // The model reads that it was not run.
    let sent = h.fake.sent().pop().unwrap().to_string();
    assert!(sent.contains(&json!(crate::agent::tool_guard::UNKNOWN_TOOL).to_string()));
}

/// The web's `test_the_notice_follows_the_call_that_reached_the_count`.
#[tokio::test]
async fn a_model_that_runs_in_a_circle_is_told_of_once_at_the_fifth_call() {
    let quote = |id| ("get_quote", id);
    let calls = ["c1", "c2", "c3", "c4", "c5", "c6"].map(quote);
    let calls = calls.map(|(name, id)| (id, name, r#"{"symbol":"INFY"}"#.to_string()));
    let h = harness(vec![Reply::Calls(calls.to_vec()), Reply::Text(vec!["."])]).await;
    h.ctx().agent.set_toolkits(TEST_TOOLKITS);
    let (_, f, _) = h
        .chat("/agent/api/chat/stream", json!({"message": "quote INFY"}))
        .await;
    let told: Vec<usize> = (0..f.len()).filter(|n| f[*n]["type"] == "notice").collect();
    assert_eq!(told.len(), 1);
    let at = told[0];
    assert_eq!(
        (&f[at - 1]["id"], &f[at + 1]["id"], &f[at]["level"]),
        (&json!("c5"), &json!("c5"), &json!("warning"))
    );
    assert_eq!(
        f[at]["message"],
        "The same step has run 5 times in this answer: Checking the INFY price. It may be stuck; Stop ends it."
    );
}
