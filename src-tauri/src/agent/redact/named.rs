//! What a text itself calls a secret: `password: ...`, `"api_key": "..."`,
//! `Cookie: ...`, `https://name:password@host` (web `safety/audit.py`:
//! `_ADDRESS_PASSWORD`, `_HEADER_VALUE` and `_hide_named_values`,
//! openalgo#2758). A password has no shape of its own, so its name tells.
//!
//! Only the value goes, unlike in a text that leaves OpenAlgo
//! ([`crate::agent::leaving`]), where the rest of the line goes with it: a
//! note, a tool's answer and an order's record are of use only with the rest
//! in them.
//!
//! Read as people and models write it, which is more than the web reads: with
//! the marks of bold and code around a name or a value, `API key: ...` in two
//! words, "my MPIN is ...", a PIN of four digits, and a separator inside a
//! password.

use super::names::{self, Named};
use super::written::{is_long, written_out, Pattern};
use super::REDACTED;
use regex::{Captures, Regex};
use std::cell::OnceCell;
use std::ops::Range;
use std::sync::LazyLock;

/// A password in an address: `scheme://user:password@host`. To the last `@`,
/// for a password may hold one.
static IN_ADDRESS: Pattern = LazyLock::new(|| Regex::new(r"(://[^/\s:@]*:)([^/\s]+)@").ok());

/// A name and what joins it to its value: `name=`, `name: `, `"name": `,
/// `**Name:** `, `'name' => `.
static NAME: Pattern = LazyLock::new(|| {
    Regex::new(
        r#"(?i)([a-z_][a-z0-9_.\-]{0,63})[\\"'`*~]{0,8}[ \t]*(?:=>|:=|=+|:)[ \t]*(?:[`*~]+[ \t]*)?"#,
    )
    .ok()
});

/// One of these is in every name of a secret.
static HINT: Pattern = LazyLock::new(|| {
    Regex::new(r"(?i)key|token|secret|pass|bearer|credential|auth|cookie|totp|mpin|pwd").ok()
});

/// A value without quotes, a known scheme before it or none.
static BARE: Pattern = LazyLock::new(|| {
    Regex::new(r#"(?i)^(?:(?:basic|bearer|digest|token)[ \t]+)?[^\s"'&,;]+"#).ok()
});

/// A separator with more of the same value after it.
static GOES_ON: Pattern =
    LazyLock::new(|| Regex::new(r#"^["'&,;]([^\s"'&,;{}\[\]()<>][^\s"'&,;]*)"#).ok());

/// What a sentence tells: "my MPIN is 482916".
static TOLD: Pattern = LazyLock::new(|| {
    Regex::new(
        r#"(?i)\b((?:password|passwd|passphrase|passcode|mpin|totp)[*_~`"']*[ \t]+is\b[ \t]*[:=]?[ \t]*[*_~`"']*)(\S{4,})"#,
    )
    .ok()
});

/// `NSE_EQ|INE002A01018`: an instrument's whatever stands beside it.
static EXCHANGE_AND_ID: Pattern =
    LazyLock::new(|| Regex::new(r"^[A-Z][A-Z0-9_]*\|[A-Z0-9_-]+$").ok());

/// A field that holds an instrument's symbol or exchange.
static INSTRUMENT_FIELD: Pattern = LazyLock::new(|| {
    Regex::new(&format!(
        r#"(?i)(?:^|[^a-z0-9_])(?:{INSTRUMENT_NAMES})[\\"']*[ \t]*[=:]"#
    ))
    .ok()
});
const INSTRUMENT_NAMES: &str =
    "trading_?symbol|symbol|exchange(?:_?segment)?|exch(?:_seg)?|segment";
static INSTRUMENT_KEY: Pattern =
    LazyLock::new(|| Regex::new(&format!(r"(?i)^\s*(?:{INSTRUMENT_NAMES})\s*$")).ok());

/// The fewest digits of a PIN.
const PIN_DIGITS: usize = 4;

fn is(pattern: &Pattern, text: &str) -> bool {
    pattern.as_ref().is_some_and(|p| p.is_match(text))
}

/// Whether `key` is a field that holds an instrument's symbol or exchange.
pub(super) fn names_an_instrument(key: &str) -> bool {
    is(&INSTRUMENT_KEY, key)
}

/// Whether the value of a bare `token` is an instrument's: its exchange and
/// id, or its number or symbol `beside` its symbol or exchange.
pub(super) fn is_an_instruments(value: &str, beside: impl FnOnce() -> bool) -> bool {
    is(&EXCHANGE_AND_ID, value) || (names::instruments(value) && beside())
}

/// `text` with the value of every secret it names replaced. Done again it
/// changes nothing.
pub(super) fn hide(text: &str) -> String {
    let mut text = hide_named(&without_address_passwords(text));
    if let Some(told) = TOLD.as_ref() {
        text = told.replace_all(&text, told_masked).into_owned();
    }
    text
}

fn without_address_passwords(text: &str) -> String {
    let Some(pattern) = IN_ADDRESS.as_ref() else {
        return text.to_string();
    };
    let masked = |found: &Captures<'_>| {
        if written_out(Named::Credential, &found[2]) {
            format!("{}{}@", &found[1], REDACTED)
        } else {
            found[0].to_string()
        }
    };
    pattern.replace_all(text, masked).into_owned()
}

/// Only a word with a digit in it: "your password is safe" tells nothing.
fn told_masked(found: &Captures<'_>) -> String {
    let word = &found[2];
    let value = word.trim_end_matches(|c: char| "*_~`\"'.,;:!?)".contains(c));
    if value.chars().count() < PIN_DIGITS || !has_digit(value) {
        return found[0].to_string();
    }
    format!("{}{}{}", &found[1], REDACTED, &word[value.len()..])
}

/// A value that is kept is read again for names, so `$env:APP_KEY = ...` and
/// `url: https://x?api_key=...` are both seen.
fn hide_named(text: &str) -> String {
    let Some(pattern) = NAME.as_ref() else {
        return text.to_string();
    };
    let fields = OnceCell::new();
    let (mut out, mut kept, mut from) = (String::with_capacity(text.len()), 0, 0);
    while let Some(found) = pattern.captures_at(text, from) {
        let (Some(joint), Some(name)) = (found.get(0), found.get(1)) else {
            break;
        };
        from = joint.end();
        let Some(name) = Name::read(text, name.range()) else {
            continue;
        };
        let value = value_at(text, from, name.is_header());
        let beside = || {
            let fields = fields.get_or_init(|| InstrumentFields::of(text));
            fields.beside(joint.start())
        };
        if name.holds_a_secret(&text[value.clone()], beside) {
            out.push_str(&text[kept..value.start]);
            out.push_str(REDACTED);
            (kept, from) = (value.end, value.end);
        }
    }
    out.push_str(&text[kept..]);
    out
}

/// A name that may be a secret's.
struct Name {
    named: Named,
    /// Its last part in lower case: `token` of `X-Auth-Token`.
    last: String,
    /// Nothing but `token`.
    is_bare_token: bool,
    /// `instrument token`, in two words.
    is_after_data: bool,
    /// `API key`, in two words: a heading as often as a name.
    is_in_prose: bool,
}

impl Name {
    fn read(text: &str, at: Range<usize>) -> Option<Name> {
        let name = &text[at.clone()];
        if !is(&HINT, name) {
            return None;
        }
        let last = names::parts(name).pop()?;
        let in_two_words = || {
            // In small letters: NIFTY KEY is no environment variable.
            let before = word_before(&text[..at.start])?.to_lowercase();
            Some(names::kind(&format!("{before} {last}")))
        };
        let is_bare_token = name.eq_ignore_ascii_case("token");
        let is_after_data = is_bare_token && in_two_words() == Some(Named::Data);
        let is_in_prose = name.eq_ignore_ascii_case("key");
        let named = if is_in_prose {
            in_two_words()?
        } else {
            names::kind(name)
        };
        if named == Named::Data {
            return None;
        }
        Some(Name {
            named,
            last,
            is_bare_token,
            is_after_data,
            is_in_prose,
        })
    }

    /// A header's value may hold spaces (`Digest username=...`, `a=1; b=2`).
    fn is_header(&self) -> bool {
        matches!(self.last.as_str(), "authorization" | "cookie")
    }

    fn holds_a_secret(&self, value: &str, beside: impl FnOnce() -> bool) -> bool {
        let is_pin = self.named != Named::Token
            && value.len() >= PIN_DIGITS
            && value.bytes().all(|b| b.is_ascii_digit());
        // A key with its scheme is hidden by its shape: what follows is no part of it.
        let is_hidden =
            value == REDACTED || (self.last == "authorization" && value.starts_with(REDACTED));
        if !(is_long(value) || is_pin)
            || is_hidden
            || is_to_be_filled_in(value)
            || (self.is_in_prose && !has_digit(value))
        {
            return false;
        }
        if self.is_bare_token {
            return !is_an_instruments(value, || self.is_after_data || beside());
        }
        // `feed_token: ABCDEFGH` is no symbol; a count of `tokens` is one's own.
        if self.named == Named::Token && self.last.ends_with("token") {
            return !is(&EXCHANGE_AND_ID, value);
        }
        written_out(self.named, value)
    }
}

fn has_digit(text: &str) -> bool {
    text.contains(|c: char| c.is_ascii_digit())
}

/// What stands for a secret the trader has yet to enter, `your_api_key` as
/// guides write it too.
fn is_to_be_filled_in(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    names::is_stand_in(value) || (lower.starts_with("your") && !has_digit(value))
}

/// The word that stands one space before the end of `text`.
fn word_before(text: &str) -> Option<&str> {
    let text = text.strip_suffix([' ', '\t'])?;
    let start = text
        .rfind(|c: char| !c.is_ascii_alphanumeric())
        .map_or(0, |at| {
            at + text[at..].chars().next().map_or(1, char::len_utf8)
        });
    (start < text.len()).then(|| &text[start..])
}

/// Where the value that starts at `from` stands: in its quotes, or to the end
/// of the line, or to the next space.
fn value_at(text: &str, from: usize, whole_line: bool) -> Range<usize> {
    let rest = &text[from..];
    let escapes = rest.len() - rest.trim_start_matches('\\').len();
    if let Some(quote) = rest[escapes..]
        .chars()
        .next()
        .filter(|c| "\"'".contains(*c))
    {
        let start = from + escapes + 1;
        let inside = text[start..]
            .split([quote, '\r', '\n'])
            .next()
            .unwrap_or_default();
        return start..start + inside.trim_end_matches('\\').len();
    }
    if whole_line {
        let line = rest.split(['\r', '\n']).next().unwrap_or_default();
        return from..from + line.trim_end().len();
    }
    from..from + without_closers(bare(rest)).len()
}

/// The value without quotes `text` starts with. A separator ends it only
/// where something else begins: `P@ss,word1` is one password, `k=a&b=c` is not.
fn bare(text: &str) -> &str {
    let (Some(bare), Some(goes_on)) = (BARE.as_ref(), GOES_ON.as_ref()) else {
        return text;
    };
    let Some(mut end) = bare.find(text).map(|found| found.end()) else {
        return "";
    };
    while let Some(more) = goes_on.captures(&text[end..]) {
        if more[1].contains(['=', ':']) {
            break;
        }
        end += more[0].len();
    }
    &text[..end]
}

/// `value` without the marks around it and the brackets of what it stands in.
fn without_closers(mut value: &str) -> &str {
    loop {
        let kept = value.trim_end_matches(['*', '`', '~', '\\']);
        let closes = [('{', '}'), ('[', ']'), ('(', ')'), ('<', '>')];
        let inside = closes.iter().find_map(|(open, close)| {
            let inside = kept.strip_suffix(*close)?;
            (!kept.contains(*open)).then_some(inside)
        });
        match inside {
            Some(inside) => value = inside,
            None => return kept,
        }
    }
}

/// Where a text's symbol and exchange fields stand, to tell whether a token
/// shares a line or an object with one (the web's `_InstrumentFields`). Read
/// once, so a long text of many tokens is not read for each of them.
struct InstrumentFields {
    fields: Vec<usize>,
    lines: Vec<usize>,
    openings: Vec<usize>,
    closings: Vec<usize>,
}

impl InstrumentFields {
    fn of(text: &str) -> InstrumentFields {
        let places = |sign: char| text.match_indices(sign).map(|(at, _)| at).collect();
        let fields = INSTRUMENT_FIELD.as_ref().map(|p| p.find_iter(text));
        InstrumentFields {
            fields: fields.into_iter().flatten().map(|f| f.start()).collect(),
            lines: places('\n'),
            openings: places('{'),
            closings: places('}'),
        }
    }

    fn beside(&self, at: usize) -> bool {
        let before = |places: &[usize]| {
            let next = places.partition_point(|place| *place < at);
            next.checked_sub(1).map(|last| places[last])
        };
        let after = |places: &[usize]| {
            let next = places.partition_point(|place| *place < at);
            places.get(next).copied()
        };
        let line = before(&self.lines).unwrap_or(0)..after(&self.lines).unwrap_or(usize::MAX);
        let object = before(&self.openings).zip(after(&self.closings));
        self.any_in(line) || object.is_some_and(|(open, close)| self.any_in(open..close))
    }

    fn any_in(&self, place: Range<usize>) -> bool {
        let first = self.fields.partition_point(|field| *field < place.start);
        self.fields
            .get(first)
            .is_some_and(|field| *field < place.end)
    }
}

#[cfg(test)]
pub(in crate::agent) mod tests;
