//! The Agent's tables in `openalgo.db` (migrations `097_agent_core` and
//! `117_agent_chat_identity`) and their reads and writes (the web's
//! `database/agent_db.py` conversation and message parts, plus the run
//! history agno kept in its own store).
//!
//! - `ag_conversation` and `ag_message`: what the sidebar lists and the
//!   page renders, column for column as the web (the dividers of a long chat
//!   among them: [`crate::agent::long_chats::store`]);
//!   `ag_conversation_id_floor` keeps a deleted chat's id from being given
//!   again. A chat begun beside the chart says so ([`beside_chart`]).
//! - `ag_run`: each run's own messages as the model saw them (the user's
//!   input, the answers, the tool calls and results), replayed into later
//!   turns (agno's session store on the web;
//!   [`crate::agent::long_chats::store::past`] says which).
//! - `ag_queued_message`: what the trader sent while a chat answered
//!   ([`crate::agent::follow_ups::store`]).
//! - `ag_paused_run`: a run waiting for the trader's approval: its pending
//!   calls, its expiry, and the state a resume claims under one statement.
//!
//! Timestamps are UTC, stored `YYYY-MM-DD HH:MM:SS.ffffff` (sortable) and
//! shown with an explicit offset (D-039).

pub mod beside_chart;

use crate::agent::bots::{notice, store::Owner};
use crate::agent::check_backs;
use crate::agent::engines::pins;
use crate::agent::inbox::{self, WrotePast};
use crate::agent::routines::{self, store::reports::NOTICE as REPORT};
use crate::agent::unattended::TurnOrigin;
use crate::agent::watches;
use crate::error::Result;
use chrono::{DateTime, NaiveDateTime, Utc};
use rusqlite::types::{Type, ValueRef};
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde_json::{json, Value};

/// How a time is stored: UTC, in an order that sorts.
pub(crate) const STORED: &str = "%Y-%m-%d %H:%M:%S%.6f";

pub(crate) fn stamp(now: DateTime<Utc>) -> String {
    now.format(STORED).to_string()
}

/// A stored time, in a column of a row.
pub(crate) fn moment(r: &Row<'_>, column: usize) -> rusqlite::Result<DateTime<Utc>> {
    let text: String = r.get(column)?;
    NaiveDateTime::parse_from_str(&text, STORED)
        .map(|at| at.and_utc())
        .map_err(|e| rusqlite::Error::FromSqlConversionFailure(column, Type::Text, Box::new(e)))
}

pub(crate) fn maybe_moment(r: &Row<'_>, column: usize) -> rusqlite::Result<Option<DateTime<Utc>>> {
    match r.get_ref(column)? {
        ValueRef::Null => Ok(None),
        _ => moment(r, column).map(Some),
    }
}

/// A stored time as the web's `_iso`: ISO 8601 with `+00:00`, microseconds
/// only when there are some.
pub(crate) fn iso(stored: &str) -> Value {
    match NaiveDateTime::parse_from_str(stored, STORED) {
        Ok(t) if t.and_utc().timestamp_subsec_micros() == 0 => {
            Value::String(t.format("%Y-%m-%dT%H:%M:%S+00:00").to_string())
        }
        Ok(t) => Value::String(t.format("%Y-%m-%dT%H:%M:%S%.6f+00:00").to_string()),
        Err(_) => Value::Null,
    }
}

/// Migration `097_agent_core`.
pub fn migrate(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS ag_conversation (
            id INTEGER PRIMARY KEY,
            user_id TEXT NOT NULL,
            title TEXT,
            surface TEXT NOT NULL DEFAULT 'chat',
            agno_session_id TEXT,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS ix_ag_conversation_user_updated
            ON ag_conversation (user_id, updated_at);
        CREATE INDEX IF NOT EXISTS ix_ag_conversation_agno_session_id
            ON ag_conversation (agno_session_id);
        CREATE TABLE IF NOT EXISTS ag_message (
            id INTEGER PRIMARY KEY,
            conversation_id INTEGER NOT NULL
                REFERENCES ag_conversation (id) ON DELETE CASCADE,
            role TEXT NOT NULL,
            content TEXT NOT NULL DEFAULT '',
            tools TEXT,
            notices TEXT,
            created_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS ix_ag_message_conversation_created
            ON ag_message (conversation_id, created_at);
        CREATE TABLE IF NOT EXISTS ag_run (
            run_id TEXT PRIMARY KEY,
            conversation_id INTEGER NOT NULL
                REFERENCES ag_conversation (id) ON DELETE CASCADE,
            session_id TEXT NOT NULL,
            status TEXT NOT NULL,
            messages TEXT NOT NULL DEFAULT '[]',
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS ix_ag_run_session_created
            ON ag_run (session_id, created_at);
        CREATE TABLE IF NOT EXISTS ag_paused_run (
            run_id TEXT PRIMARY KEY,
            conversation_id INTEGER NOT NULL
                REFERENCES ag_conversation (id) ON DELETE CASCADE,
            session_id TEXT NOT NULL,
            user_id TEXT NOT NULL,
            state TEXT NOT NULL,
            pending TEXT NOT NULL,
            paused_at TEXT NOT NULL,
            expires_at TEXT NOT NULL
        );",
    )?;
    Ok(())
}

/// Migration `117_agent_chat_identity`: the bot and the model a chat
/// belongs to (none is the built-in bot, and its bot's model), and the
/// highest id a chat was ever given.
///
/// SQLite numbers a new row one above the highest id still in the table, so
/// deleting the newest chat gave its id to the next one, with whatever is
/// still written under it: the answer of a turn that was stopped, a waiting
/// approval, audit rows, the order counters (web openalgo#2749).
pub fn migrate_identity(conn: &Connection) -> Result<()> {
    use crate::db::sqlite::migrations::add_column;
    add_column(conn, "ag_conversation", "bot_id", "INTEGER")?;
    add_column(conn, "ag_conversation", "model_id", "INTEGER")?;
    conn.execute_batch(
        "CREATE INDEX IF NOT EXISTS ix_ag_conversation_bot_id ON ag_conversation (bot_id);
        CREATE TABLE IF NOT EXISTS ag_conversation_id_floor (
            id INTEGER PRIMARY KEY,
            highest INTEGER NOT NULL
        );",
    )?;
    let named: i64 = conn.query_row(
        "SELECT MAX(
            (SELECT COALESCE(MAX(id), 0) FROM ag_conversation),
            (SELECT COALESCE(MAX(conversation_id), 0) FROM ag_message),
            (SELECT COALESCE(MAX(conversation_id), 0) FROM ag_run),
            (SELECT COALESCE(MAX(conversation_id), 0) FROM ag_paused_run))",
        [],
        |r| r.get(0),
    )?;
    raise_id_floor(conn, named)
}

/// Give no chat an id up to `given` any more.
pub fn raise_id_floor(conn: &Connection, given: i64) -> Result<()> {
    conn.execute(
        "INSERT INTO ag_conversation_id_floor (id, highest) VALUES (1, ?1)
         ON CONFLICT (id) DO UPDATE SET highest = MAX(highest, ?1)",
        [given],
    )?;
    Ok(())
}

/// One conversation row.
#[derive(Debug, Clone, PartialEq)]
pub struct Conversation {
    pub id: i64,
    pub user_id: String,
    pub title: Option<String>,
    pub surface: String,
    pub session_id: Option<String>,
    /// The bot it belongs to; none is the built-in one.
    pub bot_id: Option<i64>,
    /// The model it was moved to; none follows its bot's.
    pub model_id: Option<i64>,
    /// What it is to an automation ([`routines::store::chats`]), and which.
    pub kind: Option<String>,
    pub routine_id: Option<i64>,
    /// Where it was begun, when that is not the Agent page ([`beside_chart`]).
    pub opened_on: Option<String>,
    /// Opened for its bot to set itself up in ([`crate::agent::bots::setup`]).
    pub setting_up: bool,
    pub created_at: String,
    pub updated_at: String,
}

impl Conversation {
    fn from_row(r: &Row<'_>) -> rusqlite::Result<Conversation> {
        Ok(Conversation {
            id: r.get(0)?,
            user_id: r.get(1)?,
            title: r.get(2)?,
            surface: r.get(3)?,
            session_id: r.get(4)?,
            bot_id: r.get(5)?,
            model_id: r.get(6)?,
            kind: r.get(7)?,
            routine_id: r.get(8)?,
            opened_on: r.get(9)?,
            setting_up: r.get(10)?,
            created_at: r.get(11)?,
            updated_at: r.get(12)?,
        })
    }

    /// The web's `conversation_to_dict`, without the fields of the parts
    /// the desktop does not have.
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "user_id": self.user_id,
            "title": self.title,
            "surface": self.surface,
            "agno_session_id": self.session_id,
            "bot_id": self.bot_id,
            "model_id": self.model_id,
            "kind": self.kind,
            "routine_id": self.routine_id,
            "opened_on": self.opened_on,
            "setting_up": self.setting_up,
            "created_at": iso(&self.created_at),
            "updated_at": iso(&self.updated_at),
        })
    }
}

const CONVERSATION_COLUMNS: &str = "id, user_id, title, surface, agno_session_id, bot_id, \
     model_id, kind, routine_id, opened_on, setting_up, created_at, updated_at";

/// One message row.
#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    pub id: i64,
    pub conversation_id: i64,
    pub role: String,
    pub content: String,
    pub tools: Value,
    pub notices: Value,
    /// Sent into an answer while it was written, so it began no run and
    /// carries no run options.
    pub sent_mid_turn: bool,
    /// What started the answer where the trader did not
    /// ([`TurnOrigin`]): the words are then OpenAlgo's and a bot's.
    pub origin: Option<String>,
    pub created_at: String,
}

impl Message {
    fn from_row(r: &Row<'_>) -> rusqlite::Result<Message> {
        let json_list = |s: Option<String>| -> Value {
            s.and_then(|t| serde_json::from_str::<Value>(&t).ok())
                .filter(|v| !v.is_null())
                .unwrap_or_else(|| Value::Array(Vec::new()))
        };
        Ok(Message {
            id: r.get(0)?,
            conversation_id: r.get(1)?,
            role: r.get(2)?,
            content: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
            tools: json_list(r.get(4)?),
            notices: json_list(r.get(5)?),
            sent_mid_turn: r.get(6)?,
            origin: r.get(7)?,
            created_at: r.get(8)?,
        })
    }

    /// Whether these are the trader's own words. Whoever looks for what they
    /// said asks this, and not for the role alone: a message OpenAlgo starts
    /// an answer with has the same role, and its words are a bot's.
    pub fn typed(&self) -> bool {
        self.role == "user" && self.origin.is_none()
    }

    /// Whether it carries a notice of this `kind`.
    fn has_notice(&self, kind: &str) -> bool {
        let mut notices = self.notices.as_array().into_iter().flatten();
        notices.any(|notice| notice["type"] == kind)
    }

    /// The web's `message_to_dict`.
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "conversation_id": self.conversation_id,
            "role": self.role,
            "content": self.content,
            "tools": self.tools,
            "notices": self.notices,
            "sent_mid_turn": self.sent_mid_turn,
            "origin": self.origin,
            "created_at": iso(&self.created_at),
        })
    }
}

const MESSAGE_COLUMNS: &str =
    "id, conversation_id, role, content, tools, notices, sent_mid_turn, origin, created_at";

/// A conversation to open.
#[derive(Debug, Clone)]
pub struct NewConversation {
    pub user: String,
    pub title: Option<String>,
    /// The surface it is opened on; `chart` is the panel beside the chart.
    pub surface: String,
    /// The bot it belongs to; none is the built-in one.
    pub bot_id: Option<i64>,
}

/// Open a conversation of the built-in bot's.
#[cfg(test)]
pub fn create_conversation(
    conn: &Connection,
    user: &str,
    title: Option<&str>,
    surface: &str,
    now: DateTime<Utc>,
) -> Result<Conversation> {
    let new = NewConversation {
        user: user.into(),
        title: title.filter(|t| !t.is_empty()).map(str::to_string),
        surface: surface.into(),
        bot_id: None,
    };
    let tx = crate::db::sqlite::write_transaction(conn)?;
    let opened = insert_conversation(&tx, &new, now)?;
    tx.commit()?;
    Ok(opened)
}

/// Open a conversation, numbered above every one there ever was. Inside a
/// transaction, which the caller commits.
pub fn insert_conversation(
    tx: &Connection,
    new: &NewConversation,
    now: DateTime<Utc>,
) -> Result<Conversation> {
    let ts = stamp(now);
    let (surface, opened_on) = beside_chart::stored_as(&new.surface);
    let id: i64 = tx.query_row(
        "INSERT INTO ag_conversation
             (id, user_id, title, surface, bot_id, created_at, updated_at, opened_on)
         VALUES (1 + MAX((SELECT COALESCE(MAX(highest), 0) FROM ag_conversation_id_floor),
                         (SELECT COALESCE(MAX(id), 0) FROM ag_conversation)),
                 ?1, ?2, ?3, ?4, ?5, ?5, ?6)
         RETURNING id",
        params![new.user, new.title, surface, new.bot_id, ts, opened_on],
        |r| r.get(0),
    )?;
    raise_id_floor(tx, id)?;
    Ok(Conversation {
        id,
        user_id: new.user.clone(),
        title: new.title.clone(),
        surface: surface.to_string(),
        session_id: None,
        bot_id: new.bot_id,
        model_id: None,
        kind: None,
        routine_id: None,
        opened_on: opened_on.map(str::to_string),
        setting_up: false,
        created_at: ts.clone(),
        updated_at: ts,
    })
}

/// One conversation, scoped to its owner (another's reads as absent).
pub fn get_conversation(conn: &Connection, id: i64, user: &str) -> Result<Option<Conversation>> {
    let sql = format!(
        "SELECT {} FROM ag_conversation WHERE id = ?1 AND user_id = ?2",
        CONVERSATION_COLUMNS
    );
    Ok(conn
        .query_row(&sql, params![id, user], Conversation::from_row)
        .optional()?)
}

/// Whose chat this is, and which bot's; none when it is gone.
pub fn owner_of(conn: &Connection, id: i64) -> Result<Option<Owner>> {
    let owner = |r: &Row<'_>| {
        Ok(Owner {
            user: r.get(0)?,
            bot: r.get(1)?,
        })
    };
    Ok(conn
        .query_row(
            "SELECT user_id, bot_id FROM ag_conversation WHERE id = ?1",
            [id],
            owner,
        )
        .optional()?)
}

/// Whose conversations a listing shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OfBot {
    Any,
    /// One bot's; none is the built-in one.
    One(Option<i64>),
}

/// A user's conversations, most recently updated first, on any of
/// `surfaces` (all when empty), of one bot or every one, and begun at
/// `opened_on` where that is named. The chat an automation's run answers in is
/// left out ([`crate::agent::routines`]).
pub fn list_conversations(
    conn: &Connection,
    user: &str,
    surfaces: &[String],
    bot: OfBot,
    opened_on: Option<&str>,
    limit: i64,
) -> Result<Vec<Conversation>> {
    let surface_list = serde_json::to_string(surfaces)?;
    let sql = format!(
        "SELECT {} FROM ag_conversation
         WHERE user_id = ?1 AND COALESCE(kind, '') <> 'run'
           AND (?2 = '[]' OR surface IN (SELECT value FROM json_each(?2)))
           AND (?4 OR bot_id IS ?5) AND (?6 IS NULL OR opened_on = ?6)
         ORDER BY updated_at DESC, id DESC LIMIT ?3",
        CONVERSATION_COLUMNS
    );
    let (any, bot_id) = match bot {
        OfBot::Any => (true, None),
        OfBot::One(id) => (false, id),
    };
    let mut st = conn.prepare(&sql)?;
    let rows = st
        .query_map(
            params![user, surface_list, limit, any, bot_id, opened_on],
            Conversation::from_row,
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// Rename a conversation or bind its session; `None` leaves a field alone.
pub fn update_conversation(
    conn: &Connection,
    id: i64,
    user: &str,
    title: Option<&str>,
    session_id: Option<&str>,
    now: DateTime<Utc>,
) -> Result<Option<Conversation>> {
    let n = conn.execute(
        "UPDATE ag_conversation
         SET title = COALESCE(?3, title),
             agno_session_id = COALESCE(?4, agno_session_id),
             updated_at = ?5
         WHERE id = ?1 AND user_id = ?2",
        params![id, user, title, session_id, stamp(now)],
    )?;
    if n == 0 {
        return Ok(None);
    }
    get_conversation(conn, id, user)
}

/// Move a conversation to a model of its own, or back to following with
/// none. It keeps its place in the list.
pub fn set_model(
    conn: &Connection,
    id: i64,
    user: &str,
    model_id: Option<i64>,
) -> Result<Option<Conversation>> {
    conn.execute(
        "UPDATE ag_conversation SET model_id = ?3 WHERE id = ?1 AND user_id = ?2",
        params![id, user, model_id],
    )?;
    get_conversation(conn, id, user)
}

/// Keep the model the first question of a conversation named as its own.
/// Later questions, and one in a chat that has a model, change nothing.
pub fn keep_first_model(conn: &Connection, id: i64, model_id: i64) -> Result<()> {
    conn.execute(
        "UPDATE ag_conversation SET model_id = ?2
         WHERE id = ?1 AND model_id IS NULL
           AND NOT EXISTS (SELECT 1 FROM ag_run WHERE conversation_id = ?1)",
        params![id, model_id],
    )?;
    Ok(())
}

/// Delete a conversation with all that is kept of it; false when it is not
/// the user's.
pub fn delete_conversation(conn: &Connection, id: i64, user: &str) -> Result<bool> {
    let tx = crate::db::sqlite::write_transaction(conn)?;
    let owned: Option<i64> = tx
        .query_row(
            "SELECT id FROM ag_conversation WHERE id = ?1 AND user_id = ?2",
            params![id, user],
            |r| r.get(0),
        )
        .optional()?;
    if owned.is_none() {
        return Ok(false);
    }
    delete_in(&tx, id)?;
    tx.commit()?;
    Ok(true)
}

/// Delete a conversation with its messages, waiting ones included, its runs,
/// paused runs and what waits on the trader in it, in the caller's
/// transaction.
pub fn delete_in(tx: &Connection, id: i64) -> Result<()> {
    tx.execute("DELETE FROM ag_message WHERE conversation_id = ?1", [id])?;
    tx.execute("DELETE FROM ag_run WHERE conversation_id = ?1", [id])?;
    tx.execute("DELETE FROM ag_paused_run WHERE conversation_id = ?1", [id])?;
    tx.execute(
        "DELETE FROM ag_queued_message WHERE conversation_id = ?1",
        [id],
    )?;
    crate::agent::media::store::forget_chat(tx, id)?;
    crate::agent::apps::store::forget_chat(tx, id)?;
    inbox::store::forget_chat(tx, id)?;
    routines::store::chats::forget(tx, id)?;
    check_backs::store::forget_chat(tx, id)?;
    watches::store::forget_chat(tx, id)?;
    tx.execute("DELETE FROM ag_conversation WHERE id = ?1", [id])?;
    Ok(())
}

/// A message to be stored.
#[derive(Debug, Clone, Copy)]
pub struct NewMessage<'a> {
    pub role: &'a str,
    pub content: &'a str,
    pub tools: Option<&'a Value>,
    pub notices: Option<&'a Value>,
    pub sent_mid_turn: bool,
    /// What started the answer, where the trader did not.
    pub origin: Option<TurnOrigin>,
}

/// [`insert_message`] in a transaction of its own (a test's).
#[cfg(test)]
pub fn add_message(
    conn: &Connection,
    conversation_id: i64,
    role: &str,
    content: &str,
    tools: Option<&Value>,
    notices: Option<&Value>,
    now: DateTime<Utc>,
) -> Result<Option<Message>> {
    let message = NewMessage {
        role,
        content,
        tools,
        notices,
        sent_mid_turn: false,
        origin: None,
    };
    let tx = crate::db::sqlite::write_transaction(conn)?;
    let stored = insert_message(&tx, conversation_id, &message, now)?;
    tx.commit()?;
    Ok(stored)
}

/// Append one message and move its conversation to the top, in the caller's
/// transaction; `None` when the conversation was deleted meanwhile.
pub fn insert_message(
    tx: &Connection,
    conversation_id: i64,
    message: &NewMessage<'_>,
    now: DateTime<Utc>,
) -> Result<Option<Message>> {
    let ts = stamp(now);
    let as_text = |v: Option<&Value>| v.map(Value::to_string);
    let there = tx.execute(
        "UPDATE ag_conversation SET updated_at = ?2 WHERE id = ?1",
        params![conversation_id, ts],
    )?;
    if there == 0 {
        return Ok(None);
    }
    tx.execute(
        "INSERT INTO ag_message
            (conversation_id, role, content, tools, notices, sent_mid_turn, origin, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            conversation_id,
            message.role,
            message.content,
            as_text(message.tools),
            as_text(message.notices),
            message.sent_mid_turn,
            message.origin.map(TurnOrigin::as_str),
            ts
        ],
    )?;
    Ok(Some(Message {
        id: tx.last_insert_rowid(),
        conversation_id,
        role: message.role.into(),
        content: message.content.into(),
        tools: message.tools.cloned().unwrap_or_else(|| json!([])),
        notices: message.notices.cloned().unwrap_or_else(|| json!([])),
        sent_mid_turn: message.sent_mid_turn,
        origin: message.origin.map(|o| o.as_str().to_string()),
        created_at: ts,
    }))
}

/// A conversation's newest `limit` messages, oldest first.
pub fn list_messages(conn: &Connection, conversation_id: i64, limit: i64) -> Result<Vec<Message>> {
    let sql = format!(
        "SELECT {} FROM ag_message WHERE conversation_id = ?1
         ORDER BY created_at DESC, id DESC LIMIT ?2",
        MESSAGE_COLUMNS
    );
    let mut st = conn.prepare(&sql)?;
    let mut rows = st
        .query_map(params![conversation_id, limit], Message::from_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    rows.reverse();
    Ok(rows)
}

/// What marks a message the trader wrote where others read along, in its
/// notices ([`trader_messages`]).
const AMONG_OTHERS: &str = "among_others";

/// The notice of a message that was written where others read along.
pub fn among_others() -> Value {
    json!({"type": AMONG_OTHERS})
}

/// The trader's own among a conversation's newest `limit` of them, oldest
/// first, each with whether it was sent while an answer was written.
///
/// SECURITY: a message OpenAlgo started an answer with has a bot's words, and
/// one from a place where others read along is not the trader's own word, so
/// these are there without their words: what the trader sent into that answer
/// is not taken for part of an earlier question.
pub fn trader_messages(
    conn: &Connection,
    conversation_id: i64,
    limit: i64,
) -> Result<Vec<(String, bool)>> {
    let mut st = conn.prepare(
        "SELECT IIF(origin IS NULL, content, ''), sent_mid_turn, notices FROM ag_message
         WHERE conversation_id = ?1 AND role = 'user'
         ORDER BY created_at DESC, id DESC LIMIT ?2",
    )?;
    let mut rows = st
        .query_map(params![conversation_id, limit], |r| {
            let notices: Option<String> = r.get(2)?;
            let notices = notices.and_then(|n| serde_json::from_str::<Vec<Value>>(&n).ok());
            let mut notices = notices.into_iter().flatten();
            let words = match notices.any(|n| n["type"] == AMONG_OTHERS) {
                true => String::new(),
                false => r.get(0)?,
            };
            Ok((words, r.get(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    rows.reverse();
    Ok(rows)
}

/// How many of a conversation's newest messages reach back to `message_id`,
/// as a search result opens it: `usual` when it is among those, and never
/// more than `most`.
pub fn rows_back_to(
    conn: &Connection,
    conversation_id: i64,
    message_id: i64,
    usual: i64,
    most: i64,
) -> Result<i64> {
    let since: i64 = conn.query_row(
        "SELECT COUNT(*) FROM ag_message WHERE conversation_id = ?1 AND id >= ?2",
        params![conversation_id, message_id],
        |r| r.get(0),
    )?;
    Ok(since.max(usual).min(most))
}

/// What the trader asked a paused run: the question that opened it, then
/// what they sent into its answer. The question is the one the run kept,
/// else the newest of the chat; empty when there is none.
///
/// SECURITY: only a question that opened a run comes first, for its run
/// options are the resumed run's. A message sent into an answer has none,
/// which reads as every switch on (the web's `_question_row`).
pub fn words_of_run(conn: &Connection, conversation_id: i64, run_id: &str) -> Result<Vec<Message>> {
    let sql = format!(
        "SELECT {} FROM ag_message
         WHERE conversation_id = ?1 AND role = 'user' AND id >= COALESCE(
            (SELECT m.id FROM ag_message m JOIN ag_paused_run p
                ON p.run_id = ?2 AND p.conversation_id = ?1
                AND m.id = CASE WHEN json_valid(p.pending)
                    THEN json_extract(p.pending, '$.user_message_id') END
             WHERE m.conversation_id = ?1 AND m.role = 'user' AND m.sent_mid_turn = 0),
            (SELECT MAX(id) FROM ag_message
             WHERE conversation_id = ?1 AND role = 'user' AND sent_mid_turn = 0))
         ORDER BY id",
        MESSAGE_COLUMNS
    );
    let mut st = conn.prepare(&sql)?;
    let rows = st
        .query_map(params![conversation_id, run_id], Message::from_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let sent_in = rows.iter().skip(1).take_while(|m| m.sent_mid_turn).count();
    Ok(rows.into_iter().take(1 + sent_in).collect())
}

/// What [`truncate_from`] did.
#[derive(Debug)]
pub enum Truncated {
    /// The removed rows, oldest first, and what waited there.
    Removed(Vec<Message>, WrotePast),
    /// An automation's report is among them, which is never removed: nothing
    /// was.
    ReportKept,
}

/// Remove one message and everything after it (by id).
pub fn truncate_from(
    conn: &Connection,
    conversation_id: i64,
    message_id: i64,
    now: DateTime<Utc>,
) -> Result<Truncated> {
    let tx = crate::db::sqlite::write_transaction(conn)?;
    let removed = {
        let sql = format!(
            "SELECT {} FROM ag_message WHERE conversation_id = ?1 AND id >= ?2 ORDER BY id ASC",
            MESSAGE_COLUMNS
        );
        let mut st = tx.prepare(&sql)?;
        let rows = st
            .query_map(params![conversation_id, message_id], Message::from_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows
    };
    if removed.iter().any(|m| m.has_notice(REPORT)) {
        return Ok(Truncated::ReportKept);
    }
    notice::store::unread_from(&tx, conversation_id, message_id)?;
    tx.execute(
        "DELETE FROM ag_message WHERE conversation_id = ?1 AND id >= ?2",
        params![conversation_id, message_id],
    )?;
    pins::messages_removed(&tx, conversation_id, now)?;
    let past = inbox::trader_wrote(&tx, conversation_id, now)?;
    tx.commit()?;
    Ok(Truncated::Removed(removed, past))
}

/// Start recording a run.
pub fn insert_run(
    conn: &Connection,
    run_id: &str,
    conversation_id: i64,
    session_id: &str,
    now: DateTime<Utc>,
) -> Result<()> {
    let ts = stamp(now);
    conn.execute(
        "INSERT INTO ag_run (run_id, conversation_id, session_id, status, messages, created_at, updated_at)
         VALUES (?1, ?2, ?3, 'running', '[]', ?4, ?4)
         ON CONFLICT (run_id) DO UPDATE SET status = 'running', updated_at = ?4",
        params![run_id, conversation_id, session_id, ts],
    )?;
    Ok(())
}

/// Save a run's messages and status (`running`, `paused`, `completed`,
/// `cancelled`, `error`).
pub fn save_run(
    conn: &Connection,
    run_id: &str,
    status: &str,
    messages: &str,
    now: DateTime<Utc>,
) -> Result<()> {
    conn.execute(
        "UPDATE ag_run SET status = ?2, messages = ?3, updated_at = ?4 WHERE run_id = ?1",
        params![run_id, status, messages, stamp(now)],
    )?;
    Ok(())
}

/// One run's saved messages (a paused run being resumed).
pub fn run_messages(conn: &Connection, run_id: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT messages FROM ag_run WHERE run_id = ?1",
            [run_id],
            |r| r.get(0),
        )
        .optional()?)
}

/// Forget runs (an edit truncated the turns they answered); how many went.
pub fn delete_runs(conn: &Connection, run_ids: &[String]) -> Result<usize> {
    let mut n = 0;
    for id in run_ids {
        n += conn.execute("DELETE FROM ag_run WHERE run_id = ?1", [id])?;
        conn.execute("DELETE FROM ag_paused_run WHERE run_id = ?1", [id])?;
    }
    Ok(n)
}

/// Runs a crash or quit left `running`: they never finished, so they are
/// not history. An approval that was being carried out then was given, and
/// its run is over.
pub fn close_interrupted_runs(conn: &Connection, now: DateTime<Utc>) -> Result<usize> {
    conn.execute(
        "UPDATE ag_paused_run SET state = 'done' WHERE state = 'resuming'",
        [],
    )?;
    Ok(conn.execute(
        "UPDATE ag_run SET status = 'error', updated_at = ?1 WHERE status = 'running'",
        [stamp(now)],
    )?)
}

/// A paused run as stored.
#[derive(Debug, Clone, PartialEq)]
pub struct PausedRow {
    pub run_id: String,
    pub conversation_id: i64,
    pub session_id: String,
    pub user_id: String,
    pub pending: String,
    pub paused_at: String,
    pub expires_at: String,
}

/// Record (or record again) a run that paused for approval.
pub fn save_paused(conn: &Connection, p: &PausedRow) -> Result<()> {
    conn.execute(
        "INSERT INTO ag_paused_run (run_id, conversation_id, session_id, user_id, state, pending, paused_at, expires_at)
         VALUES (?1, ?2, ?3, ?4, 'paused', ?5, ?6, ?7)
         ON CONFLICT (run_id) DO UPDATE SET state = 'paused', pending = ?5, paused_at = ?6, expires_at = ?7",
        params![
            p.run_id,
            p.conversation_id,
            p.session_id,
            p.user_id,
            p.pending,
            p.paused_at,
            p.expires_at
        ],
    )?;
    Ok(())
}

/// What a paused run keeps, and the bot its chat belongs to; `None` when
/// this user has no such run.
pub fn paused_of(
    conn: &Connection,
    run_id: &str,
    user: &str,
) -> Result<Option<(String, Option<i64>)>> {
    Ok(conn
        .query_row(
            "SELECT p.pending, c.bot_id FROM ag_paused_run p
             JOIN ag_conversation c ON c.id = p.conversation_id
             WHERE p.run_id = ?1 AND p.user_id = ?2",
            params![run_id, user],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?)
}

/// Whether the approval of a paused run was given or refused, or has ended.
pub fn was_answered(conn: &Connection, run_id: &str) -> Result<bool> {
    let sql = "SELECT EXISTS (SELECT 1 FROM ag_paused_run WHERE run_id = ?1 AND state <> 'paused')";
    Ok(conn.query_row(sql, [run_id], |r| r.get(0))?)
}

/// What a resume found.
#[derive(Debug, Clone, PartialEq)]
pub enum Claim {
    /// This resume holds the run; no other can.
    Claimed(PausedRow),
    /// The approval waited past its expiry.
    Expired,
    /// Another resume already took it, or it finished.
    AlreadyAnswered,
    /// No such paused run for this user.
    NotFound,
}

/// Claim a paused run for one resume, under one statement: the check and
/// the claim cannot be split between two approvals (the web resumed a run
/// approved from two tabs twice). In the caller's transaction, which it
/// drops to leave the run waiting.
pub fn claim_paused(
    tx: &Connection,
    run_id: &str,
    user: &str,
    now: DateTime<Utc>,
) -> Result<Claim> {
    let ts = stamp(now);
    let claimed = tx.execute(
        "UPDATE ag_paused_run SET state = 'resuming'
         WHERE run_id = ?1 AND user_id = ?2 AND state = 'paused' AND expires_at > ?3",
        params![run_id, user, ts],
    )?;
    let row = tx
        .query_row(
            "SELECT run_id, conversation_id, session_id, user_id, pending, paused_at, expires_at, state
             FROM ag_paused_run WHERE run_id = ?1 AND user_id = ?2",
            params![run_id, user],
            |r| {
                Ok((
                    PausedRow {
                        run_id: r.get(0)?,
                        conversation_id: r.get(1)?,
                        session_id: r.get(2)?,
                        user_id: r.get(3)?,
                        pending: r.get(4)?,
                        paused_at: r.get(5)?,
                        expires_at: r.get(6)?,
                    },
                    r.get::<_, String>(7)?,
                ))
            },
        )
        .optional()?;
    let claim = if claimed == 1 {
        row.map(|(p, _)| Claim::Claimed(p))
            .unwrap_or(Claim::NotFound)
    } else {
        match row {
            None => Claim::NotFound,
            // Still `paused` but not claimable: its time ran out.
            Some((_, state)) if state == "paused" => {
                tx.execute(
                    "UPDATE ag_paused_run SET state = 'expired' WHERE run_id = ?1",
                    [run_id],
                )?;
                Claim::Expired
            }
            Some((_, state)) if state == "expired" => Claim::Expired,
            Some(_) => Claim::AlreadyAnswered,
        }
    };
    Ok(claim)
}

/// The runs of a conversation whose approval still waits, oldest first.
pub fn open_approvals(
    conn: &Connection,
    conversation_id: i64,
    now: DateTime<Utc>,
) -> Result<Vec<String>> {
    let mut st = conn.prepare(
        "SELECT run_id FROM ag_paused_run
         WHERE conversation_id = ?1 AND state = 'paused' AND expires_at > ?2
         ORDER BY paused_at, run_id",
    )?;
    let rows = st
        .query_map(params![conversation_id, stamp(now)], |r| r.get(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// Whether the chat waits for the trader, so that no waiting message is
/// asked past them: an approval is open in it, or its last word is a question
/// of the model's (the web's `_answer_awaited`). A summary of the chat and an
/// automation's report in it are no word in it; a fresh start leaves the
/// question behind.
pub fn awaits_trader(conn: &Connection, conversation_id: i64, now: DateTime<Utc>) -> Result<bool> {
    if !open_approvals(conn, conversation_id, now)?.is_empty() {
        return Ok(true);
    }
    let asked = conn
        .query_row(
            "SELECT role = 'assistant' AND EXISTS (
                SELECT 1 FROM json_each(COALESCE(notices, '[]'))
                WHERE json_extract(value, '$.type') = 'question')
             FROM ag_message
             WHERE conversation_id = ?1 AND NOT (role = 'compaction' AND content <> '')
               AND NOT EXISTS (SELECT 1 FROM json_each(COALESCE(notices, '[]'))
                               WHERE json_extract(value, '$.type') = 'report')
             ORDER BY id DESC LIMIT 1",
            [conversation_id],
            |r| r.get::<_, bool>(0),
        )
        .optional()?;
    Ok(asked.unwrap_or(false))
}

/// The resume of a claimed run is over (it finished, failed or paused
/// again, which [`save_paused`] records).
pub fn release_paused(conn: &Connection, run_id: &str) -> Result<()> {
    conn.execute(
        "UPDATE ag_paused_run SET state = 'done' WHERE run_id = ?1 AND state = 'resuming'",
        [run_id],
    )?;
    Ok(())
}

/// End the approvals that wait in a chat, which the trader wrote past; the
/// runs they were for.
pub fn pass_by(conn: &Connection, conversation_id: i64) -> Result<Vec<String>> {
    let mut st = conn.prepare(
        "UPDATE ag_paused_run SET state = 'expired'
         WHERE conversation_id = ?1 AND state = 'paused' RETURNING run_id",
    )?;
    let runs = st
        .query_map([conversation_id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(runs)
}

#[cfg(test)]
mod tests;
