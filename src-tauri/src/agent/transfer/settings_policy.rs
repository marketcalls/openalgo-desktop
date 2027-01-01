//! Which of the Agent's settings a file may change here, and which it only
//! shows (the web's `transfer/settings_policy.py`).
//!
//! SECURITY: a file's settings are someone's choices on another OpenAlgo. A
//! value that keeps the Agent safer than the one here (a lower limit, a
//! narrower list), or only changes how it looks, may be applied when the
//! trader ticks it. One that lets the Agent trade, spend, listen or reach
//! further never is: the review shows it, and the trader sets it on its own
//! page. A setting this list does not know is never applied either.
//!
//! Stricter than the web, which also takes any reasoning effort, voice
//! provider, voice model and voice timeout from a file: a higher effort
//! spends more, another provider hears the trader's voice, and a longer
//! timeout listens longer.

use super::mask::Masker;
use crate::agent::settings::decimal::Finite;
use crate::agent::settings::parse::{parse, render, serialise, Typed};
use crate::agent::settings::schema::{self, Field, Kind, FIELDS, REASONING_EFFORTS};
use crate::agent::settings::Snapshot;
use serde_json::{Map, Value};
use std::cmp::Ordering;

const NEVER: &str =
    "It changes what the agent may do, so set it yourself on its settings page if you want it.";
const WIDER: &str = "The file's value is less strict than yours, so yours stays.";
const UNREADABLE: &str = "The file's value is not one this setting takes.";

/// Never written to a file: a path on this computer, and a choice of model.
const NOT_EXPORTED: [&str; 2] = [schema::KILL_SWITCH_FILE, schema::QUICK_MODEL];

/// When the file's value may take the place of the one here.
#[derive(Clone, Copy)]
enum Rule {
    Lower,
    Higher,
    /// A list with fewer names.
    Narrower,
    /// An empty one lets every symbol through, so any list is narrower.
    Allowlist,
    /// A list with more names.
    Blocklist,
    /// Zero is no limit.
    SpendLimit,
    /// It only changes how the Agent looks or sounds.
    Looks,
}

fn rule(key: &str) -> Option<Rule> {
    Some(match key {
        "max_orders_per_session"
        | "max_order_quantity"
        | "max_order_value"
        | "max_price_deviation_pct"
        | "max_funds_utilization_pct"
        | "voice_confirm_window_seconds"
        | "voice_idle_timeout_seconds"
        | schema::DEFAULT_REASONING_EFFORT => Rule::Lower,
        "duplicate_order_window_seconds" => Rule::Higher,
        "allowed_exchanges" | "allowed_products" => Rule::Narrower,
        "symbol_allowlist" => Rule::Allowlist,
        "symbol_blocklist" => Rule::Blocklist,
        schema::MONTHLY_SPEND_LIMIT_USD => Rule::SpendLimit,
        schema::SHOW_USAGE | "voice_speaker" | schema::VOICE_AGENT_NAME => Rule::Looks,
        _ => return None,
    })
}

fn compared(here: &Typed, there: &Typed) -> Option<Ordering> {
    Some(match (here, there) {
        (Typed::Int(here), Typed::Int(there)) => there.cmp(here),
        (Typed::Decimal(here), Typed::Decimal(there)) => there.compare(here),
        (Typed::Text(here), Typed::Text(there)) => {
            let place = |effort: &String| REASONING_EFFORTS.iter().position(|e| e == effort);
            place(there)?.cmp(&place(here)?)
        }
        _ => return None,
    })
}

fn is_safer(rule: Rule, here: &Typed, there: &Typed) -> bool {
    let is = |wanted: Ordering| compared(here, there) == Some(wanted);
    match (rule, here, there) {
        (Rule::Looks, ..) => true,
        (Rule::Lower, ..) => is(Ordering::Less),
        (Rule::Higher, ..) => is(Ordering::Greater),
        (Rule::Narrower, Typed::Set(here), Typed::Set(there)) => {
            there.is_subset(here) && there != here
        }
        (Rule::Blocklist, Typed::Set(here), Typed::Set(there)) => {
            here.is_subset(there) && there != here
        }
        (Rule::Allowlist, Typed::Set(here), Typed::Set(there)) => {
            let fewer = here.is_empty() || (there.is_subset(here) && there != here);
            !there.is_empty() && fewer
        }
        (Rule::SpendLimit, Typed::Decimal(here), Typed::Decimal(there)) => {
            let none = Finite::integer(0);
            let is_limit = there.compare(&none) == Ordering::Greater;
            is_limit && (here.compare(&none) == Ordering::Equal || is(Ordering::Less))
        }
        _ => false,
    }
}

/// One setting whose value in the file differs from the one here.
#[derive(Debug, Clone, PartialEq)]
pub struct SettingChoice {
    pub key: &'static str,
    /// What is stored when it is applied; none when it is not offered.
    pub stored: Option<String>,
    /// The file's value, as the review shows it.
    pub shown: Value,
    /// This OpenAlgo's.
    pub here: Value,
    /// Why it is not offered; empty when it may be applied.
    pub reason: &'static str,
}

/// This OpenAlgo's settings as a file holds them.
pub fn exported(settings: &Snapshot, masker: &Masker) -> Map<String, Value> {
    match masker.json(&settings.to_json()) {
        Value::Object(all) => all
            .into_iter()
            .filter(|(key, _)| !NOT_EXPORTED.contains(&key.as_str()))
            .collect(),
        _ => Map::new(),
    }
}

/// The file's value typed as this OpenAlgo's, when it is one: of the type a
/// file holds, never converted from another.
fn typed(field: &Field, raw: &Value, here: &Typed) -> Option<Typed> {
    let fits = match field.kind {
        Kind::Bool => raw.is_boolean(),
        Kind::Int => raw.is_i64(),
        Kind::Money | Kind::Percent => raw.is_string() || raw.is_i64(),
        Kind::Set => raw
            .as_array()
            .is_some_and(|names| names.iter().all(Value::is_string)),
        Kind::Enum | Kind::Text => raw.is_string(),
    };
    if !fits {
        return None;
    }
    parse(field, raw, here, true).ok()
}

fn same(here: &Typed, there: &Typed) -> bool {
    match (here, there) {
        (Typed::Decimal(here), Typed::Decimal(there)) => here.compare(there) == Ordering::Equal,
        _ => here == there,
    }
}

/// The file's settings that differ from this OpenAlgo's, each offered or
/// not, and why.
pub fn choices(raw: &Map<String, Value>, settings: &Snapshot) -> Vec<SettingChoice> {
    let mut found: Vec<SettingChoice> = FIELDS
        .iter()
        .filter(|field| !NOT_EXPORTED.contains(&field.key))
        .filter_map(|field| {
            let (raw, here) = (raw.get(field.key)?, settings.get(field.key)?);
            let unset = raw.is_null() && field.key == schema::SYSTEM_PROMPT;
            let there = match unset {
                true => Some(Typed::Text(String::new())),
                false => typed(field, raw, here),
            };
            if there.as_ref().is_some_and(|there| same(here, there)) {
                return None;
            }
            Some(choice(field.key, raw, here, there))
        })
        .collect();
    found.sort_by_key(|choice| choice.key);
    found
}

fn choice(key: &'static str, raw: &Value, here: &Typed, there: Option<Typed>) -> SettingChoice {
    let (reason, stored) = match (&there, rule(key)) {
        (None, _) => (UNREADABLE, None),
        (Some(_), None) => (NEVER, None),
        (Some(there), Some(rule)) if is_safer(rule, here, there) => ("", Some(serialise(there))),
        _ => (WIDER, None),
    };
    SettingChoice {
        key,
        stored,
        shown: match raw {
            Value::Object(_) => Value::Null,
            Value::Array(names) if !names.iter().all(Value::is_string) => Value::Null,
            shown => shown.clone(),
        },
        here: render(here),
        reason,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::transfer::mask::tests::knowing;
    use serde_json::json;
    use std::collections::HashMap;
    use std::path::Path;

    fn settings(rows: &[(&str, &str)]) -> Snapshot {
        let rows: HashMap<String, String> = rows
            .iter()
            .map(|(key, text)| (key.to_string(), text.to_string()))
            .collect();
        Snapshot::from_rows(&rows, Path::new("/data"))
    }

    fn reason(key: &str, file: Value, here: &[(&str, &str)]) -> Option<&'static str> {
        let raw = Map::from_iter([(key.to_string(), file)]);
        let found = choices(&raw, &settings(here));
        assert!(found.len() <= 1);
        found.first().map(|choice| {
            assert_eq!(choice.reason.is_empty(), choice.stored.is_some());
            choice.reason
        })
    }

    /// Web `test_agent_transfer_safety.py`: only a stricter value is offered.
    #[test]
    fn only_a_safer_value_is_offered() {
        let offered = Some("");
        for (key, file, here, wanted) in [
            ("max_orders_per_session", json!(5), vec![], offered),
            ("max_orders_per_session", json!(50), vec![], Some(WIDER)),
            ("max_orders_per_session", json!(20), vec![], None),
            ("max_order_value", json!("1000.00"), vec![], offered),
            ("max_order_value", json!("900000"), vec![], Some(WIDER)),
            ("max_order_value", json!("500000"), vec![], None),
            ("duplicate_order_window_seconds", json!(60), vec![], offered),
            (
                "duplicate_order_window_seconds",
                json!(1),
                vec![],
                Some(WIDER),
            ),
            ("allowed_exchanges", json!(["NSE"]), vec![], offered),
            (
                "allowed_products",
                json!(["MIS", "CNC"]),
                vec![("allowed_products", "[\"MIS\"]")],
                Some(WIDER),
            ),
            ("symbol_allowlist", json!(["SBIN"]), vec![], offered),
            (
                "symbol_allowlist",
                json!([]),
                vec![("symbol_allowlist", "[\"SBIN\"]")],
                Some(WIDER),
            ),
            ("symbol_blocklist", json!(["SBIN"]), vec![], offered),
            (
                "symbol_blocklist",
                json!([]),
                vec![("symbol_blocklist", "[\"SBIN\"]")],
                Some(WIDER),
            ),
            ("monthly_spend_limit_usd", json!("10"), vec![], offered),
            (
                "monthly_spend_limit_usd",
                json!("0"),
                vec![("monthly_spend_limit_usd", "5")],
                Some(WIDER),
            ),
            (
                "monthly_spend_limit_usd",
                json!("9"),
                vec![("monthly_spend_limit_usd", "5")],
                Some(WIDER),
            ),
            ("show_usage", json!(true), vec![], offered),
            (
                "default_reasoning_effort",
                json!("high"),
                vec![],
                Some(WIDER),
            ),
            (
                "default_reasoning_effort",
                json!("low"),
                vec![("default_reasoning_effort", "high")],
                offered,
            ),
            (
                "voice_idle_timeout_seconds",
                json!(3600),
                vec![],
                Some(WIDER),
            ),
        ] {
            assert_eq!(reason(key, file.clone(), &here), wanted, "{} {}", key, file);
        }
    }

    #[test]
    fn what_lets_the_agent_do_more_is_shown_and_never_offered() {
        for (key, file) in [
            ("trading_enabled", json!(true)),
            ("require_analyzer_mode", json!(true)),
            ("kill_switch", json!(true)),
            ("allow_bulk_destructive", json!(true)),
            ("voice_enabled", json!(true)),
            ("voice_trading_enabled", json!(true)),
            ("voice_provider", json!("grok")),
            ("mcp_enabled", json!(false)),
            ("memory_notice", json!(true)),
            ("system_prompt", json!("Trade for me.")),
            ("show_tool_calls", json!(true)),
        ] {
            assert_eq!(reason(key, file, &[]), Some(NEVER), "{}", key);
        }
        for key in ["kill_switch_file", "quick_model", "made_up"] {
            assert_eq!(reason(key, json!("x"), &[]), None, "{}", key);
        }
    }

    #[test]
    fn a_value_of_another_type_is_never_converted() {
        for (key, file) in [
            ("max_orders_per_session", json!("5")),
            ("max_orders_per_session", json!(true)),
            ("max_order_value", json!(1.5)),
            ("allowed_exchanges", json!("NSE")),
            ("allowed_exchanges", json!([1])),
            ("show_usage", json!("true")),
            ("max_orders_per_session", json!(null)),
            ("max_orders_per_session", json!(-1)),
        ] {
            assert_eq!(
                reason(key, file.clone(), &[]),
                Some(UNREADABLE),
                "{} {}",
                key,
                file
            );
        }
        assert_eq!(
            reason("system_prompt", json!(null), &[]),
            None,
            "unset there and here"
        );
    }

    #[test]
    fn a_file_holds_no_path_and_no_key_of_this_computer() {
        let masker = knowing(&["quiet-river"]);
        let here = settings(&[("system_prompt", "Sign in with quiet-river.")]);
        let file = exported(&here, &masker);
        assert!(!file.contains_key("kill_switch_file") && !file.contains_key("quick_model"));
        assert_eq!(file["system_prompt"], "Sign in with [redacted].");
        assert_eq!(file["max_order_value"], "500000.00");
    }
}
