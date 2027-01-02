//! A bot's journal: what it did on one day, as India counts days (the web's
//! `services/agent/journal.py`).
//!
//! The day's calls that change something, each with how it ended and whether
//! it ran in the sandbox, and what noticing kept or passed over; the answers it gave, each cut to a line; and what
//! its model calls spent. It is read from the audit trail, the chats and the
//! usage ledger and never written: deleting a chat takes its answers out and
//! leaves its calls and its spend, as it leaves them in the trail and in the
//! month's usage. The calls a file brought stand among them, each marked as
//! imported ([`crate::agent::transfer`]).

pub(in crate::agent) mod store;
#[cfg(test)]
mod tests;

use super::memory::service::today;
use super::memory::text::{clean, first_chars};
use super::notice::store::{FROM_FILE, OUTSIDE_TEXT, UPLOADED_SKILL};
use super::service::{of_bot, Kept};
use super::store::{self as bots, Owner};
use crate::agent::conversations::store::{iso, stamp};
use crate::agent::reply::Refusal;
use crate::agent::safety::approval::{BY_AUTOMATION, BY_LEVEL, UNNAMED_TOOL};
use crate::agent::safety::audit::Phase;
use crate::agent::transfer::store::{imported_calls, Imported};
use crate::clock::ist_offset;
use crate::error::Result;
use crate::state::AppState;
use chrono::{Duration, NaiveDate, NaiveTime};
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use store::{Call, Reply, Span};

/// The most calls, and the most answers, of one day that are shown.
const ROWS: usize = 300;
const REPLY_CHARS: usize = 240;
const TOOLS_SHOWN: usize = 6;
const ARGS_SHOWN: usize = 8;
const ARG_CHARS: usize = 40;
/// The fields of an order, in the order a trader reads them.
const FIRST_ARGS: [&str; 7] = [
    "action",
    "quantity",
    "symbol",
    "exchange",
    "price_type",
    "price",
    "trigger_price",
];

const BAD_DAY: &str = "day must be a date no later than today, as YYYY-MM-DD";

/// `GET /agent/api/bots/{ref}/journal`: one day of it, today without a `day`.
pub async fn show(app: &Arc<AppState>, user: &str, bot: &str, day: Option<&str>) -> Kept<Value> {
    let today = today(app);
    let day = asked(day, today).ok_or_else(|| Refusal::bad_request(BAD_DAY))?;
    let what = "Could not read the journal";
    let read = of_bot(app, user, bot, what, move |ctx, conn, owner| {
        Ok(Ok(read(ctx, conn, owner, day, today, ROWS)?))
    });
    Ok(json!({"status": "success", "data": read.await?}))
}

/// The day `text` names, today for none; none for what is no day, or is
/// still to come.
fn asked(text: Option<&str>, today: NaiveDate) -> Option<NaiveDate> {
    let Some(text) = text.filter(|t| !t.is_empty()) else {
        return Some(today);
    };
    let day = NaiveDate::parse_from_str(text, "%Y-%m-%d").ok()?;
    // Chrono reads a sign and a missing zero too.
    let written = day.format("%Y-%m-%d").to_string() == text;
    (written && day <= today).then_some(day)
}

/// The day in India as the tables store time.
fn span(day: NaiveDate) -> Span {
    let ahead = Duration::seconds(ist_offset().local_minus_utc().into());
    let from = (day.and_time(NaiveTime::MIN) - ahead).and_utc();
    Span {
        from: stamp(from),
        until: stamp(from + Duration::days(1)),
    }
}

fn read(
    app: &AppState,
    conn: &Connection,
    owner: &Owner,
    day: NaiveDate,
    today: NaiveDate,
    most: usize,
) -> Result<Value> {
    let span = span(day);
    let bots: Vec<i64> = bots::list(conn, &owner.user)?
        .iter()
        .filter_map(|bot| bot.id)
        .collect();
    // One more than is shown, to say when there is more.
    let calls = store::calls(&*app.logs.conn()?, owner, &bots, &span, most + 1)?;
    let brought = imported_calls(conn, owner, &span.from, &span.until, most + 1)?;
    let mut replies = store::replies(conn, owner, &span, most + 1)?;
    let more_replies = replies.len() > most;
    replies.truncate(most);
    let chats: HashSet<i64> = calls.iter().filter_map(|call| call.chat).collect();
    let chats: Vec<i64> = chats.into_iter().collect();
    let titles = store::titles(conn, &owner.user, &chats)?;
    let own = calls.iter().map(|c| (c.at.as_str(), call_json(c, &titles)));
    let theirs = brought.iter().map(|c| (c.at.as_str(), imported_json(c)));
    let mut all: Vec<(&str, Value)> = own.chain(theirs).collect();
    all.sort_by_key(|(at, _)| *at);
    let more_calls = all.len() > most;
    let calls: Vec<Value> = all.into_iter().take(most).map(|(_, call)| call).collect();
    Ok(json!({
        "day": day.to_string(),
        "previous": day.pred_opt().map(|d| d.to_string()),
        "next": day.succ_opt().filter(|next| *next <= today).map(|d| d.to_string()),
        "calls": calls,
        "more_calls": more_calls,
        "replies": replies.iter().map(reply_json).collect::<Vec<_>>(),
        "more_replies": more_replies,
        "spend": store::spend(conn, owner, &span)?,
    }))
}

fn call_json(call: &Call, titles: &HashMap<i64, Option<String>>) -> Value {
    let title = call.chat.and_then(|chat| titles.get(&chat));
    json!({
        "id": call.id,
        "at": iso(&call.at),
        "tool": tool_name(call),
        "line": args_line(call),
        "outcome": outcome(call),
        "paper": call.paper,
        "order_ids": order_ids(&call.order_ids),
        "conversation_id": call.chat.filter(|_| title.is_some()),
        "chat": title,
        "chat_deleted": call.chat.is_some() && title.is_none(),
        "imported": false,
    })
}

/// The tool as the page names it.
pub(in crate::agent) fn tool_name(call: &Call) -> &str {
    match call.tool.as_str() {
        UNNAMED_TOOL => "approval",
        named => named,
    }
}

/// A call from a file: its chat is a name there and no chat here.
fn imported_json(row: &Imported) -> Value {
    json!({
        "id": row.id,
        "at": iso(&row.at),
        "tool": row.call.tool,
        "line": row.call.line,
        "outcome": row.call.outcome,
        "paper": row.call.sandbox,
        "order_ids": row.call.order_ids,
        "conversation_id": null,
        "chat": row.call.chat,
        "chat_deleted": false,
        "imported": true,
    })
}

/// What happened, as the page words it. An order whose answer was lost is
/// neither done nor failed: it may be at the broker.
pub(in crate::agent) fn outcome(call: &Call) -> &'static str {
    if call.phase == Phase::Decision.as_str() {
        return match (call.verdict.as_deref(), call.ok) {
            (Some("decision:abandoned"), _) => "unanswered",
            (Some(BY_LEVEL), _) => "approved_by_level",
            (Some(BY_AUTOMATION), _) => "approved_by_automation",
            (_, true) => "approved",
            (_, false) => "declined",
        };
    }
    match (call.status.as_deref(), call.ok) {
        (Some("blocked"), _) => "blocked",
        (Some("unknown"), _) => "unknown",
        (Some(OUTSIDE_TEXT), _) => "kept_nothing",
        (Some(UPLOADED_SKILL), _) => "kept_nothing_skill",
        (Some(FROM_FILE), _) => "kept_nothing_file",
        (_, true) => "done",
        (_, false) => "failed",
    }
}

/// What a call was made with, an order's fields first, the empty ones left
/// out.
pub(in crate::agent) fn args_line(call: &Call) -> String {
    // A decision keeps what was decided on beside the call's id.
    let args = match call.args.get("arguments") {
        Some(args) if call.phase == Phase::Decision.as_str() => args,
        _ => &call.args,
    };
    let none = Map::new();
    let args = args.as_object().unwrap_or(&none);
    let first = FIRST_ARGS.iter().filter_map(|key| args.get_key_value(*key));
    let rest = args
        .iter()
        .filter(|(key, _)| !FIRST_ARGS.contains(&key.as_str()));
    let shown = first.chain(rest).filter_map(|(key, value)| {
        let text = match value {
            Value::String(text) => clean(text),
            Value::Number(n) if n.as_f64() != Some(0.0) => n.to_string(),
            Value::Bool(true) => "true".to_string(),
            _ => return None,
        };
        (!text.is_empty()).then(|| format!("{}={}", key, cut(&text, ARG_CHARS)))
    });
    shown.take(ARGS_SHOWN).collect::<Vec<_>>().join(" ")
}

fn cut(text: &str, most: usize) -> String {
    let kept = first_chars(text, most);
    let more = if kept.len() < text.len() { "..." } else { "" };
    format!("{}{}", kept, more)
}

pub(in crate::agent) fn order_ids(ids: &Value) -> Vec<String> {
    let text = |id: &Value| id.as_str().map_or_else(|| id.to_string(), str::to_string);
    ids.as_array().into_iter().flatten().map(text).collect()
}

fn reply_json(reply: &Reply) -> Value {
    json!({
        "id": reply.id,
        "at": iso(&reply.at),
        "conversation_id": reply.chat,
        "chat": reply.title,
        "text": cut(&clean(&reply.text), REPLY_CHARS),
        "tools": tool_names(&reply.tools),
    })
}

fn tool_names(tools: &Value) -> Vec<&str> {
    let mut names: Vec<&str> = Vec::new();
    for step in tools.as_array().into_iter().flatten() {
        let name = step["name"].as_str().filter(|name| !name.is_empty());
        names.extend(name.filter(|name| !names.contains(name)));
        if names.len() == TOOLS_SHOWN {
            break;
        }
    }
    names
}
