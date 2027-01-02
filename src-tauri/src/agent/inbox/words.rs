//! What an item of the Inbox says: its subject, and one sentence on what
//! approving a call does (the web's `engines/approvals.py` summaries).

use crate::agent::redact::redact_secrets;
use crate::agent::run::PausedState;
use crate::agent::tools::mcp;
use crate::agent::tools::orders::MUTATING_TOOLS;
use regex::Regex;
use serde_json::{json, Map, Value};
use std::sync::LazyLock;

/// The longest subject (the web's `SUBJECT_CHARS`).
pub const SUBJECT_CHARS: usize = 200;
/// The longest text (the web's `PREVIEW_CHARS`).
pub const PREVIEW_CHARS: usize = 600;

/// The marker an answer OpenAlgo starts opens with, `[Watch] ` and the like.
static MARKER: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"^\[[^\]\n]{1,20}\]\s*").ok());

/// `text` on one line, its keys masked, cut to `limit` characters.
pub fn one_line(text: &str, limit: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let flat = redact_secrets(&flat);
    if flat.chars().count() <= limit {
        return flat;
    }
    let kept: String = flat.chars().take(limit.saturating_sub(3)).collect();
    format!("{}...", kept.trim_end())
}

/// What a message that started an answer is about: itself, without the
/// marker of an answer OpenAlgo started.
pub fn subject_of(opening: &str) -> String {
    let text = opening.trim();
    let text = match MARKER.as_ref() {
        Some(marker) => marker.replace(text, ""),
        None => text.into(),
    };
    one_line(&text, SUBJECT_CHARS)
}

/// What a call does: `order`, `connector` or `confirmation` (a save).
fn call_kind(tool: &str) -> &'static str {
    if MUTATING_TOOLS.contains(&tool) {
        "order"
    } else if mcp::is_request(tool) {
        "connector"
    } else {
        "confirmation"
    }
}

/// An argument as the trader reads it; empty when there is none.
fn text(args: &Map<String, Value>, name: &str) -> String {
    match args.get(name) {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.trim().to_string(),
        Some(other) => other.to_string(),
    }
}

fn or(value: String, missing: &str) -> String {
    if value.is_empty() {
        missing.to_string()
    } else {
        value
    }
}

/// One sentence on what approving a call does.
pub(crate) fn call_summary(tool: &str, args: &Map<String, Value>) -> String {
    match call_kind(tool) {
        "order" => order_summary(tool, args),
        "connector" => format!(
            "Send these arguments to {}'s {} tool.",
            or(text(args, "server"), "a connector"),
            or(text(args, "tool"), "unnamed")
        ),
        _ => save_summary(tool, args),
    }
}

/// The web's `order_summary`.
fn order_summary(tool: &str, args: &Map<String, Value>) -> String {
    let (symbol, exchange) = (text(args, "symbol"), text(args, "exchange"));
    let product = text(args, "product");
    let place = if exchange.is_empty() {
        String::new()
    } else {
        format!(" on {}", exchange)
    };
    let held = if product.is_empty() {
        String::new()
    } else {
        format!(" ({})", product)
    };
    let order_id = || or(text(args, "order_id"), "with no id");
    match tool {
        "place_order" | "modify_order" => {
            let size = text(args, "quantity");
            let size = if size.is_empty() {
                size
            } else {
                format!(" {}", size)
            };
            let order = format!(
                "{}{} {}{}{}{}",
                side_of(&text(args, "action")),
                size,
                or(symbol, "an unnamed symbol"),
                place,
                price_phrase(args),
                held
            );
            if tool == "modify_order" {
                format!("Change order {} to: {}.", order_id(), order)
            } else {
                format!("{}.", order)
            }
        }
        "place_smart_order" => format!(
            "Bring the {} position{}{} to {}, trading{}.",
            or(symbol, "unnamed"),
            place,
            held,
            or(text(args, "position_size"), "an unstated size"),
            price_phrase(args)
        ),
        "cancel_order" => format!("Cancel order {}.", order_id()),
        "cancel_all_orders" => "Cancel every open order.".into(),
        "close_position" => format!(
            "Close the {} position{}{} at market.",
            or(symbol, "unnamed"),
            place,
            held
        ),
        "close_all_positions" => "Close every open position at market.".into(),
        _ => format!("Run {}.", tool),
    }
}

/// `BUY` as `Buy`.
pub(crate) fn side_of(action: &str) -> String {
    let mut letters = action.chars();
    match letters.next() {
        None => "Trade".into(),
        Some(first) => first
            .to_uppercase()
            .chain(letters.flat_map(char::to_lowercase))
            .collect(),
    }
}

fn price_phrase(args: &Map<String, Value>) -> String {
    let kind = or(text(args, "price_type").to_uppercase(), "MARKET");
    let (price, trigger) = (text(args, "price"), text(args, "trigger_price"));
    match kind.as_str() {
        "MARKET" => " at market".into(),
        "LIMIT" if price.is_empty() => " at limit".into(),
        "LIMIT" => format!(" at limit {}", price),
        "SL" | "SL-M" => {
            let what = if kind == "SL" { "limit" } else { "market" };
            let stop = if trigger.is_empty() {
                String::new()
            } else {
                format!(" triggered at {}", trigger)
            };
            let limit = if kind == "SL" && !price.is_empty() {
                format!(", limit {}", price)
            } else {
                String::new()
            };
            format!(" as a stop {} order{}{}", what, stop, limit)
        }
        other => format!(" as {}", other),
    }
}

/// The web's `confirmation_summary`, for the saves the desktop has. What a
/// bot keeps for itself is the desktop's own to ask about.
fn save_summary(tool: &str, shown: &Map<String, Value>) -> String {
    let (name, filename) = (text(shown, "name"), text(shown, "filename"));
    let named = if name.is_empty() {
        String::new()
    } else {
        format!(": {}", name)
    };
    match tool {
        "save_flow" => format!("Save the flow{}.", named),
        "save_openscript" => {
            let verb = if shown.get("replace") == Some(&Value::Bool(true)) {
                "Replace"
            } else {
                "Save"
            };
            let study = if filename.is_empty() {
                "an OpenScript study".to_string()
            } else {
                format!("the OpenScript study {}", filename)
            };
            format!("{} {}.", verb, study)
        }
        "routine_code" => format!("Save the code of an automation{}.", named),
        "memory_update" => "Change what the bot remembers.".into(),
        "skill_manage" => format!("Change a skill the bot keeps{}.", named),
        _ => format!("Run {}.", tool),
    }
}

/// What an approval's calls do, on one line.
pub fn calls_in_words(paused: &PausedState) -> String {
    let said: Vec<String> = paused
        .calls
        .iter()
        .map(|c| call_summary(&c.requirement.tool_name, &c.requirement.args))
        .collect();
    one_line(&said.join(" "), PREVIEW_CHARS)
}

/// The card of an approval as the page draws it: what the run keeps of its
/// calls is the one copy, and the item holds none (the web's `card`).
pub fn approval_card(paused: &PausedState, session_id: &str) -> Value {
    let requirements: Vec<Value> = paused
        .calls
        .iter()
        .map(|c| {
            let asked = &c.requirement;
            json!({
                "id": asked.id,
                "tool_call_id": asked.tool_call_id,
                "tool_name": asked.tool_name,
                "args": asked.args,
                "missing": asked.missing,
                "kind": call_kind(&asked.tool_name),
                "summary": call_summary(&asked.tool_name, &asked.args),
                "reason": asked.reason,
            })
        })
        .collect();
    let orders = paused
        .calls
        .iter()
        .any(|c| call_kind(&c.requirement.tool_name) == "order");
    json!({
        "source": "api",
        "session_id": session_id,
        "requirements": requirements,
        "trading": paused.trading,
        "question_id": paused.user_message_id,
        "paper": orders && paused.goes_to_the_sandbox(),
    })
}

/// What an approval's calls lack; a call that lacks something is not
/// approved.
pub fn lacks(paused: &PausedState) -> Vec<&str> {
    let calls = paused.calls.iter();
    calls
        .flat_map(|c| c.requirement.missing.iter().map(String::as_str))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn says(tool: &str, args: Value) -> String {
        call_summary(tool, args.as_object().unwrap())
    }

    /// The web's `order_summary`, sentence for sentence.
    #[test]
    fn a_call_is_said_in_a_traders_words() {
        let limit = json!({"symbol": "SBIN", "exchange": "NSE", "action": "BUY", "quantity": 10,
            "price_type": "LIMIT", "price": 812.5, "product": "MIS"});
        assert_eq!(
            says("place_order", limit),
            "Buy 10 SBIN on NSE at limit 812.5 (MIS)."
        );
        let stop = json!({"order_id": "26", "symbol": "SBIN", "action": "SELL", "quantity": "5",
            "price_type": "SL", "price": "800", "trigger_price": "801"});
        assert_eq!(
            says("modify_order", stop),
            "Change order 26 to: Sell 5 SBIN as a stop limit order triggered at 801, limit 800."
        );
        let smart = json!({"symbol": "SBIN", "position_size": 0, "product": "NRML"});
        assert_eq!(
            says("place_smart_order", smart),
            "Bring the SBIN position (NRML) to 0, trading at market."
        );
        for (tool, said) in [
            ("place_order", "Trade an unnamed symbol at market."),
            ("cancel_order", "Cancel order with no id."),
            ("cancel_all_orders", "Cancel every open order."),
            ("close_position", "Close the unnamed position at market."),
            (
                "close_all_positions",
                "Close every open position at market.",
            ),
            (
                "request_mcp_action",
                "Send these arguments to a connector's unnamed tool.",
            ),
            (
                "call_mcp_tool",
                "Send these arguments to a connector's unnamed tool.",
            ),
            ("save_openscript", "Save an OpenScript study."),
            ("save_flow", "Save the flow."),
            ("routine_code", "Save the code of an automation."),
        ] {
            assert_eq!(says(tool, json!({})), said);
        }
    }

    /// Every order tool has a sentence of its own, so none reads `Run ...`.
    #[test]
    fn every_order_tool_has_a_sentence() {
        for tool in MUTATING_TOOLS {
            assert!(!says(tool, json!({})).starts_with("Run "), "{}", tool);
        }
    }

    /// Web `test_a_subject_is_the_opening_without_its_marker`.
    #[test]
    fn a_subject_is_the_opening_without_its_marker() {
        for (opening, subject) in [
            ("[Watch] SBIN is at 800.00", "SBIN is at 800.00"),
            ("  [Check back] look\n again ", "look again"),
            ("What is [this] about?", "What is [this] about?"),
            (
                "[a marker that is far too long to be one] x",
                "[a marker that is far too long to be one] x",
            ),
        ] {
            assert_eq!(subject_of(opening), subject);
        }
        let long = subject_of(&"word ".repeat(100));
        assert!(long.ends_with("..."), "{}", long);
        assert!(long.chars().count() <= SUBJECT_CHARS);
    }

    #[test]
    fn a_key_in_a_message_is_masked() {
        let key = ["sk", "-", "abcdefghijklmnopqrstuvwx"].concat();
        let said = subject_of(&format!("use {} now", key));
        assert!(!said.contains(&key), "{}", said);
    }
}
