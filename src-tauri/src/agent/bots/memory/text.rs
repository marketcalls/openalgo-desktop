//! The text a memory and a learned skill are made of: secrets masked, one
//! line kept one line, and a phrase found as whole words.

use crate::agent::redact::redact_secrets;
use crate::agent::tools::service::py_repr;
use regex::{Regex, RegexBuilder};
use serde_json::Value;
use std::ops::Range;

/// Python's white space: Rust's, and the four separators below a space.
fn is_space(c: char) -> bool {
    c.is_whitespace() || ('\x1c'..='\x1f').contains(&c)
}

/// The words of `text` with one space between them.
pub fn one_spaced(text: &str) -> String {
    let words: Vec<&str> = text.split(is_space).filter(|w| !w.is_empty()).collect();
    words.join(" ")
}

/// `text` with every key in it replaced. Line by line, so a mask never
/// joins two lines. Masking a masked text changes nothing.
pub fn mask(text: &str) -> String {
    let lines: Vec<String> = text.split('\n').map(redact_secrets).collect();
    lines.join("\n")
}

/// One line, keys masked.
pub fn clean(text: &str) -> String {
    mask(&one_spaced(text))
}

/// The lines of `text`, split at `\n` alone, each without white space at its
/// end.
///
/// SECURITY: a note is one line. Every other break a reader may take for the
/// end of a line (`\r`, a form feed, a Unicode line separator) is made a
/// space, or what stands after it would read as a note of the bot's own.
pub fn lines(text: &str) -> Vec<String> {
    let breaks = [
        '\r', '\x0b', '\x0c', '\x1c', '\x1d', '\x1e', '\u{85}', '\u{2028}', '\u{2029}',
    ];
    text.split('\n')
        .map(|line| {
            line.replace(breaks, " ")
                .trim_end_matches(is_space)
                .to_string()
        })
        .collect()
}

/// [`lines`] without the empty ones.
pub fn filled_lines(text: &str) -> Vec<String> {
    let mut all = lines(text);
    all.retain(|line| !line.chars().all(is_space));
    all
}

/// `text` as the web's sentences quote it (Python's `repr`).
pub fn quoted(text: &str) -> String {
    py_repr(&Value::String(text.to_string()))
}

/// The first `n` characters.
pub fn first_chars(text: &str, n: usize) -> &str {
    text.char_indices()
        .nth(n)
        .map_or(text, |(at, _)| &text[..at])
}

/// How a result's `<tool_result>` block writes what would end an attribute
/// (`prompts::untrusted::escape_attribute`).
const ENTITIES: [(&str, char); 5] = [
    ("&amp;", '&'),
    ("&lt;", '<'),
    ("&gt;", '>'),
    ("&quot;", '"'),
    ("&#39;", '\''),
];

/// `text` with every escape of a JSON text, and of a block's attributes,
/// read once; none when it has none. No JSON is parsed, so it does not matter
/// what stands around it or where it was cut: an escape that is not whole
/// stays as it is.
pub fn unescaped(text: &str) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let (mut rest, mut changed) = (text, false);
    while let Some(at) = rest.find(['\\', '&']) {
        let (before, from) = rest.split_at(at);
        out.push_str(before);
        let found = escape(from);
        changed |= found.is_some();
        match found {
            Some((c, length)) => {
                out.push(c);
                rest = &from[length..];
            }
            None => {
                // Either mark is one byte.
                out.push_str(&from[..1]);
                rest = &from[1..];
            }
        }
    }
    out.push_str(rest);
    changed.then_some(out)
}

/// The character the escape at the start of `text` stands for, and the
/// bytes it takes.
fn escape(text: &str) -> Option<(char, usize)> {
    let Some(name) = text.strip_prefix('\\') else {
        let (entity, c) = ENTITIES.iter().find(|(e, _)| text.starts_with(e))?;
        return Some((*c, entity.len()));
    };
    let c = match name.chars().next()? {
        'n' => '\n',
        'r' => '\r',
        't' => '\t',
        'b' => '\u{8}',
        'f' => '\u{c}',
        c @ ('/' | '"' | '\\') => c,
        'u' => return code_units(text),
        _ => return None,
    };
    Some((c, 2))
}

/// The character of a `\uXXXX`, or of two that are one (a surrogate pair).
fn code_units(text: &str) -> Option<(char, usize)> {
    let unit = |at: usize| {
        let digits = text.get(at..at + 6)?.strip_prefix("\\u")?;
        let hex = digits.chars().all(|c| c.is_ascii_hexdigit());
        u16::from_str_radix(digits, 16).ok().filter(|_| hex)
    };
    let units = std::iter::once(unit(0)?).chain(unit(6));
    let c = char::decode_utf16(units).next()?.ok()?;
    Some((c, 6 * c.len_utf16()))
}

/// A phrase as whole words, ignoring case and how wide the gaps between them
/// are.
pub struct Phrase(Regex);

impl Phrase {
    /// None when `words` has no word, or is too long to look for.
    pub fn new(words: &str) -> Option<Phrase> {
        let words: Vec<String> = words
            .split(is_space)
            .filter(|w| !w.is_empty())
            .map(regex::escape)
            .collect();
        if words.is_empty() {
            return None;
        }
        RegexBuilder::new(&words.join(r"[\s\x1c-\x1f]+"))
            .case_insensitive(true)
            .build()
            .ok()
            .map(Phrase)
    }

    /// Where the phrase first stands as words of its own.
    pub fn find(&self, text: &str) -> Option<Range<usize>> {
        self.find_from(text, 0)
    }

    /// Every place the phrase stands as words of its own.
    pub fn find_all(&self, text: &str) -> Vec<Range<usize>> {
        let first = self.find(text);
        std::iter::successors(first, |last| self.find_from(text, last.end)).collect()
    }

    fn find_from(&self, text: &str, mut from: usize) -> Option<Range<usize>> {
        let word = |c: char| c.is_alphanumeric() || c == '_';
        while let Some(found) = self.0.find_at(text, from) {
            let before = text[..found.start()].chars().next_back();
            let after = text[found.end()..].chars().next();
            if !before.is_some_and(word) && !after.is_some_and(word) {
                return Some(found.range());
            }
            from = found.start()
                + text[found.start()..]
                    .chars()
                    .next()
                    .map_or(1, char::len_utf8);
        }
        None
    }

    /// Whether the phrase is all of `text`.
    pub fn is_all_of(&self, text: &str) -> bool {
        self.find(text).is_some_and(|at| at == (0..text.len()))
    }
}
