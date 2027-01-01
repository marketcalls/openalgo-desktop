//! What a text itself calls a secret: a password has no shape of its own, so
//! its name tells (the web's `utils/logging.py` `SENSITIVE_PATTERNS`, with the
//! names of a trader's own secrets added).
//!
//! This is the second net: no bot is given a key. So it reads the ways a
//! secret is usually written and leaves ordinary sentences alone
//! ("Your password is safe", "The token is 26000").

use crate::agent::redact::REDACTED;
use regex::{Captures, Regex, RegexBuilder};
use std::sync::LazyLock;

/// A value in quotes, up to the quote that closes it: as JSON inside JSON
/// writes them, then each kind, then one that is never closed, up to the end
/// of its line.
const QUOTED: &str = concat!(
    r#"\\["'].*?\\["']"#,
    r#"|"(?:[^"\\\n]|\\.)*"|'(?:[^'\\\n]|\\.)*'|`[^`\n]*`"#,
    r#"|\\?["'`][^\n]*"#
);
/// A character of a value without quotes.
const PLAIN: &str = r#"[^\s'",;}\]]"#;
/// What may stand between a name and its sign, and between the sign and the
/// value: quotes, marks of bold or code.
const AFTER_NAME: &str = r#"[\s*_~`'"\\]*"#;
const BEFORE_VALUE: &str = r"[\s*_~]*";
/// The same on one line.
const AFTER_HEADER: &str = r#"[ \t*_~`'"\\]*"#;
const MARKS: &str = r"[ \t*_~]*";

const HEADERS: &str = r"(?:proxy[ _-]?)?authorization|(?:set[ _-]?)?cookie";
const NAMES: &str = concat!(
    "api[ _-]?key[ _-]?pepper|api[ _-]?key|app[ _-]?key|password|passwd|pwd|passphrase",
    "|passcode|mpin|totp|access[ _-]?token|enctoken|token[ _-]?id|token|api[ _-]?session",
    "|auth[ _-]?code|secret[ _-]?key|private[ _-]?key|client[ _-]?secret|secret|pepper"
);
/// What a sentence tells ("the MPIN is 1234"). Not a token: an instrument's is
/// a number the trader wants to read.
const TYPED: &str = "password|passwd|passphrase|passcode|mpin|totp";
/// The words of a sign-in's own messages.
const TOLD: &str = concat!(
    r"received\s+(?:authorization\s+code|token[ _-]?id)",
    r"|the\s+(?:request\s+token|code)\s+is|oauth\s+callback\s+with\s+code"
);

/// Each way a secret is named. Every match has two groups: what stands before
/// the value, and the value.
static NAMED: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    let value = format!(r"\[redacted\]|{QUOTED}|{PLAIN}+");
    // A header in quotes ends with them, any other with its line: its value
    // holds spaces, commas and semicolons.
    let in_quotes =
        ['"', '\'', '`'].map(|q| format!(r"({q}(?:{HEADERS}){MARKS}[:=]{MARKS})([^{q}\n]+)"));
    let header = format!(
        r"{}|((?:{HEADERS}){AFTER_HEADER}[:=]{MARKS})(\[redacted\]|{QUOTED}|[^\n]+)",
        in_quotes.join("|")
    );
    [
        header,
        format!(r"(\bBearer\s+)((?:\[redacted\]|{PLAIN}+)(?:[ :][\w.\-]{{12,}})*)"),
        format!(r"((?:{TOLD})\s*:?{BEFORE_VALUE})({value})"),
        format!(r"((?:{TYPED}){AFTER_NAME}\bis\b[\s:*_~]*)({QUOTED}|{PLAIN}*[0-9]{PLAIN}*)"),
        format!(r"((?:{NAMES}){AFTER_NAME}[:=]{BEFORE_VALUE})({value})"),
    ]
    .iter()
    .filter_map(|p| RegexBuilder::new(p).case_insensitive(true).build().ok())
    .collect()
});

/// The sign-in an address carries: `https://name:password@host`.
static IN_ADDRESS: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"://[^/\s@]*:[^/\s]+@").ok());

/// `text` without what it calls a secret.
pub(super) fn without_named(text: &str) -> String {
    let mut text = match IN_ADDRESS.as_ref() {
        Some(sign_in) => sign_in
            .replace_all(text, format!("://{REDACTED}@"))
            .into_owned(),
        None => text.to_string(),
    };
    for pattern in NAMED.iter() {
        text = pattern.replace_all(&text, masked).into_owned();
    }
    text
}

fn masked(found: &Captures<'_>) -> String {
    let mut groups = found.iter().skip(1).flatten().map(|group| group.as_str());
    let before = groups.next().unwrap_or_default();
    let (open, close) = around(groups.next().unwrap_or_default());
    format!("{before}{open}{REDACTED}{close}")
}

/// The quotes around a value, or the marks after it: they stay, so the rest
/// of the text is drawn as before.
fn around(value: &str) -> (&str, &str) {
    for quote in ["\\\"", "\\'", "\"", "'", "`"] {
        if let Some(rest) = value.strip_prefix(quote) {
            let close = if rest.ends_with(quote) { quote } else { "" };
            return (quote, close);
        }
    }
    let plain = value.trim_end_matches(['*', '_', '~', '`']);
    ("", &value[plain.len()..])
}

#[cfg(test)]
mod tests;
