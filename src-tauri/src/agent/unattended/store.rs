//! What the chat's tables hold of answers OpenAlgo starts itself (migration
//! `150_agent_unattended`): the origin of a message, which is none for the
//! trader's own.

use super::Opening;
use crate::agent::bots::lasting::remember_outside;
use crate::agent::conversations::store::{awaits_trader, insert_message, NewMessage};
use crate::db::sqlite::migrations::add_column;
use crate::error::Result;
use chrono::{DateTime, Utc};
use rusqlite::{Connection, OptionalExtension};
use serde_json::Value;

/// Migration `150_agent_unattended`.
pub fn migrate(conn: &Connection) -> Result<()> {
    add_column(conn, "ag_message", "origin", "TEXT")
}

/// What became of a message that was to start an answer.
#[derive(Debug, PartialEq, Eq)]
pub enum Opened {
    /// It is the chat's newest message, with this id.
    Stored(i64),
    /// An approval is open in the chat, or it ends with a question to the
    /// trader: no answer starts past either, as none of theirs that waits
    /// does ([`awaits_trader`]). What they answer would be read as the answer
    /// to something else.
    WaitsForTrader,
    NoChat,
}

/// Store the message an answer is started with, unless its chat waits for
/// the trader: both in one transaction, since the chat is held for the answer
/// by then and nothing else can come up in it. A chat whose message carries
/// text from outside has read it from here on, before the model does.
pub fn open(
    conn: &Connection,
    opening: &Opening,
    notices: Option<&Value>,
    now: DateTime<Utc>,
) -> Result<Opened> {
    let tx = crate::db::sqlite::write_transaction(conn)?;
    if awaits_trader(&tx, opening.conversation, now)? {
        return Ok(Opened::WaitsForTrader);
    }
    let row = NewMessage {
        role: "user",
        content: &opening.message,
        tools: None,
        notices,
        sent_mid_turn: false,
        origin: Some(opening.started_for.origin),
    };
    let Some(stored) = insert_message(&tx, opening.conversation, &row, now)? else {
        return Ok(Opened::NoChat);
    };
    if opening.carries_outside {
        remember_outside(&tx, opening.conversation)?;
    }
    tx.commit()?;
    Ok(Opened::Stored(stored.id))
}

/// The last message the trader typed in a chat: the words an answer nobody
/// asked for may search with. Empty when there is none, which leaves the web
/// tools nothing to send.
pub fn last_typed(conn: &Connection, conversation: i64) -> Result<String> {
    let said = conn
        .query_row(
            "SELECT content FROM ag_message
             WHERE conversation_id = ?1 AND role = 'user' AND origin IS NULL
             ORDER BY id DESC LIMIT 1",
            [conversation],
            |r| r.get(0),
        )
        .optional()?;
    Ok(said.unwrap_or_default())
}

/// An approval that waits, and what its run keeps.
pub struct Waiting {
    pub run_id: String,
    pub pending: String,
    pub expires_at: String,
}

/// The approvals that wait, those whose time is over included.
pub fn paused(conn: &Connection) -> Result<Vec<Waiting>> {
    let mut rows = conn
        .prepare("SELECT run_id, pending, expires_at FROM ag_paused_run WHERE state = 'paused'")?;
    let found = rows
        .query_map([], |r| {
            Ok(Waiting {
                run_id: r.get(0)?,
                pending: r.get(1)?,
                expires_at: r.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(found)
}

/// The state of a run's approval; none when it never asked for one.
pub fn state_of(conn: &Connection, run_id: &str) -> Result<Option<String>> {
    let state = "SELECT state FROM ag_paused_run WHERE run_id = ?1";
    Ok(conn.query_row(state, [run_id], |r| r.get(0)).optional()?)
}

/// End an approval that is in `state`: `paused` while nobody has given it,
/// `resuming` for whoever has claimed it. False when it is in another by now.
pub fn expire(conn: &Connection, run_id: &str, state: &str) -> Result<bool> {
    let ended = conn.execute(
        "UPDATE ag_paused_run SET state = 'expired' WHERE run_id = ?1 AND state = ?2",
        [run_id, state],
    )?;
    Ok(ended == 1)
}
