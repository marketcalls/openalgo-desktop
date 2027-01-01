//! The lines of a memory that came from a file (the web's
//! `memory.imported_line` and the second half of its `notes_section`).
//!
//! SECURITY: such a line is the words of whoever wrote the file. Each names
//! the file as its source, where an entry of the bot's own names a chat, and
//! the prompt keeps them apart from the bot's notes under a sentence of their
//! own.

use super::notes::{is_entry, leading_day, FROM_CHAT, NOTICED, SEP};
use super::text::{clean, first_chars};
use chrono::NaiveDate;

/// How the source field of such a line begins.
pub(super) const FROM_FILE: &str = "imported from \"";
/// Characters of the file's name a line repeats.
const LABEL_CHARS: usize = 80;

/// The source field of a line from `label`: one that neither ends its quotes
/// nor begins another field.
fn source(label: &str) -> String {
    let label = clean(label).replace('"', "'").replace('\u{b7}', "-");
    format!("{}{}\"", FROM_FILE, first_chars(&label, LABEL_CHARS))
}

/// An entry's mark and day with the separator after them, and its fields.
fn parts(line: &str) -> Option<(&str, &str)> {
    if !is_entry(line) {
        return None;
    }
    let mark = match line.starts_with("- ~~") {
        true => 4,
        false => 2,
    };
    let (_, after) = leading_day(line.get(mark..)?)?;
    Some(line.split_at(mark + after))
}

/// Whether the line came from a file.
pub fn is_imported(line: &str) -> bool {
    parts(line).is_some_and(|(_, fields)| fields.starts_with(FROM_FILE))
}

/// `line` marked as brought from `label`. An entry keeps its day, its words
/// and its closing fields, and the file is its source in place of a chat; one
/// that was imported before keeps the source it has. Any other line becomes
/// an entry of `today`.
pub fn imported_line(line: &str, label: &str, today: NaiveDate) -> String {
    let source = source(label);
    let Some((head, fields)) = parts(line) else {
        return [format!("- {}", today), source, clean(line)].join(SEP);
    };
    if fields.starts_with(FROM_FILE) {
        return line.to_string();
    }
    let words = match fields.split_once(SEP) {
        Some((first, rest)) if first.starts_with(FROM_CHAT) || first == NOTICED => rest,
        _ => fields,
    };
    format!("{}{}{}{}", head, source, SEP, words)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::bots::memory::notes::fact_of;

    /// Web `test_agent_transfer.py`, the lines of a memory.
    #[test]
    fn a_line_names_the_file_it_came_from() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 31).unwrap();
        for (line, marked, fact) in [
            (
                "- 2026-12-07 \u{b7} from chat \"Morning\" \u{b7} Trades NIFTY \u{b7} until 2027-01-31",
                "- 2026-12-07 \u{b7} imported from \"Desk\" \u{b7} Trades NIFTY \u{b7} until 2027-01-31",
                "Trades NIFTY",
            ),
            (
                "- 2026-12-07 \u{b7} noticed \u{b7} Trades NIFTY",
                "- 2026-12-07 \u{b7} imported from \"Desk\" \u{b7} Trades NIFTY",
                "Trades NIFTY",
            ),
            (
                "- 2026-12-07 \u{b7} imported from \"Old\" \u{b7} Trades NIFTY",
                "- 2026-12-07 \u{b7} imported from \"Old\" \u{b7} Trades NIFTY",
                "Trades NIFTY",
            ),
            (
                "- ~~2026-12-07 \u{b7} Risk is 1 percent~~ \u{b7} superseded 2026-12-09",
                "- ~~2026-12-07 \u{b7} imported from \"Desk\" \u{b7} Risk is 1 percent~~ \u{b7} superseded 2026-12-09",
                "Risk is 1 percent",
            ),
            (
                "Never sells options naked",
                "- 2026-12-31 \u{b7} imported from \"Desk\" \u{b7} Never sells options naked",
                "Never sells options naked",
            ),
        ] {
            let made = imported_line(line, "Desk", today);
            assert_eq!(made, marked);
            assert!(is_imported(&made));
            assert_eq!(fact_of(&made), fact);
        }
        assert!(!is_imported("- 2026-12-07 \u{b7} Trades NIFTY"));
        assert!(!is_imported("imported from \"Desk\""));
    }

    #[test]
    fn a_files_name_ends_neither_its_quotes_nor_its_field() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 31).unwrap();
        assert_eq!(
            imported_line("x", "a\" \u{b7} b\nc", today),
            "- 2026-12-31 \u{b7} imported from \"a' - b c\" \u{b7} x"
        );
    }
}
