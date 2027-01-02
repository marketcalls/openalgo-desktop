//! Characters that make text read differently from what it is (web
//! `services/agent/reordering.py`; Trojan Source, CVE-2021-42574).
//!
//! A trader approves a script or a workflow by reading it. Some characters
//! change the order the text around them reads in; others take no room, so
//! two names that look the same are not, or a line ends where none seems to
//! (the web looks for the first kind only).
//!
//! This is the one list of them. The saves refuse them and an approval card
//! shows each one written out ([`refuse`], [`visible`]); where a text only has
//! to read as it looks, they are taken out ([`seen`]): the card of a question
//! and what counts as the trader's words
//! ([`super::words::said_by_trader`]).
//!
//! Taken out although a font could show something: the tags of the flags of
//! England, Scotland and Wales, which then read as a black flag (tags are
//! what a hidden text is written in), and the selectors of letter forms
//! other than an emoji's.

use super::contract::tool::ToolOutcome;
use super::words::is_space;

/// Never seen, whatever stands around it: what Unicode calls default
/// ignorable (`Default_Ignorable_Code_Point`, Unicode 16), which takes in the
/// reading order's marks, zero-width spaces, fillers and tags; with line and
/// paragraph ends, annotation marks, control characters and the empty Braille
/// pattern. The four that have a use beside certain letters and emojis are in
/// [`has_a_use`].
fn unseen(c: char) -> bool {
    matches!(c,
        '\u{00AD}' | '\u{034F}' | '\u{061C}' | '\u{115F}' | '\u{1160}'
        | '\u{17B4}' | '\u{17B5}' | '\u{180B}'..='\u{180F}'
        | '\u{200B}' | '\u{200E}' | '\u{200F}' | '\u{2028}'..='\u{202E}'
        | '\u{2060}'..='\u{206F}' | '\u{2800}' | '\u{3164}' | '\u{FE00}'..='\u{FE0D}'
        | '\u{FEFF}' | '\u{FFA0}' | '\u{FFF0}'..='\u{FFFB}'
        | '\u{1BCA0}'..='\u{1BCA3}' | '\u{1D173}'..='\u{1D17A}'
        | '\u{E0000}'..='\u{E0FFF}')
        || (c.is_control() && !matches!(c, '\n' | '\t'))
}

/// The four that are seen by what they do to the characters beside them.
fn is_joiner_or_selector(c: char) -> bool {
    matches!(c, '\u{200C}' | '\u{200D}' | '\u{FE0E}' | '\u{FE0F}')
}

/// Whether `c` can stand in a text without being seen: for a text in which
/// no joiner and no selector belongs, such as a web address.
pub fn can_hide(c: char) -> bool {
    unseen(c) || is_joiner_or_selector(c)
}

/// A sign or an emoji that is drawn as a picture.
fn is_picture(c: char) -> bool {
    matches!(c,
        '\u{00A9}' | '\u{00AE}' | '\u{203C}' | '\u{2049}' | '\u{2122}' | '\u{2139}'
        | '\u{2190}'..='\u{21FF}' | '\u{2300}'..='\u{23FF}' | '\u{24C2}'
        | '\u{25A0}'..='\u{27BF}' | '\u{2900}'..='\u{297F}' | '\u{2B00}'..='\u{2BFF}'
        | '\u{3030}' | '\u{303D}' | '\u{3297}' | '\u{3299}' | '\u{1F000}'..='\u{1FAFF}')
}

/// The sign that takes the vowel off a letter of an Indian script (virama,
/// halant, al-lakuna).
fn is_virama(c: char) -> bool {
    matches!(
        c,
        '\u{094D}'
            | '\u{09CD}'
            | '\u{0A4D}'
            | '\u{0ACD}'
            | '\u{0B4D}'
            | '\u{0BCD}'
            | '\u{0C4D}'
            | '\u{0CCD}'
            | '\u{0D4D}'
            | '\u{0DCA}'
    )
}

/// Whether a joiner (U+200C, U+200D) changes how the letters beside it are
/// written. Hindi, Marathi, Bengali, Malayalam, Sinhala and the other Indian
/// scripts need it beside a virama (a half letter, a chillu, the eyelash ra)
/// and nowhere else; the joined scripts (Urdu, Persian, Arabic) need it after
/// any letter. Elsewhere in a word it changes nothing and is not seen.
fn shapes_letters(before: Option<char>, after: Option<char>) -> bool {
    let after_joined = matches!(before, Some('\u{0600}'..='\u{08FF}'));
    let after_indian = matches!(before, Some('\u{0900}'..='\u{0DFF}'));
    after_joined || before.is_some_and(is_virama) || (after_indian && after.is_some_and(is_virama))
}

/// Whether a joiner or an emoji's selector (U+FE0E, U+FE0F) does its work
/// where it stands. U+200D also makes one emoji of two; a selector says how
/// an emoji is drawn, or the digit of a keycap.
fn has_a_use(before: Option<char>, c: char, after: Option<char>) -> bool {
    let after_picture = before.is_some_and(is_picture);
    if matches!(c, '\u{FE0E}' | '\u{FE0F}') {
        let digit = matches!(before, Some('0'..='9' | '#' | '*'));
        return after_picture || (digit && after == Some('\u{20E3}'));
    }
    let joins_two = (after_picture || before == Some('\u{FE0F}')) && after.is_some_and(is_picture);
    shapes_letters(before, after) || (c == '\u{200D}' && joins_two)
}

/// `text`'s characters with where each stands and whether it goes unseen. One
/// that leans on an unseen character has nothing to work on, so it is unseen
/// too.
fn marked(text: &str) -> impl Iterator<Item = (usize, char, bool)> + '_ {
    let mut before = None;
    text.char_indices().map(move |(at, c)| {
        let hidden = if is_joiner_or_selector(c) {
            let after = text[at + c.len_utf8()..].chars().next();
            !has_a_use(before, c, after)
        } else {
            unseen(c)
        };
        before = (!hidden).then_some(c);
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

/// An unseen character that parts the words beside it: a line end other than
/// `\n`, a separator, an empty letter with a width of its own.
fn parts_words(c: char) -> bool {
    is_space(c) || matches!(c, '\u{2800}' | '\u{3164}' | '\u{FFA0}')
}

/// `text` as it looks: each such character taken out, with a space where it
/// parted two words. Line breaks stay.
pub fn seen(text: &str) -> String {
    let text = text.replace("\r\n", "\n");
    let mut out = String::with_capacity(text.len());
    for (_, c, hidden) in marked(&text) {
        if !hidden {
            out.push(c);
        } else if parts_words(c) {
            out.push(' ');
        }
    }
    out
}

/// What two texts must differ in to look different: [`seen`] without the
/// joiners and selectors that stay in it.
pub fn look(text: &str) -> String {
    let mut text = seen(text);
    text.retain(|c| !is_joiner_or_selector(c));
    text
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

/// What the tests of a text that a trader approves give it.
#[cfg(test)]
pub mod samples {
    /// One of each kind of character that nobody sees (the tests below have
    /// the whole list): a mark that turns text around, a
    /// zero-width space, a line end that shows none, a tag, a selector of letter
    /// forms, a second one after an emoji, the joiner of graphemes, the empty
    /// letters of Korean, the empty Braille pattern, and a joiner with no work.
    pub const UNSEEN: [(&str, &str); 14] = [
        ("\u{202E}", "U+202E"),
        ("\u{200B}", "U+200B"),
        ("\u{2028}", "U+2028"),
        ("\u{E0041}", "U+E0041"),
        ("\u{E0100}", "U+E0100"),
        ("\u{E01EF}", "U+E01EF"),
        ("\u{26A0}\u{FE0F}\u{FE0F}", "U+FE0F"),
        ("\u{34F}", "U+034F"),
        ("\u{115F}", "U+115F"),
        ("\u{1160}", "U+1160"),
        ("\u{3164}", "U+3164"),
        ("\u{FFA0}", "U+FFA0"),
        ("\u{2800}", "U+2800"),
        ("\u{200D}", "U+200D"),
    ];

    /// Hindi, Malayalam and Urdu with the joiners they need, and emojis.
    pub const READS_AS_IT_LOOKS: [&str; 4] = [
        "\u{0930}\u{094D}\u{200D}\u{092F} \u{0928}\u{093F}\u{092B}\u{094D}\u{091F}\u{0940}",
        "\u{0D28}\u{0D4D}\u{200D} \u{0D35}\u{0D3E}\u{0D19}\u{0D4D}\u{0D19}\u{0D41}\u{0D15}",
        "\u{06A9}\u{06CC}\u{200C}\u{06C1} \u{062E}\u{0631}\u{06CC}\u{062F}\u{06CC}\u{06BA}",
        "\u{26A0}\u{FE0F} buy 1\u{FE0F}\u{20E3} \u{1F468}\u{200D}\u{1F4BB}",
    ];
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
            '\u{00AD}',
            '\u{034F}',
            '\u{115F}',
            '\u{1160}',
            '\u{17B4}',
            '\u{180B}',
            '\u{180E}',
            '\u{3164}',
            '\u{FE00}',
            '\u{FE0E}',
            '\u{FE0F}',
            '\u{FFA0}',
            '\u{FFF0}',
            '\u{FFF9}',
            '\u{FFFB}',
            '\u{1BCA0}',
            '\u{1D173}',
            '\u{E0100}',
            '\u{2800}',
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
            // Bengali's ya-phalaa after ra, a word kept apart, and Sinhala.
            "\u{09B0}\u{200D}\u{09CD}\u{09AF} \u{0989}\u{09A6}\u{09CD}\u{200C}\u{0998} \u{0DC1}\u{0DCA}\u{200D}\u{0DBB}",
            // Two emojis joined into one, as a Telegram message may hold.
            "\u{1F468}\u{200D}\u{1F4BB} \u{2764}\u{FE0F}\u{200D}\u{1F525} \u{1F44D}\u{1F3FD}",
            "\u{26A0}\u{FE0F} 1\u{FE0F}\u{20E3} buy \u{2714}\u{FE0E}",
            "a = 1\n\tb = \"\u{20B9} 5\u{00A0}000\"\n",
        ] {
            assert_eq!(first(text), None, "{}", text);
            assert_eq!(visible(text), text);
            assert_eq!(seen(text), text);
            assert!(refuse("source", text).is_ok());
        }
    }

    /// The list against Unicode's own, as the regex crate carries it.
    #[test]
    fn every_character_unicode_calls_ignorable_is_covered() {
        let ignorable = regex::Regex::new(r"^\p{Default_Ignorable_Code_Point}$").unwrap();
        let missed: Vec<String> = ('\0'..=char::MAX)
            .filter(|c| ignorable.is_match(c.encode_utf8(&mut [0; 4])))
            .filter(|c| first(&format!("a{}b", c)).is_none())
            .map(|c| format!("U+{:04X}", u32::from(c)))
            .collect();
        assert!(missed.is_empty(), "{:?}", missed);
    }

    /// A joiner or a selector is ordinary only where it does its work.
    #[test]
    fn a_joiner_or_a_selector_out_of_its_place_is_refused() {
        for (text, place) in [
            ("qty = 5\u{FE0F}0", "U+FE0F"),
            ("\u{1F468}\u{200D}stop", "U+200D"),
            ("\u{1F468}\u{200C}\u{1F4BB}", "U+200C"),
            ("\u{0930}\u{094D}\u{200D}\u{200D}", "U+200D"),
            ("\u{2764}\u{FE0F}\u{FE0F}", "U+FE0F"),
            // Between two letters with no virama it changes nothing.
            ("\u{0915}\u{200D}\u{0932}", "U+200D"),
            ("\u{0915}\u{200C}", "U+200C"),
        ] {
            assert_eq!(first(text), Some(format!("{} on line 1", place)));
        }
    }

    #[test]
    fn a_text_is_left_as_it_looks() {
        for (text, looks) in [
            ("IN\u{200B}FY\u{202E}\u{E0041}", "INFY"),
            ("one\r\ntwo\nthree\rfour", "one\ntwo\nthree four"),
            ("buy\u{3164}now\u{2028}please", "buy now please"),
            // What leaned on an unseen character goes with it.
            ("a\u{FE0F}\u{200D}\u{1F4BB}", "a\u{1F4BB}"),
            // A flag written with tags is the black flag it starts with.
            ("\u{1F3F4}\u{E0067}\u{E0062}\u{E007F}", "\u{1F3F4}"),
        ] {
            assert_eq!(seen(text), looks);
            assert_eq!(first(&seen(text)), None, "{}", looks);
        }
        assert_eq!(
            look("\u{0930}\u{094D}\u{200D}\u{092F} \u{2764}\u{FE0F}"),
            look("\u{0930}\u{094D}\u{092F} \u{2764}\u{200B}")
        );
    }
}
