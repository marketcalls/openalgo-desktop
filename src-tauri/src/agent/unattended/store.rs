//! What the chat's tables hold of answers OpenAlgo starts itself (migration
//! `150_agent_unattended`): the origin of a message, which is none for the
//! trader's own.

use super::Opening;
use crate::agent::conversations::store::{insert_message, open_approvals, NewMessage};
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
    /// An approval is open in the chat: no answer starts past it.
    WaitsForTrader,
    NoChat,
}

/// Store the message an answer is started with, unless an approval is open in
/// its chat: both in one transaction, since the chat is held for the answer
/// by then and no other can come up in it.
pub fn open(
    conn: &Connection,
    opening: &Opening,
    notices: Option<&Value>,
    now: DateTime<Utc>,
) -> Result<Opened> {
    let tx = crate::db::sqlite::write_transaction(conn)?;
    if !open_approvals(&tx, opening.conversation, now)?.is_empty() {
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

/// The approvals that wait, and what each run keeps.
pub fn paused(conn: &Connection) -> Result<Vec<(String, String)>> {
    let mut rows =
        conn.prepare("SELECT run_id, pending FROM ag_paused_run WHERE state = 'paused'")?;
    let found = rows
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(found)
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
