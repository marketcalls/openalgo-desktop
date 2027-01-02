//! An answer as each alert channel gets it: its heading, then the text in
//! that app's marks, cut to one message (the web's `report_delivery.message`
//! and `laid_out`).

use super::inline::{Markup, DISCORD, PLAIN, SLACK};
use super::markdown::{length, messages};
use crate::messaging::channels::ChannelName;

/// What a message that was cut ends with.
pub const REST_IN_OPENALGO: &str = "The rest is in the chat in OpenAlgo.";

/// Telegram's own limit, its escapes counted.
const TELEGRAM_MAX_CHARS: usize = 4096;

/// What is laid out of an answer: far more than one message holds, so the
/// rest of a very long one costs nothing.
const READ_CHARS: usize = 20_000;

/// A channel's longest message, under its app's own limit, so that the
/// closing line fits.
fn limit_of(channel: ChannelName) -> usize {
    match channel {
        ChannelName::Telegram | ChannelName::Slack => 3800,
        ChannelName::WhatsApp => 3400,
        ChannelName::Discord => 1800,
    }
}

fn markup_of(channel: ChannelName) -> &'static Markup {
    match channel {
        ChannelName::Slack => &SLACK,
        ChannelName::Discord => &DISCORD,
        ChannelName::Telegram | ChannelName::WhatsApp => &PLAIN,
    }
}

/// An answer to lay out: its heading, and as much of its text as is read.
#[derive(Clone)]
pub struct Answer {
    heading: String,
    text: String,
    /// There is more of it in the chat than is read here.
    cut: bool,
    /// A line of OpenAlgo's own below it, whatever is cut.
    ends: Option<&'static str>,
}

impl Answer {
    pub fn new(heading: &str, text: &str) -> Answer {
        let read = beginning(text);
        Answer {
            heading: heading.to_string(),
            text: read.to_string(),
            cut: read.len() < text.len(),
            ends: None,
        }
    }

    /// It with `line` as its last.
    pub fn ending(self, line: &'static str) -> Answer {
        Answer {
            ends: Some(line),
            ..self
        }
    }

    /// Its words as `mask` leaves them. What is masked is in the chat, and
    /// the message says so as it does of what was cut.
    pub fn masked(self, mask: impl Fn(&str) -> String) -> Answer {
        let text = mask(&self.text);
        Answer {
            heading: mask(&self.heading),
            cut: self.cut || text != self.text,
            text,
            ends: self.ends,
        }
    }
}

/// The part of `text` that is read. It ends between two words: of a key that
/// was parted here nothing would tell what it is.
fn beginning(text: &str) -> &str {
    let Some((end, _)) = text.char_indices().nth(READ_CHARS) else {
        return text;
    };
    let read = &text[..end];
    read.rfind(char::is_whitespace)
        .map_or(read, |at| &read[..at])
}

/// An answer as one message for a phone, of at most `limit` characters.
fn message(answer: &Answer, limit: usize, markup: &Markup) -> String {
    let Answer {
        heading, text, cut, ..
    } = answer;
    let room = limit.saturating_sub(length(heading) + 2);
    let whole = messages(text, room, markup);
    if whole.len() < 2 && !cut {
        let text = whole.into_iter().next().unwrap_or_default();
        return format!("{}\n\n{}", heading, text).trim().to_string();
    }
    let room = room.saturating_sub(length(REST_IN_OPENALGO) + 2);
    let first = messages(text, room, markup).into_iter().next();
    format!(
        "{}\n\n{}\n\n{}",
        heading,
        first.unwrap_or_default(),
        REST_IN_OPENALGO
    )
}

/// [`message`] with the line it ends with.
fn whole_message(answer: &Answer, limit: usize, markup: &Markup) -> String {
    let Some(ends) = answer.ends else {
        return message(answer, limit, markup);
    };
    let room = limit.saturating_sub(length(ends) + 2);
    format!("{}\n\n{}", message(answer, room, markup), ends)
}

/// `answer` as `channel` gets it. It is masked by now, so a key that the cut
/// would split is gone whole.
pub fn laid_out(channel: ChannelName, answer: &Answer) -> String {
    let mut limit = limit_of(channel);
    let markup = markup_of(channel);
    let said = whole_message(answer, limit, markup);
    if channel != ChannelName::Telegram {
        return said;
    }
    // Telegram reads the characters that open a mark, so they are escaped,
    // and the text is cut shorter where that makes it too long.
    let mut escaped = escape_telegram(&said);
    for _ in 0..3 {
        let over = length(&escaped).saturating_sub(TELEGRAM_MAX_CHARS);
        if over == 0 {
            break;
        }
        limit = limit.saturating_sub(over);
        escaped = escape_telegram(&whole_message(answer, limit, markup));
    }
    escaped
}

fn escape_telegram(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if "_*`[".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests;
