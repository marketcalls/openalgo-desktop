// Partly ported from OpenMausBot (server/turn-route.ts), Copyright 2026 Milind Soni and
// OpenMausBot contributors, Apache License 2.0, by way of OpenAlgo web's
// services/agent/turn_route.py; changed: ported to Rust, messages in other scripts kept,
// no effort or variant handling.
//! Which messages the quick model may answer, and which model is quick.
//! Nothing here reads or writes.

use regex::{Regex, RegexSet};
use std::sync::LazyLock;

const SIMPLE_CHARS: usize = 280;
const SIMPLE_LINES: usize = 4;
const MAX_QUESTIONS: usize = 2;

/// A chat that already fills more than this share of the quick model's
/// window stays on the chosen model (the web's `QUICK_CONTEXT_SHARE`, 0.6).
const QUICK_CONTEXT_PERCENT: u64 = 60;

/// Something to do rather than to know.
const ACTION: &str = r"(?i)\b(build|fix|debug|implement|refactor|write|create|generate|deploy|install|run|test|search|find|look up|browse|open|edit|change|update|delete|remove|rename|move|migrate|analy[sz]e|review|compare|research|summari[sz]e|translate|draft|send|email|schedule|download|upload|scrape|plan|design|calculate|convert|backtest|scan|screen|optimi[sz]e|code|script|strategy|strategies|python|pine|alert|alerts|watch|monitor)\b";

/// Anything that could lead to an order. Matching too much only keeps a
/// message on the chosen model.
const ORDER: &str = r"(?i)\b(buy|sell|order|orders|place|exit|square|squareoff|close|cancel|modify|short|cover|hedge|book|stop ?loss|sl|trail|trade|trades|execute|enter|entry|quantity|qty|lot|lots|invest|average|averaging|accumulate|add|reduce|trim)\b";

const CODE: &str = r"(?m)```|`[^`\n]+`|\b(function|const|let|class|import|def)\b|(?i:\bselect\b[\s\S]*\bfrom\b)|[{};]\s*$|\w+\.(ts|tsx|js|py|go|rs|json|md|sh|yml|yaml|sql|css|html|csv|xlsx|pdf)\b|https?://|(^|\s)[~.]?/[\w.-]+/";

/// A go-ahead: it continues what the chosen model offered.
const GO_AHEAD: &str = r"(?i)^(yes|yep|yeah|ok(ay)?|sure|go( ahead| on)?|do it|continue|proceed|please do|sounds good|retry|try again)($|\W)";

const THANKS: &str =
    r"(?i)^(thanks|thank you|thx|ty|cool|nice|great|perfect|awesome|got it|lol|haha)\b[\s!.]*$";

const FAST: &str =
    r"(?i)(^|[-_/. ])(haiku|flash|mini|nano|lite|small|fast|instant|spark|turbo|air)($|[-_/. \d])";

const VENDOR: &str =
    r"(?i)^(gpt|o\d|claude|gemini|glm|deepseek|grok|qwen|mistral|llama|composer|kimi)";

fn pattern(source: &str) -> Option<Regex> {
    Regex::new(source)
        .inspect_err(|e| tracing::error!("A rule of the quick model cannot be read: {}", e))
        .ok()
}

/// What keeps a message on the chosen model. A set that cannot be read keeps
/// every message there.
static STAYS: LazyLock<Option<RegexSet>> = LazyLock::new(|| {
    RegexSet::new([ACTION, ORDER, CODE, GO_AHEAD])
        .inspect_err(|e| tracing::error!("The quick model's rules cannot be read: {}", e))
        .ok()
});
static IS_THANKS: LazyLock<Option<Regex>> = LazyLock::new(|| pattern(THANKS));
static IS_FAST: LazyLock<Option<Regex>> = LazyLock::new(|| pattern(FAST));
static HAS_VENDOR: LazyLock<Option<Regex>> = LazyLock::new(|| pattern(VENDOR));

fn matches(rule: Option<&Regex>, text: &str) -> bool {
    rule.is_some_and(|r| r.is_match(text))
}

/// Whether a message is simple enough for the quick model (the web's
/// `classify`). `files` ride with it; `after_tools` says that the chat's last
/// answer used a tool, after which only thanks are simple.
pub fn is_simple(message: &str, files: usize, after_tools: bool) -> bool {
    let text = message.trim();
    let short = !text.is_empty()
        && text.chars().count() <= SIMPLE_CHARS
        && line_count(text) <= SIMPLE_LINES
        && text.matches('?').count() <= MAX_QUESTIONS;
    short
        && files == 0
        && !in_another_script(text)
        && !STAYS.as_ref().is_none_or(|rules| rules.is_match(text))
        && (!after_tools || matches(IS_THANKS.as_ref(), text))
}

/// Python's `splitlines`, counted.
fn line_count(text: &str) -> usize {
    let breaks = |c: char| {
        matches!(
            c,
            '\n' | '\r' | '\u{b}' | '\u{c}' | '\u{1c}'
                ..='\u{1e}' | '\u{85}' | '\u{2028}' | '\u{2029}'
        )
    };
    text.replace("\r\n", "\n").split(breaks).count()
}

/// The word lists above are English: they cannot see that a message in Hindi
/// or Tamil asks for an order or for work, so it stays on the chosen model.
/// The web sends it to the quick one.
fn in_another_script(text: &str) -> bool {
    text.chars().any(|c| c.is_alphabetic() && !c.is_ascii())
}

fn is_fast(model: &str) -> bool {
    matches(IS_FAST.as_ref(), model)
}

/// Who makes a model, from the start of its name after the last `/`.
fn vendor(model: &str) -> Option<String> {
    let name = model.rsplit('/').next().unwrap_or(model);
    let found = HAS_VENDOR.as_ref()?.find(name)?;
    Some(found.as_str().to_ascii_lowercase())
}

/// Whether `model` is the quick one of `chosen`'s vendor (the web's
/// `fast_model`). Never when `chosen` is quick itself or its vendor is not
/// known: a router such as OpenRouter would move a Claude chat to another
/// vendor's model.
pub fn is_quick_of(model: &str, chosen: &str) -> bool {
    let maker = vendor(chosen);
    maker.is_some()
        && model != chosen
        && !is_fast(chosen)
        && is_fast(model)
        && vendor(model) == maker
}

/// Whether `tokens` leave the quick model's window room; never when its
/// window is unknown.
pub fn fits(tokens: u64, window: Option<u32>) -> bool {
    window.is_some_and(|w| tokens.saturating_mul(100) <= u64::from(w) * QUICK_CONTEXT_PERCENT)
}

/// The web's `test/test_agent_turn_route.py`.
#[cfg(test)]
mod tests {
    use super::*;

    const CLAUDE: [&str; 4] = [
        "claude-opus-5-5",
        "claude-sonnet-5-5",
        "claude-haiku-5-5",
        "claude-haiku-4-5",
    ];

    fn quick<'a>(offered: &[&'a str], chosen: &str) -> Option<&'a str> {
        offered.iter().copied().find(|m| is_quick_of(m, chosen))
    }

    #[test]
    fn a_short_question_with_nothing_to_act_on_is_simple() {
        for text in [
            "What is a covered call?",
            "Where is NIFTY now?",
            "What does RSI mean",
            "What was the return from SBIN last year?",
            "thanks",
        ] {
            assert!(is_simple(text, 0, false), "{}", text);
        }
    }

    #[test]
    fn anything_that_could_lead_to_an_order_is_never_simple() {
        for text in [
            "Buy 1 SBIN at market",
            "sell half my RELIANCE",
            "Exit all positions",
            "square off NIFTY futures",
            "close my SBIN position",
            "cancel the pending order",
            "modify the stop loss to 820",
            "place a GTT for INFY",
            "add 10 more TCS",
            "What qty should I take?",
        ] {
            assert!(!is_simple(text, 0, false), "{}", text);
        }
    }

    #[test]
    fn work_code_links_long_text_and_go_aheads_are_not_simple() {
        let long = "x".repeat(SIMPLE_CHARS + 1);
        for text in [
            "Write a Python strategy for the 9 and 21 EMA cross",
            "backtest this on SBIN",
            "compare HDFCBANK and ICICIBANK",
            "`ta.ema(close, 9)`",
            "read https://www.nseindia.com/reports/fii-dii",
            "select * from positions",
            "SELECT symbol FROM holdings",
            "SELECT *\nFROM positions",
            "yes",
            "go ahead",
            &long,
            "one\ntwo\nthree\nfour\nfive",
            "one\u{2028}two\r\nthree\rfour\u{85}five",
            "what? why? how?",
            "",
        ] {
            assert!(!is_simple(text, 0, false), "{}", text);
        }
        assert!(is_simple("one\r\ntwo\r\nthree\r\nfour", 0, false));
        assert!(!is_simple("What is this?", 1, false), "a file rides along");
    }

    #[test]
    fn after_an_answer_that_used_tools_only_thanks_are_simple() {
        assert!(!is_simple("and RELIANCE?", 0, true));
        assert!(is_simple("thanks!", 0, true));
    }

    /// Not on the web: its English word lists find nothing in these.
    #[test]
    fn a_message_in_another_script_stays_on_the_chosen_model() {
        for text in [
            "\u{90f}\u{938}\u{92c}\u{940}\u{906}\u{908} \u{916}\u{930}\u{940}\u{926}\u{94b}",
            "SBIN \u{bb5}\u{bbe}\u{b99}\u{bcd}\u{b95}\u{bc1}",
        ] {
            assert!(!is_simple(text, 0, false), "{}", text);
        }
        assert!(is_simple("What is NIFTY at? \u{1f642} \u{20b9}", 0, false));
    }

    #[test]
    fn the_quick_model_is_the_first_fast_one_of_the_same_vendor() {
        assert_eq!(quick(&CLAUDE, CLAUDE[0]), Some("claude-haiku-5-5"));
        let gpt = ["gpt-5.5", "gpt-5.5-mini", "gpt-5.5-nano"];
        assert_eq!(quick(&gpt, "gpt-5.5"), Some("gpt-5.5-mini"));
        let routed = [
            "openrouter/google/gemini-3-flash",
            "openrouter/anthropic/claude-haiku-5-5",
        ];
        assert_eq!(
            quick(&routed, "openrouter/anthropic/claude-opus-5-5"),
            Some("openrouter/anthropic/claude-haiku-5-5")
        );
    }

    #[test]
    fn there_is_none_when_the_chosen_one_is_quick_or_no_one_offers_one() {
        assert_eq!(quick(&CLAUDE, "claude-haiku-5-5"), None);
        assert_eq!(quick(&["acme-large", "acme-mini"], "acme-large"), None);
        let others = ["openrouter/acme/mini", "phi-4-mini", "gemini-3-flash"];
        assert_eq!(quick(&others, CLAUDE[0]), None);
        assert_eq!(quick(&CLAUDE[..2], CLAUDE[0]), None);
    }

    /// The web's `test_a_long_conversation_stays_on_the_chosen_model` and the
    /// one for a window that is not known.
    #[test]
    fn a_chat_must_leave_the_quick_model_room() {
        assert!(fits(120_000, Some(200_000)));
        assert!(!fits(120_001, Some(200_000)));
        assert!(!fits(1_000, None));
        assert!(!fits(u64::MAX, Some(u32::MAX)));
    }
}
