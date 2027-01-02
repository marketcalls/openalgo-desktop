//! What an answer says to somebody who reads text only (the web's
//! `TestReading` in `test/test_agent_chat_apps.py`).

use super::*;
use crate::agent::contract::frames::WireId;
use serde_json::{json, Value};

fn chunk(frame: Value) -> Bytes {
    Bytes::from(format!("data: {}\n\n", frame))
}

fn read(frames: Vec<Value>) -> (Vec<Said>, Option<String>) {
    let mut reading = Reading::default();
    let said = frames.into_iter().flat_map(|f| reading.take(&chunk(f)));
    let said = said.collect();
    (said, reading.rest())
}

fn token(text: &str) -> Value {
    json!({"type": "token", "delta": text})
}

fn tool() -> Value {
    json!({"type": "tool_start", "id": "1", "name": "get_quote"})
}

fn asks() -> Value {
    json!({"type": "confirm", "run_id": "r", "session_id": "s", "level": "Ask first"})
}

fn asked() -> Said {
    Said::Asks {
        run_id: "r".into(),
        level: Some("Ask first".into()),
    }
}

#[test]
fn words_around_a_tool_call_are_two_paragraphs() {
    let (said, rest) = read(vec![
        token("Looking."),
        tool(),
        token("It is"),
        token(" 24,500."),
    ]);
    assert!(said.is_empty());
    assert_eq!(rest.as_deref(), Some("Looking.\n\nIt is 24,500."));
}

#[test]
fn a_heartbeat_and_what_cannot_be_read_say_nothing() {
    let mut reading = Reading::default();
    for bytes in [": heartbeat\n\n", "data: {\n\n", "data: [1]\n\n"] {
        assert!(reading.take(&Bytes::from(bytes)).is_empty());
    }
    assert_eq!(reading.rest().as_deref(), Some(NO_ANSWER));
}

/// The files a connector made follow the words: those of its own chat that
/// were kept, each once, and one more than are sent at the most.
#[test]
fn what_was_kept_for_the_answer_follows_its_words() {
    let item =
        |id: &str, state: &str| json!({"id": id, "state": state, "url": "https://a.example"});
    let mut reading = Reading::default();
    for frame in [
        json!({"type": "start", "run_id": "r", "session_id": "s", "conversation_id": 7}),
        json!({"type": "media", "tool_id": "1", "items": [item("a", "ready"), item("b", "too_large")]}),
        json!({"type": "media", "tool_id": "2", "items": [item("a", "ready"), item("c", "ready")]}),
    ] {
        assert!(reading.take(&chunk(frame)).is_empty());
    }
    let mut kept = Files::default();
    kept.are_of(&WireId::Number(7));
    kept.add(&[item("a", "ready"), item("c", "ready")]);
    assert_eq!(reading.files(), kept);
    // A file alone is an answer.
    assert_eq!(reading.rest(), None);
    for id in ["d", "e", "f", "g", "h"] {
        kept.add(&[item(id, "ready")]);
    }
    let said = format!("{:?}", kept);
    assert!(
        said.contains("\"e\"") && !said.contains("\"g\""),
        "{}",
        said
    );
}

/// The words before a request go out first, and a request alone is an answer.
#[test]
fn the_words_before_a_request_are_sent_first() {
    let (said, rest) = read(vec![token("I will buy one."), asks()]);
    assert_eq!(said, [Said::Words("I will buy one.".into()), asked()]);
    assert_eq!(rest, None);
    let (said, rest) = read(vec![asks()]);
    assert_eq!((said, rest), (vec![asked()], None));
}

#[test]
fn a_question_comes_with_its_options_numbered() {
    let asked = json!({"type": "question", "id": "q", "questions": [
        {"question": "Which index?", "options": [{"label": "NIFTY"}, {"label": "BANKNIFTY"}]},
        {"question": " How many lots? "},
    ]});
    let (_, rest) = read(vec![token("One thing first."), asked]);
    assert_eq!(
        rest.as_deref(),
        Some("One thing first.\n\nWhich index?\n1. NIFTY\n2. BANKNIFTY\nHow many lots?")
    );
}

/// A card for a switch says where it is, once; what only the page can draw is
/// named, and a connector's sign-in card is not.
#[test]
fn what_is_drawn_is_named() {
    let card = json!({"type": "viz", "kind": "setting_off", "spec": {
        "ability": "Web search", "name": "Web search", "where": "Agent settings, Web search",
    }});
    let sign_in = json!({"type": "viz", "kind": "connector_sign_in"});
    let (_, rest) = read(vec![token("It is off."), card.clone(), card, sign_in]);
    assert_eq!(
        rest.as_deref(),
        Some(
            "It is off.\n\nWeb search is off. Turn on \"Web search\" in OpenAlgo: \
             Agent settings, Web search."
        )
    );
    for drawn in [
        json!({"type": "viz", "kind": "candles"}),
        json!({"type": "ui", "delta": "x"}),
    ] {
        let (_, rest) = read(vec![drawn]);
        assert_eq!(rest.as_deref(), Some(DRAWN));
    }
}

/// The web's `test_a_drawn_view_is_sent_as_text` and its neighbours: a view of
/// what was read comes as lines after the words, and is not one to look up in
/// OpenAlgo.
#[test]
fn a_view_of_what_was_read_comes_as_text() {
    let view = json!({"type": "viz", "kind": "data_view", "title": "Funds", "spec": {
        "table": {
            "columns": [{"key": "name", "label": "Name"}, {"key": "cash", "label": "Cash"}],
            "rows": [["Available", 1234567.5]],
        },
    }});
    let (said, rest) = read(vec![token("Here it is."), view.clone()]);
    assert!(said.is_empty());
    let table = "Funds\nName | Cash\nAvailable | 12,34,567.5";
    assert_eq!(rest, Some(format!("Here it is.\n\n{table}")));
    let (_, rest) = read(vec![view, json!({"type": "viz", "kind": "candles"})]);
    assert_eq!(rest, Some(format!("{table}\n\n{DRAWN}")));
}

#[test]
fn an_answer_that_fails_says_why_and_a_stopped_one_says_what_it_had() {
    let done = |reason: &str| json!({"type": "done", "reason": reason});
    let (_, rest) = read(vec![
        token("Half"),
        json!({"type": "error", "message": "The model did not answer.", "kind": "provider"}),
        done("stop"),
    ]);
    assert_eq!(rest.as_deref(), Some("Half\n\nThe model did not answer."));
    let (_, rest) = read(vec![token("Half"), done("cancelled")]);
    assert_eq!(rest.as_deref(), Some("Half"));
    assert_eq!(read(vec![done("cancelled")]).1, None);
    assert_eq!(read(vec![done("stop")]).1.as_deref(), Some(NO_ANSWER));
}

/// A message sent from the page into the answer: what was said before it is
/// an answer of its own.
#[test]
fn what_was_said_before_a_message_from_the_page_goes_first() {
    let steered = json!({"type": "steered", "content": "and BANKNIFTY?"});
    let (said, rest) = read(vec![
        token("NIFTY is up."),
        steered,
        token("So is BANKNIFTY."),
    ]);
    assert_eq!(said, [Said::Words("NIFTY is up.".into())]);
    assert_eq!(rest.as_deref(), Some("So is BANKNIFTY."));
}

/// The web's `test_a_chat_app_gets_the_card_as_two_lines_and_the_tearsheet_link`.
#[test]
fn a_backtest_is_two_lines_and_where_its_page_is() {
    let spec = json!({
        "strategy": "SupertrendLong", "symbol": "SBIN", "exchange": "NSE", "interval": "D",
        "period": {"start": "2021-01-01", "end": "2025-12-31"}, "capital": 1_000_000,
        "metrics": {"net_profit": 106069.4, "total_return_pct": 10.61, "trades": 9},
        "tearsheet_url": "/agent/backtests/20261211-101010-000001-abcdef",
    });
    let mut reading = Reading::of_app_at("https://algo.example.in".into());
    for frame in [
        token("It made money."),
        json!({"type": "viz", "kind": "backtest", "spec": spec, "title": "Backtest", "source": ""}),
        json!({"type": "done", "reason": "stop"}),
    ] {
        assert!(reading.take(&chunk(frame)).is_empty());
    }
    let rest = reading.rest().unwrap();
    let (first, second) = rest.split_once("\n\n").unwrap();
    assert_eq!(first, "It made money.");
    assert!(second.starts_with(
        "Backtest of SupertrendLong on NSE:SBIN, D, 2021-01-01 to 2025-12-31, capital Rs 10,00,000."
    ));
    assert!(
        second.contains("Net profit Rs 1,06,069 (10.61%)"),
        "{}",
        second
    );
    assert!(second.ends_with(
        "Tearsheet: https://algo.example.in/agent/backtests/20261211-101010-000001-abcdef"
    ));
}
