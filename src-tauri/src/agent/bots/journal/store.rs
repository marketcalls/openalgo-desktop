//! What one day of a bot's journal is read from: the audit trail in
//! `logs.db`, the chats and the usage ledger in `openalgo.db`.

use crate::agent::bots::store::Owner;
use crate::error::Result;
use rusqlite::{params, Connection, Row};
use serde_json::{json, Value};
use std::collections::HashMap;

/// The characters of an answer that are read to make its line.
const REPLY_CHARS_READ: i64 = 2000;

/// The stored times a day starts and ends at.
#[derive(Debug, Clone)]
pub struct Span {
    pub from: String,
    pub until: String,
}

impl Span {
    /// Every stored time.
    pub fn always() -> Span {
        Span {
            from: String::new(),
            until: "~".into(),
        }
    }
}

/// How a call ended, or the trader's answer to one.
#[derive(Debug, Clone)]
pub struct Call {
    pub id: i64,
    pub at: String,
    pub phase: String,
    pub tool: String,
    /// What it was made with, from its attempt where the row does not say.
    pub args: Value,
    pub verdict: Option<String>,
    pub ok: bool,
    /// What the call answered of itself, such as `blocked`.
    pub status: Option<String>,
    pub paper: Option<bool>,
    pub order_ids: Value,
    pub chat: Option<i64>,
}

fn json_of(r: &Row<'_>, at: usize) -> rusqlite::Result<Value> {
    let text: Option<String> = r.get(at)?;
    let read = text.and_then(|t| serde_json::from_str(&t).ok());
    Ok(read.unwrap_or(Value::Null))
}

macro_rules! calls_sql {
    ($order:literal) => {
        concat!(
            "SELECT c.id, c.ts, c.phase, c.tool, COALESCE(c.args, a.args), c.risk_verdict, c.ok,
                CASE WHEN json_valid(c.response) THEN json_extract(c.response, '$.status') END,
                c.paper, c.order_ids, c.conversation_id
         FROM ag_audit c LEFT JOIN ag_audit a ON a.id = c.attempt_id
         WHERE c.user_id = ?1 AND c.ts >= ?3 AND c.ts < ?4 AND c.phase IN ('result', 'decision')
           AND (c.bot_id IS ?2
                OR (?2 IS NULL AND c.bot_id NOT IN (SELECT value FROM json_each(?5))))
         ORDER BY ",
            $order,
            " LIMIT ?6"
        )
    };
}

/// A bot's calls of a day, oldest first. What a bot that is gone did is the
/// built-in bot's, as its chats are: `bots` are the ones there are, and a
/// bot's id is never given again.
pub fn calls(
    logs: &Connection,
    owner: &Owner,
    bots: &[i64],
    day: &Span,
    most: usize,
) -> Result<Vec<Call>> {
    read_calls(logs, calls_sql!("c.ts, c.id"), owner, bots, day, most)
}

/// The newest `most` of all of a bot's calls, oldest first.
pub fn newest_calls(
    logs: &Connection,
    owner: &Owner,
    bots: &[i64],
    most: usize,
) -> Result<Vec<Call>> {
    let sql = calls_sql!("c.ts DESC, c.id DESC");
    let mut calls = read_calls(logs, sql, owner, bots, &Span::always(), most)?;
    calls.reverse();
    Ok(calls)
}

fn read_calls(
    logs: &Connection,
    sql: &str,
    owner: &Owner,
    bots: &[i64],
    span: &Span,
    most: usize,
) -> Result<Vec<Call>> {
    let mut rows = logs.prepare(sql)?;
    let named = params![
        owner.user,
        owner.bot,
        span.from,
        span.until,
        json!(bots).to_string(),
        most as i64
    ];
    let calls = rows
        .query_map(named, |r| {
            Ok(Call {
                id: r.get(0)?,
                at: r.get(1)?,
                phase: r.get(2)?,
                tool: r.get(3)?,
                args: json_of(r, 4)?,
                verdict: r.get(5)?,
                ok: r.get::<_, Option<bool>>(6)?.unwrap_or(false),
                status: r.get(7)?,
                paper: r.get(8)?,
                order_ids: json_of(r, 9)?,
                chat: r.get(10)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(calls)
}

/// The titles of those of `chats` that are still the trader's.
pub fn titles(
    conn: &Connection,
    user: &str,
    chats: &[i64],
) -> Result<HashMap<i64, Option<String>>> {
    let mut rows = conn.prepare(
        "SELECT id, title FROM ag_conversation
         WHERE user_id = ?1 AND id IN (SELECT value FROM json_each(?2))",
    )?;
    let titles = rows
        .query_map(params![user, json!(chats).to_string()], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(titles)
}

/// One answer a bot gave.
#[derive(Debug, Clone)]
pub struct Reply {
    pub id: i64,
    pub at: String,
    pub chat: i64,
    pub title: Option<String>,
    pub text: String,
    pub tools: Value,
}

/// A bot's answers of a day, oldest first. What an automation reported of one
/// into another chat is not a second answer.
pub fn replies(conn: &Connection, owner: &Owner, day: &Span, most: usize) -> Result<Vec<Reply>> {
    let mut rows = conn.prepare(
        "SELECT m.id, m.created_at, m.conversation_id, c.title, substr(m.content, 1, ?5), m.tools
         FROM ag_message m JOIN ag_conversation c ON c.id = m.conversation_id
         WHERE c.user_id = ?1 AND c.bot_id IS ?2 AND m.role = 'assistant'
           AND m.created_at >= ?3 AND m.created_at < ?4
           AND NOT EXISTS (SELECT 1 FROM json_each(COALESCE(m.notices, '[]')) n
                           WHERE json_extract(n.value, '$.type') = 'report')
         ORDER BY m.created_at, m.id LIMIT ?6",
    )?;
    let named = params![
        owner.user,
        owner.bot,
        day.from,
        day.until,
        REPLY_CHARS_READ,
        most as i64
    ];
    let replies = rows
        .query_map(named, |r| {
            Ok(Reply {
                id: r.get(0)?,
                at: r.get(1)?,
                chat: r.get(2)?,
                title: r.get(3)?,
                text: r.get(4)?,
                tools: json_of(r, 5)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(replies)
}

/// What a bot's model calls of a day used, by kind and by who is paid, as
/// the page reads it.
pub fn spend(conn: &Connection, owner: &Owner, day: &Span) -> Result<Vec<Value>> {
    let mut rows = conn.prepare(
        "SELECT kind, billing, COUNT(id), COUNT(cost_usd), COALESCE(SUM(input_tokens), 0),
                COALESCE(SUM(output_tokens), 0), COALESCE(SUM(cost_usd), 0.0)
         FROM ag_usage
         WHERE user_id = ?1 AND bot_id IS ?2 AND ts >= ?3 AND ts < ?4
         GROUP BY kind, billing ORDER BY kind, billing",
    )?;
    let spend = rows
        .query_map(params![owner.user, owner.bot, day.from, day.until], |r| {
            let (calls, priced): (i64, i64) = (r.get(2)?, r.get(3)?);
            Ok(json!({
                "kind": r.get::<_, String>(0)?,
                "billing": r.get::<_, String>(1)?,
                "calls": calls,
                "unpriced": calls - priced,
                "input_tokens": r.get::<_, i64>(4)?,
                "output_tokens": r.get::<_, i64>(5)?,
                "cost_usd": r.get::<_, f64>(6)?,
            }))
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(spend)
}
