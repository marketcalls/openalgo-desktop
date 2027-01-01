//! A forgotten phrase in a tool's result as it is stored: JSON text inside a
//! `<tool_result>` block, cut when it was too long.

use super::super::notes::Forgotten;
use super::super::text::unescaped;
use super::super::State;
use crate::agent::tools::answer::{json_result, label};
use serde_json::{json, Value};

fn forgotten(phrase: &str) -> Forgotten {
    Forgotten::of(&State {
        forgotten: phrase.into(),
        ..State::default()
    })
}

/// Texts of a thousand characters each: one text of a result is shortened at
/// two thousand, and the result is cut at twelve.
fn rows(count: usize) -> Vec<String> {
    vec!["x".repeat(1_000); count]
}

fn result(payload: &Value) -> String {
    json_result("fetch_url", payload, &[]).text().to_string()
}

#[test]
fn a_phrase_is_found_in_a_stored_result() {
    for (phrase, payload) in [
        (
            "quiet river",
            json!({"text": "North.\nQuiet river, again."}),
        ),
        ("quiet river", json!({"text": "by the quiet\nriver"})),
        ("quiet river", json!({"text": "a\tquiet\r\n river"})),
        // What a server answers can be JSON text itself, with its letters
        // written as numbers.
        (
            "\u{20b9}500 stop",
            json!({"body": r#"{"note":"a \u20b9500 stop"}"#}),
        ),
        (
            "caf\u{e9} fund",
            json!({"body": r#"{"n":"Caf\u00e9 fund"}"#}),
        ),
        (
            "\u{1f30a} fund",
            json!({"body": r#"{"n":"\ud83c\udf0a fund"}"#}),
        ),
        (
            "quiet river",
            json!({"body": json!({"text": "north\nquiet\nriver"}).to_string()}),
        ),
    ] {
        let text = result(&payload);
        assert!(forgotten(phrase).named_in(&text), "{}", text);
        let step = json!([{"id": "c1", "ok": true, "result": text}]);
        assert!(forgotten(phrase).named_in_value(&step), "{}", step);
    }
}

/// JSON of a server inside a result that was cut: three texts deep.
#[test]
fn a_phrase_is_found_in_json_inside_a_result_that_was_cut() {
    let inner = json!({"text": "north\nquiet\nriver"}).to_string();
    let text = result(&json!({"body": inner, "rows": rows(12)}));
    assert!(text.contains("\"truncated\":true"));
    assert!(forgotten("quiet river").named_in(&text), "{}", text);
}

/// Wherever a result is cut, before, in or after the phrase: what is left of
/// it is found, and where nothing of it is left nothing is hidden.
#[test]
fn a_phrase_beside_the_cut_is_found_while_it_is_there() {
    let forgotten = forgotten("quiet river");
    let (mut there, mut gone) = (0, 0);
    for pad in (0..1_900).step_by(13) {
        let text = format!("{}\nquiet river\n", "x".repeat(pad));
        let text = result(&json!({"above": rows(10), "middle": text, "under": rows(5)}));
        let is_there = text.contains("quiet river");
        assert_eq!(forgotten.named_in(&text), is_there, "after {}", pad);
        if is_there {
            there += 1;
        } else {
            gone += 1;
        }
    }
    assert!(there > 0 && gone > 0, "{} {}", there, gone);
}

/// The block writes its attributes with escapes of its own.
#[test]
fn a_phrase_is_found_in_what_a_block_says_of_itself() {
    let labels = [label("title", &"Raj's M&M fund")];
    let answer = json_result("fetch_url", &json!({}), &labels);
    assert!(!answer.text().contains("Raj's"));
    assert!(forgotten("Raj's M&M").named_in(answer.text()));
}

#[test]
fn a_backslash_hides_nothing_that_does_not_name_it() {
    for (phrase, text) in [
        ("quiet river", r"Saved in C:\new\nifty\riverbank.txt"),
        ("river", r"C:\reports\nriverside"),
        ("quiet river", r"quiet \u00 river"),
        ("quiet river", "a quiet&amp;river"),
    ] {
        assert!(!forgotten(phrase).named_in(text), "{}", text);
    }
    assert!(!forgotten("").named_in(r"C:\new"), "nothing was forgotten");
}

#[test]
fn an_escape_is_read_once_and_only_when_it_is_whole() {
    for (text, read) in [
        (r#"a\n\r\t\b\f\/\"\\z"#, Some("a\n\r\t\u{8}\u{c}/\"\\z")),
        (r"\\n", Some(r"\n")),
        (r"\u20B9 \ud83c\udf0a", Some("\u{20b9} \u{1f30a}")),
        ("&amp;lt; &#39;", Some("&lt; '")),
        // A half of a pair, a cut, and what is no escape.
        (r"\ud83c x", None),
        (r"\udf0a\ud83c", None),
        (r"\u20b", None),
        (r"\u+123", None),
        ("\\u\u{20b9}\u{20b9}", None),
        (r"\x \", None),
        ("AT&T &copy;", None),
        ("plain", None),
    ] {
        assert_eq!(unescaped(text).as_deref(), read, "{}", text);
    }
}
