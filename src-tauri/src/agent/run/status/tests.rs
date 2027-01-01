//! The web's `test/test_agent_live_status.py`, less its engines. Time is
//! given, never read.

use super::*;
use crate::agent::contract::frames::{DoneReason, WireId};
use serde_json::{json, Value};

/// An answer's status, with the frames it sent and the steps the list of
/// chats heard.
struct Watched {
    now: Instant,
    status: TurnStatus,
    sent: Vec<(String, Step)>,
    told: Vec<Step>,
}

impl Watched {
    fn new() -> Watched {
        Watched {
            now: Instant::now(),
            status: TurnStatus::default(),
            sent: Vec::new(),
            told: Vec::new(),
        }
    }

    fn keep(&mut self, shown: Shown) {
        if let Some(Frame::Status { phrase, step }) = shown.frame {
            self.sent.push((phrase, step));
        }
        self.told.extend(shown.step);
    }

    /// See a frame `after` milliseconds more.
    fn see_after(&mut self, after: u64, frame: Frame) {
        self.now += Duration::from_millis(after);
        let shown = self.status.observe(&frame, None, self.now);
        self.keep(shown);
    }

    fn see(&mut self, frame: Frame) {
        self.see_after(1000, frame);
    }

    fn tick_after(&mut self, after: u64) {
        self.now += Duration::from_millis(after);
        let shown = self.status.tick(self.now);
        self.keep(shown);
    }

    fn shown(&self) -> (&str, Step) {
        self.sent
            .last()
            .map_or(("", Step::Thinking), |(p, s)| (p.as_str(), *s))
    }
}

fn thinks(delta: &str) -> Frame {
    Frame::Reasoning {
        delta: delta.into(),
    }
}

fn says(delta: &str) -> Frame {
    Frame::Token {
        delta: delta.into(),
    }
}

fn starts(id: &str, name: &str, args: Value) -> Frame {
    Frame::ToolStart {
        id: id.into(),
        name: name.into(),
        args: args.as_object().cloned().unwrap(),
        writes: false,
    }
}

fn ends(id: &str) -> Frame {
    Frame::ToolEnd {
        id: id.into(),
        name: "x".into(),
        ok: true,
        result: Value::Null,
        duration: None,
        loaded: false,
        failed: false,
        reason: None,
        unclear: false,
    }
}

fn nothing() -> ToolNames {
    ToolNames(HashSet::new())
}

fn title(text: &str) -> String {
    reasoning_title(text, &nothing())
}

fn said_before(text: &str) -> String {
    narration(text, &nothing())
}

#[test]
fn a_heading_or_the_first_finished_clause_is_the_models_phrase() {
    for (text, phrase) in [
        (
            "**Checking Nifty levels**\n\nI pull the quote.\n\n**Weighing the option chain**\n\nThe",
            "Weighing the option chain",
        ),
        (
            "The trader wants NIFTY levels. Let me look.",
            "The trader wants NIFTY levels",
        ),
        ("first thought, done.\n\nstill writi", "First thought, done"),
        ("no clause yet", ""),
        (
            "Weighing NIFTY_FUT against BANK_NIFTY spot. Then",
            "Weighing NIFTY_FUT against BANK_NIFTY spot",
        ),
    ] {
        assert_eq!(title(text), phrase, "{}", text);
    }
}

#[test]
fn the_models_words_lose_their_markdown_and_secrets_and_stay_short() {
    let secret = ["sk-", &"b".repeat(30)].concat();
    let text = format!("**Use** {} now.", secret);
    assert_eq!(words(&text, &nothing()), "Use redacted now");
    let long = words(&"word ".repeat(30), &nothing());
    assert!(long.chars().count() <= STATUS_PHRASE_MAX && long.ends_with('\u{2026}'));
    // Cut by characters, not bytes.
    let hindi = words(
        &"\u{928}\u{93f}\u{92b}\u{94d}\u{91f}\u{940} ".repeat(20),
        &nothing(),
    );
    assert!(hindi.chars().count() <= STATUS_PHRASE_MAX && hindi.ends_with('\u{2026}'));
}

#[test]
fn words_that_name_a_tool_or_read_as_code_are_never_a_phrase() {
    for said in [
        "Let me call get_quotes with {\"symbols\": [\"NIFTY\"]}.",
        "I will run place_order for 50 NIFTY.",
        "Let me call getquotes for NIFTY.",
        "Calling placeorder for 50 NIFTY.",
        "I'll use mcp__openalgo__get_option_chain on NIFTY.",
        "Now getOptionChain for NIFTY.",
        "Check `positions` first.",
        "Run quotes(NIFTY) now.",
        "Send qty=50 to the desk.",
        "Calling list mcp tools.",
        "Calling get quotes for NIFTY.",
        "Then symbol: NIFTY, quantity: 50, action: BUY.",
        "Setting quantity = 50.",
        "Sending quantity: 50 now.",
    ] {
        assert_eq!(title(said), "", "{}", said);
        assert_eq!(said_before(said), "", "{}", said);
    }
}

#[test]
fn plain_words_with_a_colon_or_a_tools_word_stay_a_phrase() {
    for said in [
        "Plan: buy 50 at the open.",
        "Waiting until 3:30 for the close.",
        "Placing the order after the open.",
        "Reading your order book.",
    ] {
        assert_eq!(said_before(said), said.trim_end_matches('.'));
    }
    assert_eq!(
        said_before("NIFTY is up 1.5%. Let me check the chain. "),
        "Let me check the chain"
    );
}

#[test]
fn a_turn_whose_words_name_a_tool_shows_the_step_instead() {
    let mut turn = Watched::new();
    turn.see(thinks("Let me call get_quotes with {\"symbols\": ..."));
    turn.see(thinks("}.\n\n"));
    assert_eq!(turn.shown(), ("", Step::Thinking));
    turn.see(says("I will run place_order for 50 NIFTY."));
    turn.see(starts("a", "place_order", json!({"symbol": "NIFTY"})));
    assert_eq!(turn.shown(), ("Preparing your order", Step::Orders));
    // A query that quotes code falls back to the step as well.
    turn.see(ends("a"));
    turn.see(starts(
        "b",
        "web_search",
        json!({"query": "get_quotes api"}),
    ));
    assert_eq!(turn.shown(), ("", Step::Web));
}

#[test]
fn a_connectors_own_tool_is_never_named_after_it_ran() {
    let mut turn = Watched::new();
    let args = json!({"server": "kite", "tool": "kite-holdings"});
    turn.see(starts("a", "call_mcp_tool", args));
    turn.see(ends("a"));
    for said in [
        "Kiteholdings again for the totals.\n\n",
        "Then kite holdings once more.\n\n",
    ] {
        turn.see(thinks(said));
        assert_eq!(turn.shown(), ("", Step::Thinking), "{}", said);
    }
}

#[test]
fn the_words_follow_the_turn_in_their_order() {
    let mut turn = Watched::new();
    turn.see(Frame::Start {
        run_id: "r".into(),
        session_id: "s".into(),
        conversation_id: WireId::Number(7),
        user_message_id: WireId::Number(1),
    });
    assert!(turn.sent.is_empty(), "the page says Thinking on its own");

    turn.see(thinks("**Checking Nifty levels**\n\nFirst the quote."));
    turn.see(starts("a", "get_quote", json!({"symbol": "NIFTY"})));
    assert_eq!(turn.shown(), ("Checking Nifty levels", Step::Prices));
    turn.see(ends("a"));
    assert_eq!(turn.shown(), ("", Step::Thinking));

    turn.see(says("Up 1%. Let me read the chain."));
    turn.see(starts(
        "b",
        "get_option_chain",
        json!({"underlying": "NIFTY"}),
    ));
    assert_eq!(turn.shown(), ("Let me read the chain", Step::Options));
    turn.see(ends("b"));
    turn.see(starts("c", "get_positions", json!({})));
    assert_eq!(turn.shown(), ("Looking at your positions", Step::Account));
    turn.see(ends("c"));
    turn.see(says("Here is"));
    assert_eq!(turn.shown(), ("", Step::Writing));

    let sent = turn.sent.len();
    turn.see(Frame::Done {
        reason: DoneReason::Stop,
    });
    turn.see(says("late"));
    turn.tick_after(5000);
    assert_eq!(turn.sent.len(), sent, "nothing after the answer's end");
}

/// The web keeps its status over the message, so the new answer's line says
/// "Thinking" while its text is being written.
#[test]
fn a_message_taken_in_begins_an_answer_whose_line_starts_afresh() {
    let mut turn = Watched::new();
    turn.see(says("One."));
    assert_eq!(turn.shown(), ("", Step::Writing));
    turn.see(Frame::Steered {
        content: "and TCS?".into(),
        message_id: WireId::Number(3),
        answer_id: WireId::Number(2),
    });
    let sent = turn.sent.len();
    turn.see(says("Two."));
    assert_eq!(turn.sent.len(), sent + 1);
    assert_eq!(turn.shown(), ("", Step::Writing));
}

#[test]
fn a_gap_holds_back_the_models_words_and_never_a_step() {
    let mut turn = Watched::new();
    for n in 0..100 {
        turn.see_after(1, thinks(&format!("**Step {}**\n\n", n)));
    }
    assert_eq!(turn.sent.len(), 1);
    turn.tick_after(FRAME_GAP.as_millis() as u64);
    assert_eq!(turn.shown(), ("Step 99", Step::Thinking));
    turn.see_after(1, starts("a", "get_funds", json!({})));
    assert_eq!(turn.shown().1, Step::Account);
    turn.see_after(1, ends("a"));
    assert_eq!(turn.shown(), ("", Step::Thinking));
}

#[test]
fn the_list_of_chats_hears_a_tool_at_once_and_thinking_at_most_once_a_second() {
    let mut turn = Watched::new();
    turn.see(starts("a", "get_quote", json!({"symbol": "NIFTY"})));
    turn.see_after(100, ends("a"));
    turn.see_after(100, starts("b", "web_search", json!({"query": "q"})));
    turn.see_after(1000, ends("b"));
    assert_eq!(turn.told, [Step::Prices, Step::Web, Step::Thinking]);
}

/// A long answer keeps no more of itself than a phrase is read from.
#[test]
fn what_is_kept_of_a_long_answer_is_bounded() {
    let mut turn = Watched::new();
    for _ in 0..2000 {
        turn.see_after(1, thinks("\u{928}\u{93f}fty "));
        turn.see_after(1, says("\u{928}\u{93f}fty "));
    }
    assert_eq!(turn.status.reasoning.chars().count(), REASONING_KEPT);
    assert_eq!(turn.status.text.chars().count(), NARRATION_KEPT);
}
