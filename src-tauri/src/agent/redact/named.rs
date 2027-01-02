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

/// A token's value without quotes, a known scheme before it or none.
static BARE: Pattern = LazyLock::new(|| {
    Regex::new(r#"(?i)^(?:(?:basic|bearer|digest|token)[ \t]+)?[^\s"'&,;]+"#).ok()
});

/// A scheme and where the value after it begins.
static AFTER_SCHEME: Pattern =
    LazyLock::new(|| Regex::new(r"(?i)^(?:basic|bearer|digest|token)[ \t]+\S").ok());

/// The next field of an address (`user=`) or of an object (`user":`).
static NEXT_FIELD: Pattern = LazyLock::new(|| {
    Regex::new(r#"(?i)^[a-z_][a-z0-9_.\-]{0,63}(?:[\\"']*=|[\\"']+[ \t]*:)"#).ok()
});

/// What a sentence tells: "my MPIN is 482916".
static TOLD: Pattern = LazyLock::new(|| {
    Regex::new(
        r#"(?i)((?:\b|\\[nrt])(?:password|passwd|passphrase|passcode|mpin|totp)[*_~`"']*[ \t]+is\b[ \t]*[:=]?[ \t]*[*_~`"']*)(\S{4,})"#,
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
        let value = value_at(text, from, &name);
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
    /// The name that stands `at`. After the `\` of a line break that is
    /// written out (`\nmpin=...`) its first letter may be the break's: then
    /// the surer of the two readings counts.
    fn read(text: &str, at: Range<usize>) -> Option<Name> {
        let without_break = after_break(text, &at).and_then(|at| Name::called(text, at));
        let whole = Name::called(text, at);
        let sureness = |name: &Option<Name>| name.as_ref().map(|name| name.named);
        if sureness(&without_break) > sureness(&whole) {
            without_break
        } else {
            whole
        }
    }

    fn called(text: &str, at: Range<usize>) -> Option<Name> {
        let name = &text[at.clone()];
        if !is(&HINT, name) {
            return None;
        }
        let last = names::parts(name).pop()?;
        let in_two_words = || {
            // In small letters: NIFTY KEY is no environment variable.
            let before = word_before(&text[..at.start])?;
            let kind = |word: Range<usize>| {
                let before = text[word].to_lowercase();
                names::kind(&format!("{before} {last}"))
            };
            let without_break = after_break(text, &before).map_or(Named::Data, kind);
            Some(kind(before).max(without_break))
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
        // A key with its scheme is hidden by its shape: what follows after a
        // space is no part of it.
        let after_hidden = value.strip_prefix(REDACTED);
        let is_hidden = after_hidden.is_some_and(|more| {
            more.is_empty() || (self.last == "authorization" && more.starts_with([' ', '\t']))
        });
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

/// The word `at` without its first letter, where that one is a line break's
/// that is written out: `\n`.
fn after_break(text: &str, at: &Range<usize>) -> Option<Range<usize>> {
    let is_break =
        text[..at.start].ends_with('\\') && text[at.clone()].starts_with(['n', 'r', 't']);
    is_break.then(|| at.start + 1..at.end)
}

/// Where the word is that stands one space before the end of `text`.
fn word_before(text: &str) -> Option<Range<usize>> {
    let text = text.strip_suffix([' ', '\t'])?;
    let word = text.trim_end_matches(|c: char| c.is_ascii_alphanumeric());
    (word.len() < text.len()).then_some(word.len()..text.len())
}

/// Where the value that starts at `from` stands: in its quotes, to the end of
/// the line for a header, or to where a value of this kind ends.
fn value_at(text: &str, from: usize, name: &Name) -> Range<usize> {
    let rest = &text[from..];
    let escapes = rest.len() - rest.trim_start_matches('\\').len();
    if let Some(quote) = rest[escapes..]
        .chars()
        .next()
        .filter(|c| "\"'".contains(*c))
    {
        let start = from + escapes + 1;
        return start..start + quoted(&text[start..], quote, escapes);
    }
    if name.is_header() {
        let line = rest.split(['\r', '\n']).next().unwrap_or_default();
        return from..from + line.trim_end().len();
    }
    let value = if name.named == Named::Token {
        let bare = BARE.as_ref().and_then(|p| p.find(rest));
        bare.map_or("", |found| found.as_str())
    } else {
        &rest[..typed(rest)]
    };
    from..from + without_closers(value).len()
}

/// How long the value is whose opening `quote` stood before `text`, after
/// `escapes` backslashes: none in plain text, one in JSON inside a string,
/// three inside another. The quote that closes it is written like that one; a
/// quote of the value's own has more before it, or is doubled. Unclosed, as in
/// a piece of a longer text, it ends with its line.
fn quoted(text: &str, quote: char, escapes: usize) -> usize {
    let mut from = 0;
    while let Some(found) = text[from..].find([quote, '\r', '\n']) {
        let at = from + found;
        if !text[at..].starts_with(quote) {
            return at;
        }
        let before = at - text[..at].trim_end_matches('\\').len();
        let closes = before < escapes || before % (2 * (escapes + 1)) == escapes;
        let is_doubled = escapes == 0 && text[at + 1..].starts_with(quote);
        if closes && !is_doubled {
            return at - before.min(escapes);
        }
        from = at + 1 + usize::from(closes && is_doubled);
    }
    text.len()
}

/// How long the value is that `text` starts with, as a person types one:
/// `P@ss,word1` is one password, and `k=a&b=c` is not one value. A separator
/// ends it only where nothing more stands after it, or the next field.
fn typed(text: &str) -> usize {
    let separates = |c: char| "&,;\"'".contains(c);
    let parts = |c: char| separates(c) || "{}[]()<>".contains(c);
    let scheme = AFTER_SCHEME.as_ref().and_then(|p| p.find(text));
    let mut from = scheme.map_or(0, |found| found.end());
    while let Some(found) = text[from..].find(|c: char| c.is_whitespace() || separates(c)) {
        let at = from + found;
        let after = text[at..].trim_start_matches(separates);
        if after.len() == text.len() - at {
            return at;
        }
        // A quote with a bracket or a separator after it closes what the value
        // stands in.
        let is_quote = text[at..].starts_with(['"', '\'']);
        let closes = is_quote && text[at + 1..].starts_with(parts);
        let more = after.trim_start_matches(parts);
        let ends = more.is_empty() || more.starts_with(char::is_whitespace);
        if closes || ends || is(&NEXT_FIELD, more) {
            return at;
        }
        from = text.len() - more.len();
    }
    text.len()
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
