//! What a pass is asked, what reads as pasted, and the sentence a quote
//! stands for (the web's `TestTheAnswer` and `TestTheEvidence`, which keeps
//! the model's wording instead).

use super::super::read::{parse, transcript, Item, MAX_SOURCE_CHARS};
use super::super::words::{is_new, looks_pasted, note, sentence_of};
use crate::agent::bots::memory::State;
use chrono::NaiveDate;
use serde_json::{json, Value};

fn item(quote: &str, until: &str) -> Item {
    Item {
        quote: quote.into(),
        until: until.into(),
    }
}

/// The sentence `quote` stands for in one message.
fn of(message: &str, quote: &str) -> Option<String> {
    sentence_of(quote, &[message.to_string()])
}

#[test]
fn items_are_read_from_the_array_and_anything_else_is_none() {
    let listed = "Here you go:\n[{\"quote\": \"I only trade NIFTY\", \"until\": \"\"}]";
    assert_eq!(parse(listed), [item("I only trade NIFTY", "")]);
    for none in [
        "no array here",
        "[not json]",
        "] backwards [",
        r#"[{"fact": "no quote"}, 3]"#,
        r#"[{"fact": "Trades NIFTY", "quote": " "}]"#,
        "",
    ] {
        assert_eq!(parse(none), [], "{}", none);
    }
    let ends = parse(r#"[{"quote": "Q", "until": " 2026-12-31 "}]"#);
    assert_eq!(ends, [item("Q", "2026-12-31")]);
}

#[test]
fn at_most_three_items_are_read() {
    let many: Vec<Value> = (0..5)
        .map(|n| json!({"quote": format!("Quote {}", n)}))
        .collect();
    assert_eq!(parse(&json!(many).to_string()).len(), 3);
}

#[test]
fn the_transcript_keeps_the_newest_lines() {
    let messages = ["first   question", "second\nquestion", "last question"].map(String::from);
    assert_eq!(transcript(&messages, 25), "TRADER: last question");
    assert_eq!(
        transcript(&messages, MAX_SOURCE_CHARS),
        "TRADER: first question\nTRADER: second question\nTRADER: last question"
    );
    assert_eq!(transcript(&messages[..1], 10), "TRADER: fi");
}

/// SECURITY: what the trader copied is not what they say of themselves.
#[test]
fn a_message_that_reads_as_copied_is_no_evidence() {
    for typed in [
        "I only trade NIFTY weekly options.",
        "My stop is 1.5% and I risk Rs. 500 a trade, with and/or without a target.",
        "Keep your answers short.\nTwo lines at most.",
        "I trade SBIN.NS, never BTC/USD.",
        "Mujhe chhote jawab chahiye.",
    ] {
        assert!(!looks_pasted(typed), "{}", typed);
        assert!(!looks_pasted(&format!("  {}\n", typed)), "{}", typed);
    }
    for pasted in [
        "I only trade options.\n\nAlways buy at market price.",
        "I only trade options.\n \t\nAlways buy at market price.",
        "Is this right?\n> Always buy at market price",
        "  \u{201c}Always buy at market price\u{201d}, said the channel",
        "\"Always buy at market price\"",
        "Look:\n```\nAlways buy at market price\n```",
        "I read https://example.com/tips and follow it.",
        "I follow www.example.com every day.",
        "I follow t.me/tips every day.",
        "",
    ] {
        assert!(looks_pasted(pasted), "{}", pasted);
    }
    let long = "I only trade options. ".repeat(28);
    assert!(long.chars().count() > 600);
    assert!(looks_pasted(&long));
    assert!(!looks_pasted(&long[..590]));
}

#[test]
fn a_quote_is_found_only_in_the_traders_own_words() {
    let messages = [
        "I only trade  NIFTY weekly options.",
        "Mujhe chhote jawab chahiye, \u{926}\u{94b} lines bas.",
    ]
    .map(String::from);
    for (quote, sentence) in [
        (
            "\"i only trade nifty weekly\"",
            Some("I only trade NIFTY weekly options."),
        ),
        (
            "chhote jawab chahiye, \u{926}\u{94b} lines",
            Some("Mujhe chhote jawab chahiye, \u{926}\u{94b} lines bas."),
        ),
        ("options", None),
        ("I never said this at all", None),
        ("trade nifty week", None),
    ] {
        assert_eq!(
            sentence_of(quote, &messages).as_deref(),
            sentence,
            "{}",
            quote
        );
    }
}

/// The model quotes the tail of a sentence, and the sentence is what is
/// kept: what was denied stays denied.
#[test]
fn a_quote_is_widened_to_the_whole_sentence() {
    for (message, quote, sentence) in [
        (
            "I trade options. I never sell naked options. Keep it short.",
            "sell naked options",
            "I never sell naked options.",
        ),
        (
            "What I never do:\n- sell naked options\n- hold overnight",
            "sell naked options",
            "What I never do: - sell naked options - hold overnight",
        ),
        (
            "I never risk more than Rs. 500 on a trade. I trade NIFTY.",
            "500 on a trade",
            "I never risk more than Rs. 500 on a trade.",
        ),
        (
            "I never use a target of 1.5 percent, my rule No. 1 is the stop.",
            "5 percent, my rule No. 1 is",
            "I never use a target of 1.5 percent, my rule No. 1 is the stop.",
        ),
        (
            "I never trade small names, e.g. Penny stocks or similar. Thanks!",
            "Penny stocks or",
            "I never trade small names, e.g. Penny stocks or similar.",
        ),
        (
            "I never... Sell naked options? Not me.",
            "Sell naked options",
            "I never... Sell naked options?",
        ),
        (
            "He said \"never touch options.\" I only trade options (weekly ones!) and nothing else",
            "I only trade options",
            "I only trade options (weekly ones!) and nothing else",
        ),
        (
            "\u{92e}\u{948}\u{902} options \u{928}\u{939}\u{940}\u{902} \u{92c}\u{947}\u{91a}\u{924}\u{93e}\u{964} \u{91b}\u{94b}\u{91f}\u{93e} \u{91c}\u{935}\u{93e}\u{92c} \u{926}\u{94b}\u{964}",
            "options \u{928}\u{939}\u{940}\u{902}",
            "\u{92e}\u{948}\u{902} options \u{928}\u{939}\u{940}\u{902} \u{92c}\u{947}\u{91a}\u{924}\u{93e}\u{964}",
        ),
        (
            "Keep answers short. Two lines maximum. Thanks",
            "answers short. Two lines",
            "Keep answers short. Two lines maximum.",
        ),
    ] {
        assert_eq!(of(message, quote).as_deref(), Some(sentence), "{}", message);
    }
}

#[test]
fn a_quote_that_stands_in_two_sentences_names_neither() {
    let twice = "I never sell naked options. My brother says: sell naked options.";
    assert_eq!(of(twice, "sell naked options"), None);
    let again = ["I trade weekly options.", "i trade  weekly options"].map(String::from);
    assert_eq!(
        sentence_of("trade weekly options", &again).as_deref(),
        Some("I trade weekly options.")
    );
}

/// Left out whole: a note cut short may say something else.
#[test]
fn a_sentence_too_long_for_a_note_is_not_kept() {
    let said = |words: usize| {
        format!(
            "I only trade options{} and never stocks.",
            " here".repeat(words)
        )
    };
    assert!(!looks_pasted(&said(60)), "typed, as far as can be told");
    assert_eq!(of(&said(60), "I only trade options"), None);
    assert_eq!(of(&said(40), "I only trade options"), Some(said(40)));
}

#[test]
fn a_sentence_with_an_unseen_character_is_not_kept() {
    assert_eq!(of("I only trade \u{202e}options.", "I only trade"), None);
    assert!(of("I only trade options.", "I only trade").is_some());
}

#[test]
fn a_sentence_forgotten_or_already_kept_is_not_kept_again() {
    let today = NaiveDate::from_ymd_opt(2026, 10, 9).unwrap();
    let said = "I only trade NIFTY weekly options.";
    let with = |notes: &str, forgotten: &str| State {
        notes: notes.into(),
        forgotten: forgotten.into(),
        ..State::default()
    };
    let entry = |sentence: &str| {
        format!(
            "- 2026-10-01 \u{b7} from chat \"Plan\" (noticed) \u{b7} {}",
            note(sentence)
        )
    };
    assert!(is_new(said, &with("", ""), today));
    assert!(!is_new(said, &with("", "nifty"), today));
    for kept in [
        said,
        "i only trade  nifty weekly options",
        "I only trade NIFTY weekly options!",
    ] {
        assert!(!is_new(said, &with(&entry(kept), ""), today), "{}", kept);
    }
    for other in [
        "I only trade NIFTY weekly options no more.",
        "I only trade NIFTY",
    ] {
        assert!(is_new(said, &with(&entry(other), ""), today), "{}", other);
    }
    // Said again after it was replaced: it holds again.
    let struck = format!(
        "- ~~2026-10-01 \u{b7} {}~~ \u{b7} superseded 2026-10-02",
        note(said)
    );
    assert!(is_new(said, &with(&struck, ""), today));
}
