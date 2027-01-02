//! The words of a message as the two taint boundaries read them
//! (`websearch::taint` for an outgoing search, `mcp::taint` for an external
//! data argument): the web's `_EDGE_PUNCTUATION` comes off each end of a
//! word before it is compared, and a message splits as Python's
//! `str.split()` splits it. One list, so the two boundaries cannot drift
//! apart on what a word is. [`said_by_trader`] says which words are the
//! trader's, and [`answers_a_card`] which messages answer the model's question. Python's `str.isprintable` lives here too, for the chart
//! contract's bounded text and a page's address.

use crate::flow::contract::pyfmt;

mod said;
pub use said::{answers_a_card, said_by_trader};

/// Stripped from a word's ends before it is compared (the web's
/// `_EDGE_PUNCTUATION`).
const EDGE: &[char] = &[
    ' ', '\t', '\n', '\r', '"', '\'', '`', '.', ',', ';', ':', '!', '?', '(', ')', '[', ']', '{',
    '}', '<', '>', '|', '\\', '/', '*', '~', '#',
];

/// A word without its edge punctuation.
pub fn strip_edges(token: &str) -> &str {
    token.trim_matches(|c| EDGE.contains(&c))
}

/// Python's `str.isspace` (what `str.split()` splits on): Unicode white
/// space plus the four information separators.
pub fn is_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

/// `str.split()`: runs of white space, none empty.
pub fn split(text: &str) -> impl Iterator<Item = &str> {
    text.split(is_space).filter(|t| !t.is_empty())
}

/// Python's `str.isprintable` for one character: control, format, private-use
/// and separator characters (other than the space) are not printable.
pub fn printable(c: char) -> bool {
    c == ' ' || pyfmt::is_printable(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_loses_its_edge_punctuation_and_keeps_its_inside() {
        assert_eq!(strip_edges("(\"RELIANCE.NS\"),"), "RELIANCE.NS");
        assert_eq!(strip_edges("#~*|"), "");
        assert_eq!(strip_edges("a-b_c"), "a-b_c");
    }

    /// As Python's own: a tag is a format character.
    #[test]
    fn a_format_or_private_character_is_not_printable() {
        for c in [
            '\u{200D}',
            '\u{E0001}',
            '\u{E0041}',
            '\u{110BD}',
            '\u{F0000}',
            '\n',
        ] {
            assert!(!printable(c), "U+{:04X}", u32::from(c));
        }
        for c in [' ', 'a', '\u{0928}', '\u{20B9}', '\u{1F44D}', '\u{FE0F}'] {
            assert!(printable(c), "U+{:04X}", u32::from(c));
        }
    }

    #[test]
    fn a_message_splits_as_python_splits_it() {
        let split: Vec<&str> = split(" a\u{1c}b\u{a0}c\t\n d ").collect();
        assert_eq!(split, ["a", "b", "c", "d"]);
    }
}
