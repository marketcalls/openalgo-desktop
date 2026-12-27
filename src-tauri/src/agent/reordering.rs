//! Characters that make text read differently from what it is (web
//! `services/agent/reordering.py`; Trojan Source, CVE-2021-42574).
//!
//! A trader approves a script or a workflow by reading it. Some characters
//! change the order the text around them reads in; others take no room, so
//! two names that look the same are not, or a line ends where none seems to
//! (the web looks for the first kind only). The saves refuse them, and an
//! approval card shows each one written out.

use super::contract::tool::ToolOutcome;

/// Never seen, whatever stands around it.
fn unseen(c: char) -> bool {
    matches!(c,
        // The order text reads in.
        '\u{202A}'..='\u{202E}' | '\u{200E}' | '\u{200F}' | '\u{061C}'
        // The same, and operators that take no room (U+2060 to U+206F).
        | '\u{2060}'..='\u{206F}'
        // A space that takes none, a byte order mark, line and paragraph
        // ends, and tags, which spell text nobody sees.
        | '\u{200B}' | '\u{FEFF}' | '\u{2028}' | '\u{2029}'
        | '\u{E0000}'..='\u{E007F}')
        || (c.is_control() && !matches!(c, '\n' | '\t'))
}

/// U+200C and U+200D shape the letters of Indian and Arabic scripts, and
/// U+200D joins two emojis; after anything else they are only unseen.
fn joins(before: Option<char>) -> bool {
    matches!(
        before,
        Some(
            '\u{0600}'..='\u{0DFF}'
            | '\u{2600}'..='\u{27BF}'
            | '\u{FE0F}'
            | '\u{1F000}'..='\u{1FAFF}',
        )
    )
}

/// `text`'s characters with where each stands and whether it goes unseen.
fn marked(text: &str) -> impl Iterator<Item = (usize, char, bool)> + '_ {
    let mut before = None;
    text.char_indices().map(move |(at, c)| {
        let joiner = matches!(c, '\u{200C}' | '\u{200D}');
        let hidden = unseen(c) || (joiner && !joins(before));
        before = Some(c);
        (at, c, hidden)
    })
}

/// Where the first such character of `text` is, as `U+202E on line 3`.
pub fn first(text: &str) -> Option<String> {
    let (at, c, _) = marked(text).find(|(_, _, hidden)| *hidden)?;
    let line = text[..at].matches('\n').count() + 1;
    Some(format!("U+{:04X} on line {}", u32::from(c), line))
}

/// `text` with each such character written out as `<U+202E>`.
pub fn visible(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for (_, c, hidden) in marked(text) {
        if hidden {
            out.push_str(&format!("<U+{:04X}>", u32::from(c)));
        } else {
            out.push(c);
        }
    }
    out
}

/// Refuse the argument `field` when `text` holds one (web
/// `tools/base.py:refuse_reordering`).
pub fn refuse(field: &str, text: &str) -> Result<(), ToolOutcome> {
    match first(text) {
        None => Ok(()),
        Some(place) => Err(ToolOutcome::invalid_argument(
            field,
            &format!(
                "it holds an invisible character ({}), so what the trader reads may not be what is saved.",
                place
            ),
            Some("Remove it."),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_is_named_with_its_line_and_all_are_written_out() {
        let text = "a = 1\nb = 2 \u{202E}# hidden \u{2069}\n";
        assert_eq!(first(text).as_deref(), Some("U+202E on line 2"));
        assert_eq!(visible(text), "a = 1\nb = 2 <U+202E># hidden <U+2069>\n");
    }

    /// Each on its own, inside a word, where nothing shows it is there.
    #[test]
    fn every_unseen_character_is_written_out_and_refused() {
        for c in [
            '\u{200E}',
            '\u{200F}',
            '\u{061C}',
            '\u{202A}',
            '\u{202E}',
            '\u{2066}',
            '\u{2069}',
            '\u{200B}',
            '\u{2060}',
            '\u{2064}',
            '\u{FEFF}',
            '\u{2028}',
            '\u{2029}',
            '\u{0085}',
            '\r',
            '\0',
            '\u{000C}',
            '\u{E0001}',
            '\u{E0041}',
            '\u{E007F}',
            '\u{200C}',
            '\u{200D}',
        ] {
            let text = format!("stop{}loss", c);
            let code = format!("U+{:04X}", u32::from(c));
            assert_eq!(first(&text), Some(format!("{} on line 1", code)));
            assert_eq!(visible(&text), format!("stop<{}>loss", code));
            let refused = refuse("source", &text).unwrap_err();
            assert!(refused.text().contains(&code), "{}", refused.text());
        }
    }

    #[test]
    fn ordinary_text_in_any_script_is_left_alone() {
        for text in [
            "\u{0928}\u{093F}\u{092B}\u{094D}\u{091F}\u{0940} buy \u{2192} 24,500 \u{0627}\u{0634}",
            // Hindi, Malayalam and Urdu words that need their joiners.
            "\u{0930}\u{094D}\u{200D}\u{092F} \u{0D28}\u{0D4D}\u{200D} \u{06A9}\u{06CC}\u{200C}\u{06C1}",
            // Two emojis joined into one, as a Telegram message may hold.
            "\u{1F468}\u{200D}\u{1F4BB} \u{2764}\u{FE0F}\u{200D}\u{1F525}",
            "a = 1\n\tb = \"\u{20B9} 5\u{00A0}000\"\n",
        ] {
            assert_eq!(first(text), None, "{}", text);
            assert_eq!(visible(text), text);
            assert!(refuse("source", text).is_ok());
        }
    }
}
