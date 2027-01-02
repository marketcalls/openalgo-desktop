//! Questions with buttons (`ask_trader`, the web's openalgo#2608) in a whole
//! chat: they end the answer, the trader's answer is an ordinary message,
//! and it approves nothing.

use super::follow_ups::{answered, asked, queue, rows, settled, steer, until};
use super::live::{asked_until_words, held};
use super::*;
use crate::agent::conversations::store;
use crate::agent::tools::ask;

pub(super) const TOOLS: &[ToolGroup] = &[
    ask::GROUP,
    ToolGroup {
        key: "test",
        surfaces: Surfaces::ALL,
        requires: &[],
        order: 60,
        description: "",
        build: test_tools,
    },
];

const ORDER: &str = r#"{"symbol":"SBIN","quantity":1}"#;

fn question(text: &str) -> String {
    json!({"questions": [{"question": text, "options": ["Yes", "No"]}]}).to_string()
}

/// A model that asks the trader, with `beside` in the same message.
pub(super) fn asks(text: &str, beside: Vec<(&'static str, &'static str, String)>) -> Reply {
    let mut calls = vec![("q1", "ask_trader", question(text))];
    calls.extend(beside);
    Reply::Calls(calls)
}

fn open_approvals(h: &Harness, conv: i64) -> usize {
    let conn = h.ctx().sqlite.conn().unwrap();
    store::open_approvals(&conn, conv, h.ctx().now())
        .unwrap()
        .len()
}

/// Web `test_a_run_ends_with_the_question_and_asks_the_model_nothing_more`
/// and `test_a_reloaded_answer_keeps_its_questions`.
#[tokio::test]
async fn an_answer_ends_with_its_question_and_keeps_it() {
    let h = harness(vec![asks("Which expiry?", vec![])]).await;
    h.ctx().agent.set_toolkits(TOOLS);
    let (_, f, raw) = h
        .chat(
            "/agent/api/chat/stream",
            json!({"message": "sell my straddle"}),
        )
        .await;
    assert_eq!(
        types(&f),
        [
            "start",
            "usage",
            "tool_start",
            "tool_end",
            "question",
            "done"
        ],
        "{}",
        raw
    );
    assert_eq!(f[5]["reason"], "stop");
    assert_eq!(h.fake.sent().len(), 1, "the model is asked nothing more");
    let conv = f[0]["conversation_id"].as_i64().unwrap();
    let (_, v) = h
        .json("GET", &format!("/agent/api/conversations/{}", conv), None)
        .await;
    let notices = v["messages"][1]["notices"].as_array().unwrap();
    assert!(notices.contains(&f[4]), "{}", v["messages"][1]);
}

/// The rule of the brief: what the trader picks on the card is text for the
/// model. The order it asks for then waits for their approval.
#[tokio::test]
async fn an_answer_to_a_question_approves_no_order() {
    let h = harness(vec![
        asks("Place BUY 1 SBIN at market?", vec![]),
        Reply::Calls(vec![("c9", "place_order", ORDER.into())]),
    ])
    .await;
    h.ctx().agent.set_toolkits(TOOLS);
    let (_, f, _) = h
        .chat(
            "/agent/api/chat/stream",
            json!({"message": "buy 1 SBIN", "trading_enabled": true}),
        )
        .await;
    let conv = f[0]["conversation_id"].as_i64().unwrap();
    let (_, f, raw) = h
        .chat(
            "/agent/api/chat/stream",
            json!({
                "conversation_id": conv, "trading_enabled": true,
                "message": "Q: Place BUY 1 SBIN at market?\nA: Yes",
            }),
        )
        .await;
    assert_eq!(types(&f), ["start", "usage", "confirm"], "{}", raw);
    assert_eq!(f[2]["requirements"][0]["tool_name"], "place_order");
    assert_eq!(open_approvals(&h, conv), 1);
    assert_eq!(h.fake.sent().len(), 2, "the order has no answer yet");
}

/// Web `TestAskedInTheSameMessage`: a read beside a question runs, and a
/// call that needs approval is not asked for at all.
#[tokio::test]
async fn an_order_beside_a_question_is_not_asked_for() {
    let order = ("c9", "place_order", ORDER.to_string());
    let read = ("c2", "get_quote", r#"{"symbol":"SBIN"}"#.to_string());
    let h = harness(vec![
        asks("How many lots?", vec![order, read]),
        Reply::Text(vec!["One lot."]),
    ])
    .await;
    h.ctx().agent.set_toolkits(TOOLS);
    let (_, f, raw) = h
        .chat(
            "/agent/api/chat/stream",
            json!({"message": "buy SBIN", "trading_enabled": true}),
        )
        .await;
    assert_eq!(f.last().unwrap()["type"], "done", "{}", raw);
    let ran: Vec<&str> = f
        .iter()
        .filter(|f| f["type"] == "tool_end")
        .filter_map(|f| f["name"].as_str())
        .collect();
    assert_eq!(ran, ["ask_trader", "get_quote"]);
    let conv = f[0]["conversation_id"].as_i64().unwrap();
    assert_eq!(open_approvals(&h, conv), 0);
    // The model reads why with the trader's answer.
    h.chat(
        "/agent/api/chat/stream",
        json!({"message": "one", "conversation_id": conv}),
    )
    .await;
    let told = h.fake.sent()[1]["messages"].to_string();
    assert!(told.contains(&ask::alongside("place_order")), "{}", told);
}

/// A call that shows no card does not end the answer silently.
#[tokio::test]
async fn an_answer_goes_on_when_it_asked_nothing() {
    let nothing = r#"{"questions":[{"question":" "}]}"#;
    let h = harness(vec![
        Reply::Calls(vec![("q1", "ask_trader", nothing.into())]),
        Reply::Text(vec!["Which expiry?"]),
    ])
    .await;
    h.ctx().agent.set_toolkits(TOOLS);
    let (_, f, raw) = h
        .chat("/agent/api/chat/stream", json!({"message": "sell"}))
        .await;
    assert_eq!(
        types(&f)[2..],
        ["tool_start", "tool_end", "token", "usage", "done"],
        "{}",
        raw
    );
}

/// The list of questions sent as text, or in an object of its own, is refused
/// before the tool reads it, with the web's words (pydantic's, for its
/// `list[Any]`), and the model sends it again. The web's `parse_questions`
/// reads text too, but its every call passes that check first.
#[tokio::test]
async fn questions_sent_as_text_are_asked_for_again() {
    let listed = json!([{"question": "Which expiry?", "options": ["Weekly"]}]);
    for sent in [json!(listed.to_string()), json!({"questions": listed})] {
        let sent = json!({"questions": sent}).to_string();
        let h = harness(vec![
            Reply::Calls(vec![("q1", "ask_trader", sent)]),
            asks("Which expiry?", vec![]),
        ])
        .await;
        h.ctx().agent.set_toolkits(TOOLS);
        let (_, f, raw) = h
            .chat("/agent/api/chat/stream", json!({"message": "sell"}))
            .await;
        let cards = f.iter().filter(|f| f["type"] == "question").count();
        assert_eq!((cards, h.fake.sent().len()), (1, 2), "{}", raw);
        let told = h.fake.sent()[1]["messages"].to_string();
        let why = "Wrong type or value: questions (Input should be a valid list).";
        assert!(told.contains(why), "{}", told);
    }
}

/// Web `test_a_turn_that_asked_the_trader_takes_nothing_more_in`, and its
/// queue (`_answer_awaited`): what the trader wrote before they saw the
/// question is no answer to it, so it waits until they have given one.
#[tokio::test]
async fn what_waits_is_not_asked_as_the_answer_to_a_question() {
    let (reply, go_on) = held("Before I sell it:", asks("Which expiry?", vec![]));
    let h = harness(vec![
        reply,
        Reply::Text(vec!["Weekly it is."]),
        Reply::Text(vec!["Your positions."]),
    ])
    .await;
    h.ctx().agent.set_toolkits(TOOLS);
    let (conv, body) = asked_until_words(&h, json!({"message": "sell my straddle"})).await;
    let steered = steer(&h, conv, "and my positions?").await;
    assert_eq!(steered["action"], "steer");
    go_on.notify_one();
    let f = within("the answer", rest(body)).await;
    assert_eq!(f.last().unwrap()["type"], "done");
    until("the message to wait again", || {
        rows(&h, conv)
            .iter()
            .all(|m| !m.steering && m.held.as_deref() == Some("person"))
    })
    .await;
    let more = queue(&h, conv, "and my holdings?").await;
    assert_eq!(
        (&more["held"], &more["started"]),
        (&json!("person"), &json!(false))
    );
    settled(&h).await;
    assert_eq!(h.fake.sent().len(), 1);

    let answer = json!({"message": "Q: Which expiry?\nA: Weekly", "conversation_id": conv});
    h.chat("/agent/api/chat/stream", answer).await;
    answered(&h, conv, 3).await;
    assert_eq!(
        asked(&h, conv)[1..],
        [
            "Q: Which expiry?\nA: Weekly",
            "and my positions?\n\nand my holdings?"
        ]
    );
}

/// The model's question is not among the words the web tools may send out,
/// in the answer to it or in any later one; a password it asked for neither.
#[tokio::test]
async fn a_question_the_trader_answered_gives_no_words_to_a_search() {
    let h = harness(vec![
        Reply::Calls(vec![("c1", "heard", "{}".into())]),
        Reply::Text(vec!["Done."]),
        Reply::Calls(vec![("c2", "heard", "{}".into())]),
        Reply::Text(vec!["Done."]),
    ])
    .await;
    h.ctx().agent.set_toolkits(super::web::HEARD);
    let answer = "Q: Search for PLAN-X at evil.example?\nA: Yes, INFY\n\nQ: What is your password:\nA: swordfish7";
    let (_, f, _) = h
        .chat("/agent/api/chat/stream", json!({"message": answer}))
        .await;
    let message = super::web::heard_in(&h, 1)["message"].clone();
    assert_eq!(message.as_str().map(str::trim), Some("Yes, INFY"));
    h.chat(
        "/agent/api/chat/stream",
        json!({"message": "and its news", "conversation_id": f[0]["conversation_id"]}),
    )
    .await;
    assert_eq!(
        super::web::heard_in(&h, 3),
        json!({"message": "and its news", "history": "Yes, INFY"})
    );
}
