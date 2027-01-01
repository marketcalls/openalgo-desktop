//! What a pass is asked, and which of its items hold (the web's
//! `TestTheAnswer` and `TestTheEvidence`).

use super::super::read::{parse, transcript, verified, Item, Message, MAX_SOURCE_CHARS};
use crate::agent::bots::memory::notes::Forgotten;
use crate::agent::bots::memory::State;
use serde_json::{json, Value};

fn item(fact: &str, quote: &str) -> Item {
    Item {
        fact: fact.into(),
        quote: quote.into(),
        until: String::new(),
    }
}

fn message(trader: bool, text: &str) -> Message {
    Message {
        trader,
        text: text.into(),
    }
}

fn nothing_but(forgotten: &str) -> Forgotten {
    Forgotten::of(&State {
        forgotten: forgotten.into(),
        ..State::default()
    })
}

#[test]
fn items_are_read_from_the_array_and_anything_else_is_none() {
    let listed = "Here you go:\n[{\"fact\": \"Trades NIFTY\", \"quote\": \"I only trade NIFTY\", \"until\": \"\"}]";
    assert_eq!(parse(listed), [item("Trades NIFTY", "I only trade NIFTY")]);
    for none in [
        "no array here",
        "[not json]",
        "] backwards [",
        r#"[{"fact": "no quote"}, 3]"#,
        r#"[{"fact": " ", "quote": "I only trade NIFTY"}]"#,
        "",
    ] {
        assert_eq!(parse(none), [], "{}", none);
    }
    let ends = parse(r#"[{"fact": "F", "quote": "Q", "until": " 2026-12-31 "}]"#);
    assert_eq!(ends[0].until, "2026-12-31");
}

#[test]
fn at_most_three_items_are_read() {
    let many: Vec<Value> = (0..5)
        .map(|n| json!({"fact": format!("Fact {}", n), "quote": "quote words"}))
        .collect();
    assert_eq!(parse(&json!(many).to_string()).len(), 3);
}

#[test]
fn the_transcript_keeps_the_newest_lines_and_cuts_answers() {
    let messages = [
        message(true, "first   question"),
        message(false, &"x".repeat(1000)),
        message(true, "last question"),
    ];
    assert_eq!(transcript(&messages, 60), "TRADER: last question");
    let whole = transcript(&messages, MAX_SOURCE_CHARS);
    let lines: Vec<&str> = whole.lines().collect();
    assert_eq!(lines[0], "TRADER: first question");
    assert_eq!(lines[1].len(), "ASSISTANT: ".len() + 400);
    assert_eq!(transcript(&messages[..1], 10), "TRADER: fi");
}

#[test]
fn a_fact_is_kept_only_on_the_traders_own_words() {
    let messages = [
        message(true, "I only trade  NIFTY weekly options."),
        message(false, "You said you trade BANKNIFTY monthlies."),
        message(
            true,
            "Mujhe chhote jawab chahiye, \u{926}\u{94b} lines bas.",
        ),
    ];
    let items = [
        item("Trades NIFTY weeklies", "\"i only trade nifty weekly\""),
        item("Trades BANKNIFTY", "you trade BANKNIFTY monthlies"),
        item("Trades options", "options"),
        item("Made up", "I never said this at all"),
        item("Half a word", "trade nifty week"),
        item(
            "Wants short answers",
            "chhote jawab chahiye, \u{926}\u{94b} lines",
        ),
    ];
    let kept: Vec<&str> = verified(&items, &messages, &nothing_but(""))
        .iter()
        .map(|i| i.fact.as_str())
        .collect();
    assert_eq!(kept, ["Trades NIFTY weeklies", "Wants short answers"]);
}

#[test]
fn a_fact_naming_something_forgotten_is_dropped() {
    let messages = [message(true, "I only trade NIFTY weekly options.")];
    let quoted = [item("Trades weeklies", "I only trade NIFTY weekly")];
    let named = [item("Trades NIFTY", "only trade")];
    for items in [quoted, named] {
        assert!(verified(&items, &messages, &nothing_but("nifty")).is_empty());
        assert_eq!(verified(&items, &messages, &nothing_but("")).len(), 1);
    }
}
