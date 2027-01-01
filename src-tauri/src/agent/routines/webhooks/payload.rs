//! What a call sent, as the run reads it (the web's
//! `routine_triggers.read_payload`): JSON and forms laid out, any other text
//! as it is, cut, and with what looks like a key taken out.
//!
//! A sender puts its own secret in its alerts as often as not, and the
//! address may be in them too. Neither is for the model or the chat, so a
//! value is taken out for its name as well as for its shape, in text that
//! could not be laid out too (the web does that by name in JSON and forms
//! alone).

use super::super::schedule::Said;
use crate::agent::bots::memory::text::mask;
use crate::agent::redact::{is_secret_key, REDACTED};
use crate::flow::nodes::pyjson;
use regex::Regex;
use serde_json::{Map, Value};
use std::sync::LazyLock;

/// The largest body a call may send.
pub const MAX_BODY_BYTES: usize = 16_384;
/// How much of a body the run reads.
const SHOWN_CHARS: usize = 8000;
const CUT: &str = "[cut at 8,000 characters]";
const MAX_DEPTH: usize = 6;
const MAX_ITEMS: usize = 100;
/// Parts of a name that say its value is a secret.
const SECRET_NAMES: [&str; 8] = [
    "token",
    "secret",
    "password",
    "passwd",
    "apikey",
    "api_key",
    "auth",
    "signature",
];

pub const TOO_LARGE: &str = "The body is larger than 16384 bytes.";
const NOT_TEXT: &str = "The body is not UTF-8 text.";
const EMPTY: &str = "(The call sent no body.)";

/// A secret's name and its value, in text that is not JSON or a form.
static NAMED_SECRET: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(concat!(
        r#"(?i)\b([\w-]*(?:token|secret|password|passwd|passphrase|pwd|api[_-]?key|auth|"#,
        r#"authorization|signature)["']?\s*[:=]\s*)"#,
        r#"(?:"(?:[^"\\]|\\.)*"|'[^']*'|(?:(?:Bearer|Basic)\s+)?[^\s,;&}\]]+)"#
    ))
    .ok()
});

fn is_secret(name: &str) -> bool {
    let lowered = name.to_lowercase();
    is_secret_key(name) || SECRET_NAMES.iter().any(|part| lowered.contains(part))
}

fn without_secrets(text: &str) -> String {
    let named = match NAMED_SECRET.as_ref() {
        Some(pattern) => pattern.replace_all(text, format!("${{1}}{}", REDACTED).as_str()),
        None => text.into(),
    };
    mask(&named)
}

/// A value without what is under a secret's name, no deeper and no longer
/// than a run can use.
fn scrubbed(value: Value, depth: usize) -> Value {
    if depth > MAX_DEPTH {
        return "[cut]".into();
    }
    match value {
        Value::Object(fields) => {
            let clean = |(name, value): (String, Value)| {
                let value = if is_secret(&name) {
                    REDACTED.into()
                } else {
                    scrubbed(value, depth + 1)
                };
                (without_secrets(&name), value)
            };
            let fields: Map<String, Value> =
                fields.into_iter().take(MAX_ITEMS).map(clean).collect();
            Value::Object(fields)
        }
        Value::Array(items) => {
            let items = items.into_iter().take(MAX_ITEMS);
            items.map(|item| scrubbed(item, depth + 1)).collect()
        }
        Value::String(text) => without_secrets(&text).into(),
        other => other,
    }
}

fn cut(text: String) -> String {
    match text.char_indices().nth(SHOWN_CHARS) {
        Some((end, _)) => format!("{}\n{}", &text[..end], CUT),
        None => text,
    }
}

/// The body as fields: a form, or JSON as Python reads it, which TradingView
/// writes (`NaN`).
fn laid_out(text: &str, content_type: &str) -> Option<Value> {
    let kind = content_type.split(';').next().unwrap_or_default();
    let kind = kind.trim().to_ascii_lowercase();
    if kind == "application/x-www-form-urlencoded" {
        let fields = url::form_urlencoded::parse(text.as_bytes());
        let fields: Map<String, Value> = fields
            .map(|(name, value)| (name.into_owned(), value.into_owned().into()))
            .collect();
        return Some(Value::Object(fields));
    }
    let is_json =
        kind == "application/json" || kind.ends_with("+json") || text.starts_with(['{', '[']);
    is_json.then(|| pyjson::loads(text).ok()).flatten()
}

/// A call's body as its run reads it; or why it cannot be read.
pub fn read(body: &[u8], content_type: &str) -> Said<String> {
    if body.len() > MAX_BODY_BYTES {
        return Err(TOO_LARGE.into());
    }
    let text = std::str::from_utf8(body).map_err(|_| NOT_TEXT)?.trim();
    if text.is_empty() {
        return Ok(EMPTY.into());
    }
    Ok(cut(match laid_out(text, content_type) {
        Some(value) => format!("{:#}", scrubbed(value, 0)),
        None => without_secrets(text),
    }))
}
