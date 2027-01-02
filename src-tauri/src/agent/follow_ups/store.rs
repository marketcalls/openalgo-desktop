//! `ag_queued_message` (migration `144_agent_follow_ups`): the messages a
//! chat was sent while it answered and has not asked yet (the queue part of
//! the web's `database/agent_db.py`).
//!
//! A row leaves the table in the transaction that stores its words as a
//! question ([`ask`], [`take_in`]), so a message is waiting or asked, never
//! both, and a crash loses none. A row marked `steering` has been handed to
//! the running answer, which has not taken it in yet.

use crate::agent::chat_apps::store::Account;
use crate::agent::conversations::store::{
    among_others, awaits_trader, get_conversation, insert_message, iso, stamp, NewMessage, STORED,
};
use crate::error::Result;
use chrono::{DateTime, NaiveDateTime, Utc};
use rusqlite::{params, Connection, Row};
use serde_json::{json, Map, Value};
use std::collections::HashMap;

/// Messages that may wait in one chat (the web's
/// `MAX_QUEUED_PER_CONVERSATION`).
pub const MAX_WAITING: i64 = 10;

/// Why a message of a deleted bot waits.
pub const BOT_DELETED: &str =
    "The bot you wrote this to was deleted. Send it to ask the built-in bot, or remove it.";

/// Migration `144_agent_follow_ups`. Ids are never given twice
/// (`AUTOINCREMENT`): who sent a message is known by its id alone.
pub fn migrate(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS ag_queued_message (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            conversation_id INTEGER NOT NULL
                REFERENCES ag_conversation (id) ON DELETE CASCADE,
            user_id TEXT NOT NULL,
            content TEXT NOT NULL,
            options TEXT NOT NULL DEFAULT '{}',
            files TEXT NOT NULL DEFAULT '[]',
            attachments TEXT,
            steering INTEGER NOT NULL DEFAULT 0,
            held TEXT,
            reason TEXT,
            created_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS ix_ag_queued_message_conversation
            ON ag_queued_message (conversation_id);",
    )?;
    crate::db::sqlite::migrations::add_column(
        conn,
        "ag_message",
        "sent_mid_turn",
        "INTEGER NOT NULL DEFAULT 0",
    )
}

/// A message that waits.
#[derive(Debug, Clone, PartialEq)]
pub struct Waiting {
    pub id: i64,
    pub conversation_id: i64,
    pub user_id: String,
    pub content: String,
    /// The switches it was sent with, named as the chat request names them.
    pub options: Map<String, Value>,
    /// Each file's name and kind.
    pub files: Vec<Value>,
    pub steering: bool,
    /// Why it waits though the trader sent it into the answer.
    pub held: Option<String>,
    /// Why it could not be sent.
    pub reason: Option<String>,
    pub created_at: String,
}

const COLUMNS: &str =
    "id, conversation_id, user_id, content, options, files, steering, held, reason, created_at";

impl Waiting {
    fn from_row(r: &Row<'_>) -> rusqlite::Result<Waiting> {
        Ok(Waiting {
            id: r.get(0)?,
            conversation_id: r.get(1)?,
            user_id: r.get(2)?,
            content: r.get(3)?,
            options: serde_json::from_str(&r.get::<_, String>(4)?).unwrap_or_default(),
            files: serde_json::from_str(&r.get::<_, String>(5)?).unwrap_or_default(),
            steering: r.get(6)?,
            held: r.get(7)?,
            reason: r.get(8)?,
            created_at: r.get(9)?,
        })
    }

    /// When it was sent.
    pub fn sent_at(&self) -> Option<NaiveDateTime> {
        NaiveDateTime::parse_from_str(&self.created_at, STORED).ok()
    }

    /// The web's `queued_to_dict`, with two fields of the desktop: `reason`,
    /// and `waits_for_you` for a message nothing but the trader sends any
    /// more.
    pub fn to_json(&self, waits_for_you: bool) -> Value {
        json!({
            "id": self.id,
            "conversation_id": self.conversation_id,
            "content": self.content,
            "created_at": iso(&self.created_at),
            "steering": self.steering,
            "held": self.held,
            "files": self.files,
            "reason": self.reason,
            "waits_for_you": waits_for_you,
        })
    }
}

/// A message to keep.
pub struct NewWaiting<'a> {
    pub conversation_id: i64,
    pub user_id: &'a str,
    pub content: &'a str,
    pub options: &'a Map<String, Value>,
    pub files: &'a [Value],
    /// The files as the page sent them.
    pub attachments: Option<&'a Value>,
}

/// What became of a message to keep.
#[derive(Debug, PartialEq)]
pub enum Kept {
    Waits(Waiting),
    /// [`MAX_WAITING`] wait already.
    Full,
    /// The chat was deleted meanwhile, or is not the trader's.
    NoChat,
}

/// Keep a message: the count and the insert are one transaction.
pub fn keep(conn: &Connection, new: &NewWaiting<'_>, now: DateTime<Utc>) -> Result<Kept> {
    let tx = crate::db::sqlite::write_transaction(conn)?;
    if get_conversation(&tx, new.conversation_id, new.user_id)?.is_none() {
        return Ok(Kept::NoChat);
    }
    let waiting: i64 = tx.query_row(
        "SELECT COUNT(*) FROM ag_queued_message WHERE conversation_id = ?1",
        [new.conversation_id],
        |r| r.get(0),
    )?;
    if waiting >= MAX_WAITING {
        return Ok(Kept::Full);
    }
    let sql = format!(
        "INSERT INTO ag_queued_message
            (conversation_id, user_id, content, options, files, attachments, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) RETURNING {}",
        COLUMNS
    );
    let kept = tx.query_row(
        &sql,
        params![
            new.conversation_id,
            new.user_id,
            new.content,
            serde_json::to_string(new.options)?,
            serde_json::to_string(new.files)?,
            new.attachments.map(Value::to_string),
            stamp(now),
        ],
        Waiting::from_row,
    )?;
    tx.commit()?;
    Ok(Kept::Waits(kept))
}

/// A chat's waiting messages, oldest first.
pub fn list(conn: &Connection, conversation_id: i64) -> Result<Vec<Waiting>> {
    let sql = format!(
        "SELECT {} FROM ag_queued_message WHERE conversation_id = ?1 ORDER BY id",
        COLUMNS
    );
    let mut st = conn.prepare(&sql)?;
    let rows = st
        .query_map([conversation_id], Waiting::from_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// How many messages wait in each chat that has any.
pub fn counts(conn: &Connection) -> Result<HashMap<i64, i64>> {
    let mut st = conn.prepare(
        "SELECT conversation_id, COUNT(*) FROM ag_queued_message GROUP BY conversation_id",
    )?;
    let rows = st
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<HashMap<_, _>>>()?;
    Ok(rows)
}

/// The files of a message, as the page sent them.
pub fn attachments(conn: &Connection, id: i64) -> Result<Option<Value>> {
    let stored: Option<String> = conn.query_row(
        "SELECT attachments FROM ag_queued_message WHERE id = ?1",
        [id],
        |r| r.get(0),
    )?;
    Ok(stored.map(|s| serde_json::from_str(&s)).transpose()?)
}

fn ids_json(ids: &[i64]) -> Result<String> {
    Ok(serde_json::to_string(ids)?)
}

/// Remove a waiting message; false when it is gone or the running answer
/// was handed it.
pub fn remove(conn: &Connection, conversation_id: i64, id: i64) -> Result<bool> {
    Ok(conn.execute(
        "DELETE FROM ag_queued_message
         WHERE id = ?1 AND conversation_id = ?2 AND steering = 0",
        params![id, conversation_id],
    )? == 1)
}

/// Hand messages to the running answer together, all or none.
pub fn mark_steering(conn: &Connection, conversation_id: i64, ids: &[i64]) -> Result<bool> {
    let tx = crate::db::sqlite::write_transaction(conn)?;
    let marked = tx.execute(
        "UPDATE ag_queued_message SET steering = 1
         WHERE conversation_id = ?1 AND steering = 0
           AND id IN (SELECT value FROM json_each(?2))",
        params![conversation_id, ids_json(ids)?],
    )?;
    if marked != ids.len() {
        return Ok(false);
    }
    tx.commit()?;
    Ok(true)
}

/// Put back what a chat's answer was handed and did not take in, or only
/// `ids` of it; how many.
pub fn unmark_steering(
    conn: &Connection,
    conversation_id: i64,
    ids: Option<&[i64]>,
) -> Result<usize> {
    Ok(conn.execute(
        "UPDATE ag_queued_message SET steering = 0
         WHERE conversation_id = ?1 AND steering = 1
           AND (?2 IS NULL OR id IN (SELECT value FROM json_each(?2)))",
        params![conversation_id, ids.map(ids_json).transpose()?],
    )?)
}

/// At the app's start no answer runs: everything handed to one waits again.
pub fn unmark_all_steering(conn: &Connection) -> Result<usize> {
    Ok(conn.execute(
        "UPDATE ag_queued_message SET steering = 0 WHERE steering = 1",
        [],
    )?)
}

/// Note why messages wait, or that the trader only chose so; how many of
/// them still wait.
pub fn hold(
    conn: &Connection,
    conversation_id: i64,
    ids: &[i64],
    held: Option<&str>,
) -> Result<usize> {
    Ok(conn.execute(
        "UPDATE ag_queued_message SET held = ?3, reason = NULL
         WHERE conversation_id = ?1 AND steering = 0
           AND id IN (SELECT value FROM json_each(?2))",
        params![conversation_id, ids_json(ids)?, held],
    )?)
}

/// Note that what waits in a chat waits for the trader's answer to a card;
/// whether anything did not say why yet.
pub fn hold_for_trader(conn: &Connection, conversation_id: i64) -> Result<bool> {
    Ok(conn.execute(
        "UPDATE ag_queued_message SET held = 'person'
         WHERE conversation_id = ?1 AND steering = 0 AND held IS NULL",
        [conversation_id],
    )? > 0)
}

/// Note why messages could not be sent. A reason they have already stays: a
/// start that was under way when their bot was deleted ends after it.
pub fn refused(
    conn: &Connection,
    conversation_id: i64,
    ids: &[i64],
    reason: Option<&str>,
) -> Result<()> {
    conn.execute(
        "UPDATE ag_queued_message SET reason = COALESCE(reason, ?3)
         WHERE conversation_id = ?1 AND id IN (SELECT value FROM json_each(?2))",
        params![conversation_id, ids_json(ids)?, reason],
    )?;
    Ok(())
}

/// A message a deleted bot left waiting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Left {
    pub conversation: i64,
    pub message: i64,
}

/// A bot is being deleted, and its chats become the built-in one's: what
/// waits in them was written to that bot, so it is not asked until the
/// trader sends it again. Called in the transaction that deletes the bot,
/// before its chats are given away.
pub fn bot_deleted(conn: &Connection, bot: i64, user: &str) -> Result<Vec<Left>> {
    let mut st = conn.prepare(
        "UPDATE ag_queued_message SET reason = ?3
         WHERE conversation_id IN
             (SELECT id FROM ag_conversation WHERE bot_id = ?1 AND user_id = ?2)
         RETURNING conversation_id, id",
    )?;
    let rows = st
        .query_map(params![bot, user, BOT_DELETED], |r| {
            Ok(Left {
                conversation: r.get(0)?,
                message: r.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// What became of waiting messages that were to be asked.
#[derive(Debug, PartialEq)]
pub enum Asked {
    /// They are the chat's newest question, with this id.
    Stored(i64),
    /// A card for the trader came up in the chat: it is not passed.
    WaitsForTrader,
    /// One of them is gone, was handed to an answer, or waits for the trader
    /// to send it again ([`bot_deleted`]).
    NotWaiting,
    NoChat,
}

/// Take messages off the list and store them as the chat's next question.
pub fn ask(
    conn: &Connection,
    conversation_id: i64,
    ids: &[i64],
    message: &str,
    notices: Option<&Value>,
    now: DateTime<Utc>,
) -> Result<Asked> {
    let tx = crate::db::sqlite::write_transaction(conn)?;
    if awaits_trader(&tx, conversation_id, now)? {
        return Ok(Asked::WaitsForTrader);
    }
    let taken = tx.execute(
        "DELETE FROM ag_queued_message
         WHERE conversation_id = ?1 AND steering = 0 AND reason IS NULL
           AND id IN (SELECT value FROM json_each(?2))",
        params![conversation_id, ids_json(ids)?],
    )?;
    if taken != ids.len() {
        return Ok(Asked::NotWaiting);
    }
    let question = NewMessage {
        role: "user",
        content: message,
        tools: None,
        notices,
        sent_mid_turn: false,
        origin: None,
    };
    let Some(row) = insert_message(&tx, conversation_id, &question, now)? else {
        return Ok(Asked::NoChat);
    };
    tx.commit()?;
    Ok(Asked::Stored(row.id))
}

/// What an answer had written before a message came into it.
pub struct AnswerSoFar {
    pub content: String,
    pub tools: Option<Value>,
    pub notices: Option<Value>,
}

/// The rows of a message an answer took in.
#[derive(Debug, PartialEq)]
pub struct TakenIn {
    /// The answer before it, when it had written anything.
    pub answer: Option<i64>,
    pub question: i64,
}

/// Whether any of these was written where others read along.
fn others_read(conn: &Connection, conversation_id: i64, ids: &[i64]) -> Result<bool> {
    let mut options = conn.prepare(
        "SELECT options FROM ag_queued_message
         WHERE conversation_id = ?1 AND id IN (SELECT value FROM json_each(?2))",
    )?;
    let mut options = options.query(params![conversation_id, ids_json(ids)?])?;
    while let Some(row) = options.next()? {
        let kept: String = row.get(0)?;
        let kept: Map<String, Value> = serde_json::from_str(&kept).unwrap_or_default();
        let private = |from: &Value| Account::from_json(from).is_some_and(|a| a.is_private());
        if kept.get(super::CHAT_APP).is_some_and(|from| !private(from)) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Take messages off the list as the running answer takes them in: the
/// answer before them, then their words as a question. None when the chat
/// was deleted or they are no longer the answer's to take.
pub fn take_in(
    conn: &Connection,
    conversation_id: i64,
    ids: &[i64],
    words: &str,
    before: Option<&AnswerSoFar>,
    now: DateTime<Utc>,
) -> Result<Option<TakenIn>> {
    let tx = crate::db::sqlite::write_transaction(conn)?;
    let notices = others_read(&tx, conversation_id, ids)?.then(|| json!([among_others()]));
    let taken = tx.execute(
        "DELETE FROM ag_queued_message
         WHERE conversation_id = ?1 AND steering = 1
           AND id IN (SELECT value FROM json_each(?2))",
        params![conversation_id, ids_json(ids)?],
    )?;
    if taken != ids.len() {
        return Ok(None);
    }
    let answer = match before {
        None => None,
        Some(b) => {
            let row = NewMessage {
                role: "assistant",
                content: &b.content,
                tools: b.tools.as_ref(),
                notices: b.notices.as_ref(),
                sent_mid_turn: false,
                origin: None,
            };
            insert_message(&tx, conversation_id, &row, now)?.map(|m| m.id)
        }
    };
    let question = NewMessage {
        role: "user",
        content: words,
        tools: None,
        notices: notices.as_ref(),
        sent_mid_turn: true,
        origin: None,
    };
    let Some(row) = insert_message(&tx, conversation_id, &question, now)? else {
        return Ok(None);
    };
    tx.commit()?;
    Ok(Some(TakenIn {
        answer,
        question: row.id,
    }))
}
