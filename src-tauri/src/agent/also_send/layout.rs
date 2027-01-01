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

/// An answer as one message for a phone, of at most `limit` characters.
fn message(heading: &str, text: &str, limit: usize, markup: &Markup) -> String {
    let room = limit.saturating_sub(length(heading) + 2);
    let read: String = text.chars().take(READ_CHARS).collect();
    let cut = read.len() < text.len();
    let whole = messages(&read, room, markup);
    if whole.len() < 2 && !cut {
        let text = whole.into_iter().next().unwrap_or_default();
        return format!("{}\n\n{}", heading, text).trim().to_string();
    }
    let room = room.saturating_sub(length(REST_IN_OPENALGO) + 2);
    let first = messages(&read, room, markup).into_iter().next();
    format!(
        "{}\n\n{}\n\n{}",
        heading,
        first.unwrap_or_default(),
        REST_IN_OPENALGO
    )
}

/// `heading` and `text` as `channel` gets them. Both are masked by now, so a
/// key that the cut would split is gone whole.
pub fn laid_out(channel: ChannelName, heading: &str, text: &str) -> String {
    let mut limit = limit_of(channel);
    let markup = markup_of(channel);
    let said = message(heading, text, limit, markup);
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
        escaped = escape_telegram(&message(heading, text, limit, markup));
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
