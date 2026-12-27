//! Characters that change the order text is read in (web
//! `services/agent/reordering.py`; Trojan Source, CVE-2021-42574).
//!
//! A trader approves a script or a workflow by reading it, and one of these
//! invisible characters makes the text they read differ from the text that
//! is saved. The saves refuse them, and an approval card shows each one
//! written out.

use super::contract::tool::ToolOutcome;

fn reorders(c: char) -> bool {
    matches!(c,
        '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200E}' | '\u{200F}' | '\u{061C}')
}

/// Where the first such character of `text` is, as `U+202E on line 3`.
pub fn first(text: &str) -> Option<String> {
    let (at, c) = text.char_indices().find(|(_, c)| reorders(*c))?;
    let line = text[..at].matches('\n').count() + 1;
    Some(format!("U+{:04X} on line {}", u32::from(c), line))
}

/// `text` with each such character written out as `<U+202E>`.
pub fn visible(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if reorders(c) {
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
                "it holds an invisible character that reorders how text reads ({}), so what the trader reads may not be what is saved.",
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
        for c in ['\u{200E}', '\u{200F}', '\u{061C}', '\u{2066}', '\u{202A}'] {
            assert!(first(&c.to_string()).is_some(), "{:?}", c);
        }
    }

    #[test]
    fn ordinary_text_in_any_script_is_left_alone() {
        let text =
            "\u{0928}\u{093F}\u{092B}\u{094D}\u{091F}\u{0940} buy \u{2192} 24,500 \u{0627}\u{0634}";
        assert_eq!(first(text), None);
        assert_eq!(visible(text), text);
        assert!(refuse("source", text).is_ok());
    }
}
