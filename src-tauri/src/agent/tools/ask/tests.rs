//! The web's `test/test_agent_ask_tool.py`.

use super::*;
use crate::agent::contract::tool::Surface;
use crate::agent::contract::viz::VizSink;
use crate::agent::tools::testkit::Kit;
use crate::agent::tools::{select, TOOLKITS};
use serde_json::json;

fn parsed(questions: Value) -> Value {
    serde_json::to_value(parse(Some(&questions))).unwrap()
}

/// Web `test_options_keep_their_descriptions_and_a_bare_string_is_a_label`.
#[test]
fn options_keep_their_descriptions_and_plain_text_is_a_label() {
    assert_eq!(
        parsed(json!([{
            "question": "Which expiry?", "header": "Expiry",
            "options": ["Weekly", {"label": "Monthly", "description": "The last\n Thursday"}],
        }])),
        json!([{
            "question": "Which expiry?", "header": "Expiry",
            "options": [
                {"label": "Weekly"},
                {"label": "Monthly", "description": "The last Thursday"},
            ],
        }])
    );
}

/// Web `test_a_repeated_label_or_an_option_without_one_is_dropped`.
#[test]
fn a_label_given_twice_or_not_at_all_is_dropped() {
    let options = json!(["Weekly", "Weekly", {"description": "no label"}, 3, " "]);
    let asked = parsed(json!([{"question": "Which expiry?", "options": options}]));
    assert_eq!(asked[0]["options"], json!([{"label": "Weekly"}]));
}

/// Desktop: what the trader cannot see is not on the card, in any of its
/// texts. A question keeps its lines, and words keep their joiners and
/// emojis their form.
#[test]
fn nothing_on_the_card_is_there_unseen() {
    let hindi = "\u{0930}\u{094D}\u{200D}\u{092F} \u{2764}\u{FE0F}";
    let asked = parsed(json!([{
        "question": "Which\u{202E} expiry\u{E0041}?\r\nOr none\u{FE00}",
        "header": "Ex\u{200B}piry\u{2800}",
        "options": [
            {"label": "Wee\u{200B}kly\u{E0049}", "description": "The\u{3164}next\u{034F} one"},
            hindi,
            "\u{E0041}\u{2800}",
        ],
    }]));
    assert_eq!(
        asked,
        json!([{
            "question": "Which expiry?\nOr none", "header": "Expiry",
            "options": [
                {"label": "Weekly", "description": "The next one"},
                {"label": hindi},
            ],
        }])
    );
}

/// Two labels that look the same are one option.
#[test]
fn a_label_that_looks_like_one_before_it_is_dropped() {
    let options = json!([
        "Weekly",
        "Week\u{200B}ly",
        " Weekly\u{E0041}",
        "\u{0930}\u{094D}\u{092F}",
        "\u{0930}\u{094D}\u{200D}\u{092F}",
        "Monthly"
    ]);
    let asked = parsed(json!([{"question": "Which expiry?", "options": options}]));
    assert_eq!(
        asked[0]["options"],
        json!([{"label": "Weekly"}, {"label": "\u{0930}\u{094D}\u{092F}"}, {"label": "Monthly"}])
    );
}

/// A cut can leave a joiner with nothing to join.
#[test]
fn a_cut_leaves_nothing_unseen() {
    let long = format!(
        "{}\u{1F468}\u{200D}\u{1F4BB}",
        "x".repeat(MAX_LABEL_CHARS - 2)
    );
    let asked = parsed(json!([{"question": "Who?", "options": [long]}]));
    let label = asked[0]["options"][0]["label"].as_str().unwrap();
    assert!(label.ends_with("x\u{1F468}"), "{:?}", label);
}

/// What cannot be seen does not use up a question's length.
#[test]
fn a_question_is_measured_by_what_is_seen_of_it() {
    let hidden = "\u{200B}".repeat(MAX_QUESTION_CHARS);
    let asked = parsed(json!([{"question": format!("{hidden}Which expiry?")}]));
    assert_eq!(asked[0]["question"], "Which expiry?");
}

/// Web `test_several_picks_are_asked_for_in_either_spelling`.
#[test]
fn several_picks_are_asked_for_in_either_spelling() {
    let asked = parsed(json!([
        {"question": "Legs?", "multiSelect": true, "options": ["A"]},
        {"question": "Size?", "multi_select": true},
        {"question": "Expiry?", "multiSelect": "yes"},
    ]));
    assert_eq!(asked[0]["multiSelect"], true);
    assert_eq!(asked[1]["multiSelect"], true);
    assert!(asked[2].get("multiSelect").is_none());
}

/// Web `test_questions_options_and_labels_are_capped`.
#[test]
fn questions_options_and_texts_are_cut_to_their_limits() {
    let mut options: Vec<String> = (0..20).map(|n| format!("O{}", n)).collect();
    options[0] = "x".repeat(MAX_LABEL_CHARS + 50);
    let long = "न".repeat(MAX_QUESTION_CHARS + 1);
    let one = json!({"question": long, "header": "h".repeat(50), "options": options});
    let asked = parse(Some(&json!(vec![one; 9])));
    assert_eq!((asked.len(), asked[0].options.len()), (6, 12));
    assert_eq!(asked[0].options[0].label.chars().count(), 120);
    assert_eq!(asked[0].question.chars().count(), 2000);
    assert_eq!(asked[0].header.as_deref().map(str::len), Some(40));
}

/// Web `test_nothing_answerable_parses_to_nothing`.
#[test]
fn what_asks_nothing_is_no_question() {
    for nothing in [
        json!([{"question": "  "}, {"header": "x"}, "Which?"]),
        json!("not a list"),
        Value::Null,
    ] {
        assert!(parse(Some(&nothing)).is_empty(), "{}", nothing);
    }
    assert!(parse(None).is_empty());
}

/// Web `test_the_typed_chats_are_offered_the_toolkit_and_voice_is_not`.
#[tokio::test]
async fn the_typed_chats_are_offered_it_and_voice_is_not() {
    let kit = Kit::new();
    for (surface, offered) in [
        (Surface::Chat, true),
        (Surface::Chart, true),
        (Surface::Voice, false),
    ] {
        let groups = select(TOOLKITS, &kit.ctx(surface));
        assert_eq!(groups.iter().any(|g| g.key == "ask"), offered);
    }
}

/// Web `test_the_questions_go_to_the_page_and_the_model_is_told_to_stop`.
#[tokio::test]
async fn the_questions_go_to_the_page_and_the_model_is_told_to_stop() {
    let kit = Kit::new();
    let ctx = kit.ctx(Surface::Chat);
    let args = json!({"questions": [{"question": "Which expiry?", "options": ["Weekly"]}]});
    let said = kit.call_in(&GROUP, &ctx, TOOL, args).await;
    assert!(said.is_ok() && said.text().contains(ASKED), "{:?}", said);
    let shown = ctx.viz.drain();
    let [Frame::Question { id, questions }] = &shown[..] else {
        panic!("one card")
    };
    assert!(id.starts_with("q_") && id.len() > 2);
    assert_eq!(questions[0].options[0].label, "Weekly");
}

/// Web `test_a_call_with_no_question_is_refused_and_shows_nothing` and
/// `test_without_a_sink_the_model_is_told_nothing_was_shown`: neither ends
/// the answer, so the model can still say something.
#[tokio::test]
async fn a_card_that_is_not_shown_is_no_end_of_the_answer() {
    let kit = Kit::new();
    let mut ctx = kit.ctx(Surface::Chat);
    let nothing = json!({"questions": [{"question": " "}]});
    let said = kit.call_in(&GROUP, &ctx, TOOL, nothing).await;
    assert!(!said.is_ok() && said.text().contains(NO_QUESTION));
    assert!(ctx.viz.drain().is_empty());
    ctx.viz = VizSink::none();
    let args = json!({"questions": [{"question": "Which expiry?"}]});
    let said = kit.call_in(&GROUP, &ctx, TOOL, args).await;
    assert_eq!(said, ToolOutcome::Retry(NOT_SHOWN.into()));
}
