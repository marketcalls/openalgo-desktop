//! Whether a value under a credential's name is one in full, not a
//! `{{placeholder}}` for one: shared by what hides secrets
//! ([`super::named`]) and by what keeps them out of a saved workflow
//! (`tools/flow_gen/secrets.rs`).

use super::names::{self, Named};
use regex::{Captures, Regex};
use std::borrow::Cow;
use std::sync::LazyLock;

pub(in crate::agent) type Pattern = LazyLock<Option<Regex>>;

/// Stands for a whole placeholder in text being searched.
pub(in crate::agent) const FILLED_IN: char = '\u{FFFC}';

/// A complete placeholder: a name between doubled braces. Flow looks up
/// anything written there, but only a name says that nothing else is.
pub(in crate::agent) static PLACEHOLDER: Pattern =
    LazyLock::new(|| Regex::new(r"\{\{[\w .\-\[\]]+\}\}").ok());

/// The words before the value of an `Authorization`.
static SCHEME: Pattern =
    LazyLock::new(|| Regex::new(r"(?i)^(?:\s*(?:basic|bearer|digest|token)\b[\s:]*)+").ok());

/// `text` with each match of `pattern` replaced.
pub(in crate::agent) fn replaced<'t>(
    pattern: &Pattern,
    text: &'t str,
    with: impl Fn(&Captures<'_>) -> String,
) -> Cow<'t, str> {
    match pattern.as_ref() {
        Some(p) => p.replace_all(text, |c: &Captures<'_>| with(c)),
        None => Cow::Borrowed(text),
    }
}

pub(in crate::agent) fn is_long(value: &str) -> bool {
    value.chars().count() >= names::SHORTEST
}

/// Letters and spaces only, such as `failed` or `not found`.
pub(in crate::agent) fn is_plain_words(value: &str) -> bool {
    value
        .chars()
        .all(|c| c.is_ascii_alphabetic() || c.is_whitespace())
}

/// Whether `value` under a name of this kind is a credential in full, not a
/// placeholder for one.
pub(in crate::agent) fn written_out(named: Named, value: &str) -> bool {
    let value = replaced(&PLACEHOLDER, value, |_| FILLED_IN.to_string());
    let value = after_scheme(&value).trim();
    if value.contains(FILLED_IN) {
        beside_a_placeholder(named, value)
    } else {
        named.is_credential(value)
    }
}

/// `value` without the scheme it opens with: a known one, or any one word
/// before a placeholder (`ApiKey {{key}}`).
fn after_scheme(value: &str) -> &str {
    if let Some(scheme) = SCHEME.as_ref().and_then(|p| p.find(value)) {
        return &value[scheme.end()..];
    }
    match value.trim_start().split_once(char::is_whitespace) {
        Some((word, rest)) if is_plain_words(word) && rest.trim_start().starts_with(FILLED_IN) => {
            rest
        }
        _ => value,
    }
}

/// Whether what is written beside a placeholder is a credential: each piece
/// on its own, a cookie's by its value (`theme=dark; session={{session}}`).
fn beside_a_placeholder(named: Named, value: &str) -> bool {
    let between = |c: char| c == FILLED_IN || c.is_whitespace() || matches!(c, ';' | ',' | '&');
    value
        .split(between)
        .any(|piece| match piece.split_once('=') {
            Some((_, value)) if value != "=" => {
                is_long(value) && !is_plain_words(value) && named.is_credential(value)
            }
            _ => is_long(piece) && named.is_credential(piece),
        })
}
