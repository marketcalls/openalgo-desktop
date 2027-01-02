//! What a save changed in a bot, field by field, so the trader sees how the
//! bot came to be as it is and can put earlier instructions back (the web's
//! `services/agent/bot_history.py`, openalgo#2626).
//!
//! Every value is kept with secrets masked, and an earlier version of the
//! instructions is offered back only when masking left it whole, so the
//! editor never puts a redaction mark where a key was.

use super::Bot;
use crate::agent::models;
use crate::agent::redact::redact_secrets;
use crate::agent::tools::numbers::grouped;
use rusqlite::Connection;
use serde_json::Value;

/// Characters of a name or a job a summary shows.
const ONE_LINE: usize = 200;

/// Every field the history keeps, in the editor's order, with the word for
/// it and what it reads as while it is not set. The place in the sidebar is
/// left out: that changes by dragging.
const FIELDS: &[(&str, &str, &str)] = &[
    ("name", "Name", "none"),
    ("description", "Description", "none"),
    ("instructions", "Instructions", "none"),
    ("color", "Colour", "none"),
    ("face_color", "Face", "cut out"),
    ("shape", "Shape", "candle"),
    ("model_id", "Model", "the default model"),
    ("reasoning_effort", "Reasoning", "the model's own"),
    ("toolkits", "Tools", "all"),
    ("connectors", "External data", "all"),
    ("skills", "Skills", "none"),
    ("may_trade", "Trading", "off"),
    ("paper", "Trade in the sandbox", "off"),
    ("archived", "Archived", "off"),
    ("automations_on", "Automations", "off"),
];

/// One changed field, as `ag_bot_change` keeps it.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub field: &'static str,
    pub summary: String,
    pub before: String,
    pub after: String,
    /// `before` is the exact earlier instructions.
    pub restorable: bool,
}

/// A value as the history shows it.
fn shown(conn: &Connection, field: &str, value: &Value, unset: &str) -> String {
    let text = match value {
        Value::Bool(on) => if *on { "on" } else { "off" }.into(),
        // A model that is gone, or cannot be read, is named by its number.
        Value::Number(id) => match models::store::get(conn, id.as_i64().unwrap_or_default()) {
            Ok(Some(m)) => m.display_name,
            Ok(None) | Err(_) => format!("model {}", id),
        },
        Value::Array(names) if names.is_empty() => "none".into(),
        Value::Array(names) => {
            let names: Vec<&str> = names.iter().filter_map(Value::as_str).collect();
            names.join(", ")
        }
        Value::String(text) if matches!(field, "name" | "description") => {
            let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
            format!("\"{}\"", line.chars().take(ONE_LINE).collect::<String>())
        }
        Value::String(text) => text.clone(),
        Value::Null | Value::Object(_) => unset.into(),
    };
    redact_secrets(&text)
}

fn instructions(before: &Value, after: &Value) -> Change {
    let (old, new) = (
        before.as_str().unwrap_or_default(),
        after.as_str().unwrap_or_default(),
    );
    let size = |text: &str| grouped(&text.chars().count().to_string());
    let kept = redact_secrets(old);
    Change {
        field: "instructions",
        summary: format!("Instructions: {} to {} characters", size(old), size(new)),
        restorable: kept == old,
        before: kept,
        after: redact_secrets(new),
    }
}

/// The fields that differ between two states of a bot.
pub fn changes(conn: &Connection, before: &Bot, after: &Bot) -> Vec<Change> {
    let (before, after) = (before.to_json(), after.to_json());
    let mut found = Vec::new();
    for &(field, label, unset) in FIELDS {
        let (old, new) = (&before[field], &after[field]);
        // No skills chosen and none left on read the same.
        let nothing = |v: &Value| v.is_null() || v.as_array().is_some_and(Vec::is_empty);
        if old == new || (field == "skills" && nothing(old) && nothing(new)) {
            continue;
        }
        found.push(match field {
            "instructions" => instructions(old, new),
            "archived" => {
                let put_away = new.as_bool() == Some(true);
                let (summary, before, after) = if put_away {
                    ("Archived", "in the sidebar", "archived")
                } else {
                    ("Restored", "archived", "in the sidebar")
                };
                Change {
                    field,
                    summary: summary.into(),
                    before: before.into(),
                    after: after.into(),
                    restorable: false,
                }
            }
            _ => {
                let old = shown(conn, field, old, unset);
                let new = shown(conn, field, new, unset);
                Change {
                    field,
                    summary: format!("{}: {} to {}", label, old, new),
                    before: old,
                    after: new,
                    restorable: false,
                }
            }
        });
    }
    found
}
