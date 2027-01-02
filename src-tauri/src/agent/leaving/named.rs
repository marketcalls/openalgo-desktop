//! What a text itself calls a secret: a password has no shape of its own, so
//! its name tells (the web's `utils/logging.py` `SENSITIVE_PATTERNS`, with the
//! names of a trader's own secrets added).
//!
//! **One rule.** After such a name and its sign, everything to the end of the
//! line goes, and where nothing stands there, the next line that says
//! something. No quote is looked for and no escape is counted: every finer
//! rule left a way round it. Too much goes then, which costs little, for the
//! chat in OpenAlgo keeps the whole text.
//!
//! This is the second net: no bot is given a key. So it knows the usual ways
//! to write a secret, and leaves ordinary sentences alone ("Your password is
//! safe", "The token is 26000").

use crate::agent::redact::REDACTED;
use regex::{Captures, Regex, RegexBuilder};
use std::sync::LazyLock;

/// Space, quotes, escapes and the marks of bold and code.
const MARKS: &str = r#"[\s*_~`'"\\]*"#;

const NAMES: &str = concat!(
    "authorization|cookie|api[ _-]?key[ _-]?pepper|api[ _-]?key|app[ _-]?key",
    "|password|passwd|pwd|passphrase|passcode|mpin|totp",
    "|(?:access|auth|feed|request|session)[ _-]?token|enctoken|token[ _-]?id|token",
    "|api[ _-]?session|auth[ _-]?code|(?:secret|private)[ _-]?key|client[ _-]?secret",
    "|secret|pepper"
);
/// What a sentence tells too ("the MPIN is 1234"). Not a token: an
/// instrument's is a number the trader wants to read.
const TYPED: &str = "password|passwd|passphrase|passcode|mpin|totp";
/// The words of a sign-in's own messages.
const TOLD: &str = concat!(
    r"received\s+(?:authorization\s+code|token[ _-]?id)",
    r"|the\s+(?:request\s+token|code)\s+is|oauth\s+callback\s+with\s+code"
);

fn pattern(of: &str) -> Option<Regex> {
    RegexBuilder::new(of).case_insensitive(true).build().ok()
}

/// A name with its sign, in one line.
static NAMED: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(&format!(
        r"(?P<name>{NAMES}){MARKS}[:=]|(?P<typed>{TYPED}){MARKS}\bis\b\s*[:=]?|(?:{TOLD})\s*:?"
    ))
});
/// A value a sentence tells: a word with a digit in it, or one in quotes.
static TELLS: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(r#"^[\s*_~]*(?:["'`\\]|\S*[0-9])"#));
/// An instrument's token: digits, and the value ends with them.
static INSTRUMENT: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(&format!(
        r#"^{MARKS}[0-9]{{1,10}}[*_~`'"\\]*(?:\s|[,;][\s"']|\.?$)"#
    ))
});
/// The fence of a code block with its language word.
static FENCE: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(r"^(?P<fence>\W*?(?:```+|~~~+))[^\w`~]*[\w.+#-]*\s*$"));
/// The marks that close around a name and its sign, and the space after them.
static CLOSES: LazyLock<Option<Regex>> = LazyLock::new(|| pattern(r"^(?:[*_~]+(?:\s+|$)|\s+)"));

static BEARER: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(r#"(\bBearer[ \t]+)((?:\[redacted\]|[^\s'",;}\]]+)(?:[ :][\w.\-]{12,})*)"#)
});
/// The sign-in an address carries: `https://name:password@host`.
static IN_ADDRESS: LazyLock<Option<Regex>> = LazyLock::new(|| pattern(r"://[^/\s@]*:[^/\s]+@"));

fn is(pattern: &LazyLock<Option<Regex>>, text: &str) -> bool {
    pattern.as_ref().is_some_and(|p| p.is_match(text))
}

/// `text` without what it calls a secret.
pub(super) fn without_named(text: &str) -> String {
    let mut text = text.to_string();
    if let Some(sign_in) = IN_ADDRESS.as_ref() {
        let host = format!("://{REDACTED}@");
        text = sign_in.replace_all(&text, host).into_owned();
    }
    text = without_what_names_tell(&text);
    // After the names: of "Bearer token: abc" it takes the word "token:".
    match BEARER.as_ref() {
        Some(bearer) => bearer.replace_all(&text, bearer_masked).into_owned(),
        None => text,
    }
}

fn without_what_names_tell(text: &str) -> String {
    let mut next_too = false;
    let lines = text.split('\n').map(|line| {
        if next_too {
            if let Some(fence) = fence_of(line) {
                return fence.to_string();
            }
            if !says_something(line) {
                return line.to_string();
            }
            next_too = ends_named(line);
            return REDACTED.to_string();
        }
        let Some(at) = secret_from(line) else {
            return line.to_string();
        };
        let (named, rest) = line.split_at(at);
        next_too = ends_named(line);
        format!("{}{}", named, rest_masked(rest))
    });
    lines.collect::<Vec<_>>().join("\n")
}

/// Whether `line` ends with a name and its sign, so the value is below it.
fn ends_named(line: &str) -> bool {
    let Some(named) = NAMED.as_ref() else {
        return false;
    };
    named.find_iter(line).any(|named| {
        let rest = &line[named.end()..];
        fence_of(rest).is_some() || !says_something(rest)
    })
}

/// Where in `line` a secret starts: after its name and its sign.
fn secret_from(line: &str) -> Option<usize> {
    NAMED.as_ref()?.captures_iter(line).find_map(|found| {
        let named = found.get(0)?;
        let rest = &line[named.end()..];
        let tells = if let Some(name) = found.name("name") {
            let token = name.as_str().eq_ignore_ascii_case("token");
            !(token && is(&INSTRUMENT, rest))
        } else {
            // "is" alone tells nothing: "your password is safe".
            found.name("typed").is_none()
                || named.as_str().ends_with([':', '='])
                || is(&TELLS, rest)
                || !says_something(rest)
        };
        tells.then_some(named.end())
    })
}

/// What stands after a name and its sign, masked; the marks that close around
/// the name stay, and so does what says nothing.
fn rest_masked(rest: &str) -> String {
    if let Some(fence) = fence_of(rest) {
        return fence.to_string();
    }
    if rest.trim_matches(is_mark).is_empty() {
        return rest.to_string();
    }
    let closes = CLOSES.as_ref().and_then(|closes| closes.find(rest));
    format!("{}{}", closes.map_or("", |found| found.as_str()), REDACTED)
}

fn is_mark(c: char) -> bool {
    c.is_whitespace() || "*_~`'\"\\".contains(c)
}

fn says_something(text: &str) -> bool {
    text.contains(char::is_alphanumeric)
}

/// The fence of `line` without its language word; none where it is no fence.
fn fence_of(line: &str) -> Option<&str> {
    let found = FENCE.as_ref()?.captures(line)?;
    found.name("fence").map(|fence| fence.as_str())
}

fn bearer_masked(found: &Captures<'_>) -> String {
    // The marks after it stay, so the rest is drawn as before.
    let value = &found[2];
    let marks = &value[value.trim_end_matches(['*', '_', '~', '`']).len()..];
    format!("{}{}{}", &found[1], REDACTED, marks)
}

#[cfg(test)]
mod tests;
