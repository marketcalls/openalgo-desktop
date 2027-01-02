//! What became of a tool call, for its step in the chat (the web's
//! `services/agent/write_actions.py`, openalgo#2618).
//!
//! An order the broker rejected still "ran": its tool answered. So the tool
//! that refuses marks its own result ([`crate::agent::tools::answer::wrapped`])
//! and the step carries the mark and the reason. The chat shows a call that
//! changes something and did not go through even while it hides its steps.
//!
//! The reason is written for the model. Here the trader reads it too, so
//! what only tells the model what to do is taken out, which the web leaves
//! in.

use super::status::sentences;
use crate::agent::contract::tool::ToolOutcome;
use crate::agent::prompts::untrusted::{tool_result_body, Outcome};
use crate::agent::redact::redact_secrets;
use crate::agent::tools::phrases;
use serde_json::Value;

/// The longest reason the chat shows (the web's `MAX_REASON_CHARS`).
const MAX_REASON_CHARS: usize = 300;

/// What the reason of an approved call says whose tool is gone.
pub const SWITCHED_OFF: &str =
    "The Agent may no longer do this: it was switched off after you were asked.";

/// How a sentence that only tells the model what to do begins.
const TO_THE_MODEL: [&str; 11] = [
    "Tell the operator",
    "Tell the trader",
    "Tell the user",
    "Tell them",
    "Quote a few words",
    "Make the call again",
    "Write it without",
    "Report it to the",
    "Do not ",
    "Do NOT ",
    "Call ",
];

/// How a call ended, as its step says it.
#[derive(Debug, Default, PartialEq)]
pub struct Ended {
    /// It did not do what it was asked.
    pub failed: bool,
    /// Why, in the platform's, the broker's or a connector's words. None when
    /// the result does not say.
    pub reason: Option<String>,
    /// It was sent and may have been done.
    pub unclear: bool,
}

/// Read a call's end from what its tool answered.
pub fn ended(outcome: &ToolOutcome) -> Ended {
    match Outcome::of(outcome.text()) {
        Outcome::Unclear => Ended {
            unclear: true,
            ..Ended::default()
        },
        Outcome::Done if outcome.is_ok() => Ended::default(),
        _ => Ended {
            failed: true,
            reason: tool_result_body(outcome.text()).and_then(reason),
            ..Ended::default()
        },
    }
}

/// The `message` or `error` of a JSON payload, or the tool's own sentence.
fn reason(body: &str) -> Option<String> {
    match serde_json::from_str::<Value>(body) {
        Err(_) => for_the_trader(body),
        Ok(says) => ["message", "error"]
            .iter()
            .filter_map(|key| says.get(*key)?.as_str())
            .find(|said| !said.trim().is_empty())
            .and_then(for_the_trader),
    }
}

/// A result's sentence without what only tells the model what to do.
pub(crate) fn for_the_trader(said: &str) -> Option<String> {
    let masked = redact_secrets(said);
    // "Blocked by the risk guard [kill_switch]: the reason".
    let plain = match masked.strip_prefix("Blocked by the risk guard [") {
        Some(rest) => rest.split_once("]: ").map_or(rest, |(_, why)| why),
        None => &masked,
    };
    let kept: Vec<&str> = sentences(plain)
        .into_iter()
        .map(str::trim)
        .filter(|s| !is_to_the_model(s))
        .collect();
    let words = kept.join(" ");
    let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
    if words.chars().count() > MAX_REASON_CHARS {
        let head: String = words.chars().take(MAX_REASON_CHARS - 3).collect();
        return Some(format!("{}...", head.trim_end()));
    }
    (!words.is_empty()).then_some(words)
}

fn is_to_the_model(sentence: &str) -> bool {
    TO_THE_MODEL.iter().any(|start| sentence.starts_with(start))
        || phrases::names().any(|tool| tool.contains('_') && sentence.contains(tool))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::tools::answer::wrapped;
    use crate::agent::tools::orders::{INTERNAL_MESSAGE, UNKNOWN_MESSAGE};
    use serde_json::json;

    fn of(payload: Value) -> Ended {
        ended(&wrapped(
            "place_order",
            &payload,
            &[("symbol", Some("SBIN"))],
        ))
    }

    fn why(message: &str) -> Option<String> {
        let end = of(json!({"ok": false, "message": message}));
        assert!(end.failed && !end.unclear);
        end.reason
    }

    /// The web's `TestTheStep`: the broker's words, its mark, and nothing on
    /// a call that went through.
    #[test]
    fn a_rejected_order_says_why_and_one_that_went_through_is_not_failed() {
        let said = "RMS:Margin Exceeds, Required:1200.00, Available:300.00";
        assert_eq!(why(said).as_deref(), Some(said));
        assert_eq!(
            of(json!({"ok": true, "status": "success"})),
            Ended::default()
        );
        assert_eq!(ended(&ToolOutcome::Ok("Drew it.".into())), Ended::default());
        // A call that raised says so, but not why: its words are the model's.
        assert_eq!(
            ended(&ToolOutcome::Retry("The 'x' argument is invalid.".into())),
            Ended {
                failed: true,
                ..Ended::default()
            }
        );
        let key = ["sk-", &"abcdef".repeat(4)].concat();
        let saved = json!({"ok": false, "error": format!("Key {} was refused.", key)});
        let reason = of(saved).reason.unwrap();
        assert!(!reason.contains("abcdefabcdef"), "{}", reason);
        let long = why(&"word ".repeat(200)).unwrap();
        assert_eq!((long.chars().count(), long.ends_with("...")), (300, true));
    }

    /// "It did not go through" invites a second order.
    #[test]
    fn an_order_whose_fate_is_not_known_is_never_called_failed() {
        let end = of(json!({"ok": false, "status": "unknown", "message": UNKNOWN_MESSAGE}));
        assert_eq!(
            end,
            Ended {
                unclear: true,
                ..Ended::default()
            }
        );
    }

    #[test]
    fn what_only_tells_the_model_what_to_do_is_not_the_traders_reason() {
        assert_eq!(
            why("Blocked by the risk guard [kill_switch]: The agent kill switch is engaged. Release it in the agent settings to resume trading.").as_deref(),
            Some("The agent kill switch is engaged. Release it in the agent settings to resume trading.")
        );
        let internal = why(INTERNAL_MESSAGE).unwrap();
        assert!(
            internal.ends_with("so nothing was placed or changed."),
            "{}",
            internal
        );
        assert_eq!(
            why("The position service reported no open quantity for SBIN, so no order was sent. That does not prove the position is closed: some brokers report positions as flat when they are not. Call get_positions and check this exact symbol.").as_deref(),
            Some("The position service reported no open quantity for SBIN, so no order was sent. That does not prove the position is closed: some brokers report positions as flat when they are not.")
        );
        assert_eq!(why("Do not call the tool again."), None);
        assert_eq!(
            why("Not saved. No entry in your memory contains 'tin'. Quote a few words of the entry exactly as it is written in YOUR MEMORY.").as_deref(),
            Some("Not saved. No entry in your memory contains 'tin'.")
        );
    }
}
