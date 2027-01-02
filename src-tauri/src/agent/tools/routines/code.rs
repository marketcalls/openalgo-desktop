//! What the model is told of `routine_code`, and what a call of it sets.
//!
//! The web's tool of this name saves Python. This one saves OpenScript, which
//! runs on a chart, so its arguments are the desktop's own: the web's, with a
//! symbol, an exchange and an interval. The card of a call, and that nothing is
//! saved without it, is [`crate::agent::routines::by_bot`]'s.

use crate::agent::chat::build::whole_number;
use crate::agent::contract::tool::ToolSpec;
use serde_json::{json, Map, Value};

pub(super) const NAME: &str = "routine_code";

const DESCRIPTION: &str =
    "Save OpenScript for a routine: a new code routine or check, or new code for one.
The trader approves this call with the whole code shown before anything is saved.
Only on the trader's own request in this chat.

The code is a study or a strategy in OpenScript, never Python. Read your
openscript skill before you write it. It runs on the routine's schedule or event,
over the last 1,000 closed bars of one chart, with no model. It reads bars and
nothing else: no account, no orders, no web, no file.

A code routine reports what its code found as a run's answer (the chat, the
inbox, the trader's alert channels): each alert() that fired on a bar since its
last run, the last value of each plot and a strategy's simulated position. Code
that has an alert() and raised none sends nothing, so give a rule an alert().
A check (kind \"check\") runs its code first on each scheduled time, free, and
wakes you with the task only when an alert() of it fired on a new bar.

No routine's code places an order. A trader who wants a script to trade deploys it
from Charts.";

fn text(description: &str) -> Value {
    json!({"type": "string", "description": description})
}

fn number(description: &str) -> Value {
    json!({"type": "integer", "description": description})
}

pub(super) fn spec() -> ToolSpec {
    let event = json!({
        "anyOf": [
            {
                "type": "object",
                "propertyNames": {"type": "string"},
                "additionalProperties": {"type": "string"}
            },
            {"type": "null"}
        ],
        "description": "For a code routine started by an event, as routine_manage takes it. Its code is told nothing of the event."
    });
    ToolSpec {
        name: NAME,
        description: DESCRIPTION.into(),
        parameters: json!({
            "type": "object",
            "properties": {
                "code": text("The whole script, at most 20000 characters."),
                "symbol": text("OpenAlgo symbol of its chart, as for get_quote, to make one."),
                "exchange": text("The exchange of that symbol, to make one."),
                "interval": text("The bars it runs on, such as 5m, 15m, 1h or D, to make one."),
                "routine": number("The routine's number, to replace its code; 0 to make one. Its chart stays unless you give another."),
                "name": text("A short name, to make one."),
                "task": text("For a check, what to do when it wakes you; for code, what it does in\na sentence."),
                "kind": text("code or check, to make one."),
                "when": text("The schedule in words or as a cron line, as routine_manage takes it."),
                "event": event,
                "time_limit": number("Seconds a run may take, 5 to 300; 60 unless set."),
            },
            "required": ["code"]
        }),
        needs_approval: true,
    }
}

/// The fields of its script a call sets, as the Automations page would send
/// them. Half a chart is none: the refusal says what one needs.
pub(super) fn values(args: &Map<String, Value>) -> Map<String, Value> {
    let given = |name: &str| args.get(name).and_then(Value::as_str).unwrap_or_default();
    let mut set = Map::new();
    set.insert("code".into(), json!(given("code")));
    let of_chart = ["symbol", "exchange", "interval"];
    if of_chart.iter().any(|part| !given(part).trim().is_empty()) {
        let chart = of_chart.map(|part| (part.to_string(), json!(given(part))));
        set.insert("chart".into(), Value::Object(chart.into_iter().collect()));
    }
    if let Some(seconds) = whole_number(args.get("time_limit")).filter(|seconds| *seconds != 0) {
        set.insert("time_limit".into(), json!(seconds));
    }
    let kind = given("kind").trim().to_lowercase();
    if kind == "check" {
        set.insert("check".into(), json!({"type": "code"}));
    }
    let kind = if kind.is_empty() { "code" } else { &kind };
    set.insert("kind".into(), json!(kind));
    set
}
