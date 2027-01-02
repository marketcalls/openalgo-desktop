//! The trader's own words, which are all a noticing pass keeps.
//!
//! SECURITY: nobody approves what a pass keeps, and every later chat with the
//! bot reads it. So the model only points at a sentence, and what is stored is
//! that sentence as the trader wrote it. Its own wording would stand on a
//! quote that proves something else: a pasted tip can ask for it, and a
//! reworded "I never sell naked options" can say the opposite. For the same
//! reason a quote is widened to the whole sentence, and where it is not clear
//! that a sentence ends it goes on: a note too wide still says what the
//! trader said, one cut short may not.

use crate::agent::bots::memory::notes::{fact_of, visible, Forgotten};
use crate::agent::bots::memory::text::{lines, one_spaced, Phrase};
use crate::agent::bots::memory::State;
use crate::agent::reordering;
use chrono::NaiveDate;
use std::ops::Range;

/// A longer message is more often copied than typed: what a trader says about
/// themselves takes a few sentences.
const MAX_TYPED_CHARS: usize = 600;
/// The longest sentence kept: every chat with the bot reads it again. A longer
/// one is left out, never cut.
const MAX_SENTENCE_CHARS: usize = 300;
/// A shorter quote points at nothing.
const MIN_QUOTE_CHARS: usize = 8;
/// The longest word before a full stop that may be a short form, such as
/// `Rs.`, `Ltd.` or `govt.`, after which the sentence goes on.
const LONGEST_SHORT_FORM: usize = 4;

/// What ends a sentence; of these the ones outside ASCII always do.
const END_MARKS: [char; 8] = [
    '.', '!', '?', '\u{964}', '\u{965}', '\u{3002}', '\u{ff01}', '\u{ff1f}',
];
/// What may stand between the end mark and the space after it.
const CLOSING: [char; 6] = ['"', '\'', ')', ']', '\u{201d}', '\u{2019}'];
/// What a line that quotes somebody begins with.
const QUOTE_MARKS: [char; 8] = [
    '>', '"', '\'', '\u{201c}', '\u{201d}', '\u{2018}', '\u{ab}', '\u{201e}',
];
const FENCES: [&str; 2] = ["```", "~~~"];

/// What stands before the sentence in a note, so that whoever reads it knows
/// whose "I" it is.
const LEAD: &str = "The trader's words: ";

/// Whether a message reads as copied from somewhere, and so is no evidence of
/// what the trader says themselves: a long one, one of several paragraphs,
/// one with a code block or a link, or one that quotes.
pub fn looks_pasted(message: &str) -> bool {
    let lines = lines(message.trim());
    message.chars().count() > MAX_TYPED_CHARS
        || lines.iter().any(|line| {
            let line = line.trim_start();
            line.is_empty()
                || line.starts_with(QUOTE_MARKS)
                || FENCES.iter().any(|fence| line.starts_with(fence))
        })
        || message.split_whitespace().any(is_link)
}

/// `https://example.com`, `www.example.com` or `example.com/page`.
fn is_link(word: &str) -> bool {
    let named = |host: &str| {
        host.rsplit_once('.').is_some_and(|(name, top)| {
            !name.is_empty() && top.len() >= 2 && top.chars().all(|c| c.is_ascii_alphabetic())
        })
    };
    let word = word.to_ascii_lowercase();
    word.contains("://")
        || word.contains("www.")
        || word.split_once('/').is_some_and(|(host, _)| named(host))
}

/// The whole sentence `quote` stands in, as the trader wrote it, in one of
/// their `messages`. None when it stands in none, or in several that differ,
/// when the sentence is too long for a note, and when a character of it goes
/// unseen.
pub fn sentence_of(quote: &str, messages: &[String]) -> Option<String> {
    let quote = quote.trim_matches(['"', '\'', ' ']);
    if one_spaced(quote).chars().count() < MIN_QUOTE_CHARS {
        return None;
    }
    let quote = Phrase::new(quote)?;
    let mut found = messages.iter().flat_map(|message| {
        let message = one_spaced(message);
        let places = quote.find_all(&message).into_iter();
        places
            .map(|at| whole_sentence(&message, at).to_string())
            .collect::<Vec<_>>()
    });
    let sentence = found.next()?;
    let clear = found.all(|other| same_words(&other, &sentence));
    let fits = sentence.chars().count() <= MAX_SENTENCE_CHARS;
    (clear && fits && reordering::first(&sentence).is_none()).then_some(sentence)
}

/// The note of a sentence.
pub fn note(sentence: &str) -> String {
    format!("{}\"{}\"", LEAD, sentence)
}

/// Whether the memory may take the sentence: nothing of it was asked to be
/// forgotten, and it is not there already.
pub fn is_new(sentence: &str, memory: &State, today: NaiveDate) -> bool {
    let note = note(sentence);
    let shown = visible(&memory.notes, today);
    !Forgotten::of(memory).named_in(sentence)
        && !shown.lines().any(|line| same_words(&fact_of(line), &note))
}

/// Whether two sentences differ at most in case, in spacing and in how they
/// end.
fn same_words(left: &str, right: &str) -> bool {
    let bare = |text: &str| {
        let text = text.trim_end_matches(|c: char| END_MARKS.contains(&c) || CLOSING.contains(&c));
        one_spaced(text).to_lowercase()
    };
    bare(left) == bare(right)
}

/// The sentences of `text`, one line, that `at` reaches into.
fn whole_sentence(text: &str, at: Range<usize>) -> &str {
    let ends = sentence_ends(text);
    let from = ends.iter().rev().find(|end| **end <= at.start);
    let to = ends.iter().find(|end| **end >= at.end);
    let sentence = from.copied().unwrap_or(0)..to.copied().unwrap_or(text.len());
    text[sentence].trim()
}

/// Where each sentence of `text` ends, after its end mark and what closes it.
fn sentence_ends(text: &str) -> Vec<usize> {
    text.char_indices()
        .filter(|(_, c)| END_MARKS.contains(c))
        .filter_map(|(at, mark)| {
            let rest = text[at + mark.len_utf8()..].trim_start_matches(CLOSING);
            ends_here(&text[..at], mark, rest).then_some(text.len() - rest.len())
        })
        .collect()
}

/// Whether a sentence ends at `mark`. It goes on inside `1.5`, before a
/// number (`Rs. 500`, `No. 1`) or a small letter, and after a full stop that
/// closes a short form (`e.g.`, `Mr.`) or trails off (`...`).
fn ends_here(before: &str, mark: char, rest: &str) -> bool {
    if !mark.is_ascii() || rest.is_empty() {
        return true;
    }
    let Some(next) = rest.strip_prefix(' ') else {
        return false;
    };
    if next.starts_with(|c: char| c.is_lowercase() || c.is_numeric()) {
        return false;
    }
    let last = before.rsplit(' ').next().unwrap_or_default();
    mark != '.' || (!last.contains('.') && last.chars().count() > LONGEST_SHORT_FORM)
}
