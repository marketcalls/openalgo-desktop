//! Finding a question or an answer in past chats (the web's
//! `search_messages`, openalgo#2607).
//!
//! A substring match that ignores case, over every chat of the trader.
//! Tool calls and summaries are not searched. A hit names its chat and its
//! message, and shows the line around the match.

use super::store::iso;
use crate::error::Result;
use regex::{Regex, RegexBuilder};
use rusqlite::{params, Connection};
use serde::Serialize;
use serde_json::Value;

/// The shortest text searched for: one letter finds everything.
pub const MIN_CHARS: usize = 2;
const MAX_CHARS: usize = 200;
/// Hits of one search when the page names no number, and the most it may ask
/// for.
pub const LIMIT: i64 = 40;
pub const MAX_LIMIT: i64 = 100;

/// Characters shown before and after the match.
const BEFORE: usize = 60;
const AFTER: usize = 90;
const ELLIPSIS: &str = "...";

/// One message found.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Hit {
    pub conversation_id: i64,
    pub message_id: i64,
    pub role: String,
    /// What OpenAlgo wrote the message for; none for the trader's words and
    /// for an answer.
    pub origin: Option<String>,
    pub created_at: Value,
    #[serde(flatten)]
    pub line: Line,
    pub title: Option<String>,
    pub bot_id: Option<i64>,
    pub surface: String,
    /// Where its chat was begun, when that is beside the chart.
    pub opened_on: Option<String>,
}

/// The line of a message around a match. The match is counted in UTF-16
/// units, as the page slices text, so an emoji before it moves nothing (the
/// web counts code points).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Line {
    pub snippet: String,
    pub match_start: usize,
    pub match_length: usize,
}

/// The text searched for, or none when it is too short to search.
fn needle(asked: &str) -> Option<String> {
    let needle: String = asked.trim().chars().take(MAX_CHARS).collect();
    (needle.chars().count() >= MIN_CHARS).then_some(needle)
}

/// The questions and answers of `user` that contain `asked`, newest first,
/// on any of `surfaces` (all when empty).
pub fn search(
    conn: &Connection,
    user: &str,
    asked: &str,
    surfaces: &[String],
    limit: i64,
) -> Result<Vec<Hit>> {
    let Some(needle) = needle(asked) else {
        return Ok(Vec::new());
    };
    let mut st = conn.prepare(
        "SELECT m.conversation_id, m.id, m.role, m.created_at, m.content,
                c.title, c.bot_id, c.surface, m.origin, c.opened_on
         FROM ag_message m JOIN ag_conversation c ON c.id = m.conversation_id
         WHERE c.user_id = ?1
           AND m.role IN ('user', 'assistant')
           AND m.content LIKE ?2 ESCAPE '\\'
           AND (?3 = '[]' OR c.surface IN (SELECT value FROM json_each(?3)))
         ORDER BY m.created_at DESC, m.id DESC LIMIT ?4",
    )?;
    let pattern = format!("%{}%", as_typed(&needle));
    let finder = finder(&needle);
    let hits = st
        .query_map(
            params![user, pattern, serde_json::to_string(surfaces)?, limit],
            |r| {
                Ok(Hit {
                    conversation_id: r.get(0)?,
                    message_id: r.get(1)?,
                    role: r.get(2)?,
                    created_at: iso(&r.get::<_, String>(3)?),
                    line: line_around(&r.get::<_, String>(4)?, finder.as_ref()),
                    title: r.get(5)?,
                    bot_id: r.get(6)?,
                    surface: r.get(7)?,
                    origin: r.get(8)?,
                    opened_on: r.get(9)?,
                })
            },
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(hits)
}

/// The text with LIKE's own characters escaped, so `50%` finds `50%`.
pub(crate) fn as_typed(needle: &str) -> String {
    needle
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

fn finder(needle: &str) -> Option<Regex> {
    RegexBuilder::new(&regex::escape(needle))
        .case_insensitive(true)
        .build()
        .ok()
}

/// The line of `content` around what `finder` finds. White space reads as one space, and
/// `...` marks text cut at either end. A match the database found that this
/// cannot (their rules for letter case differ) shows the start of the message
/// with nothing marked.
fn line_around(content: &str, finder: Option<&Regex>) -> Line {
    let Some(found) = finder.and_then(|f| f.find(content)) else {
        let shown = first_chars(content, BEFORE + AFTER);
        let cut = if shown.len() < content.len() {
            ELLIPSIS
        } else {
            ""
        };
        return Line {
            snippet: format!("{}{}", one_spaced(shown).trim(), cut),
            match_start: 0,
            match_length: 0,
        };
    };
    let (ahead, behind) = (&content[..found.start()], &content[found.end()..]);
    let near = last_chars(ahead, BEFORE);
    let next = first_chars(behind, AFTER);
    let mut snippet = String::new();
    if near.len() < ahead.len() {
        snippet.push_str(ELLIPSIS);
    }
    snippet.push_str(one_spaced(near).trim_start());
    let matched = one_spaced(found.as_str());
    let (match_start, match_length) = (utf16_len(&snippet), utf16_len(&matched));
    snippet.push_str(&matched);
    snippet.push_str(one_spaced(next).trim_end());
    if next.len() < behind.len() {
        snippet.push_str(ELLIPSIS);
    }
    Line {
        snippet,
        match_start,
        match_length,
    }
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

fn first_chars(text: &str, n: usize) -> &str {
    match text.char_indices().nth(n) {
        Some((at, _)) => &text[..at],
        None => text,
    }
}

fn last_chars(text: &str, n: usize) -> &str {
    match n
        .checked_sub(1)
        .and_then(|k| text.char_indices().nth_back(k))
    {
        Some((at, _)) => &text[at..],
        None => text,
    }
}

/// Each run of white space as one space.
fn one_spaced(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut spaced = false;
    for c in text.chars() {
        if !c.is_whitespace() {
            out.push(c);
        } else if !spaced {
            out.push(' ');
        }
        spaced = c.is_whitespace();
    }
    out
}

#[cfg(test)]
mod tests;
