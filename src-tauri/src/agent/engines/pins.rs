//! What a chat runs on, and the engine's own record of it (`ag_engine_session`,
//! the web's table and names).
//!
//! A chat is an engine's, or an API model's, for its whole life: neither can
//! read what the other one keeps. Its first answer by an engine pins it. An
//! engine goes on from its own record of the chat (`engine_session_id`), which
//! removing messages takes away; the generation tells an answer that was
//! running meanwhile that its record is no longer the chat's.
//!
//! `owed_run` is the run whose approval the engine has asked for and not yet
//! heard of (`owed`).

use super::title;
use crate::agent::conversations::store::stamp;
use crate::agent::routines::store::reports::NOTICE as REPORT;
use crate::error::Result;
use chrono::{DateTime, Utc};
use rusqlite::{params, Connection, OptionalExtension};

pub fn migrate(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS ag_engine (
            kind TEXT PRIMARY KEY,
            enabled INTEGER NOT NULL DEFAULT 0,
            cli_path TEXT,
            confinement TEXT NOT NULL DEFAULT 'untested',
            confinement_reason TEXT,
            confined_fingerprint TEXT,
            confined_at TEXT,
            tested_at INTEGER,
            test_result TEXT,
            test_message TEXT,
            test_version TEXT,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS ag_engine_session (
            conversation_id INTEGER PRIMARY KEY
                REFERENCES ag_conversation (id) ON DELETE CASCADE,
            engine_kind TEXT NOT NULL,
            engine_session_id TEXT,
            generation INTEGER NOT NULL DEFAULT 0,
            owed_run TEXT,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );",
    )?;
    Ok(())
}

/// The engine a chat runs on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pin {
    pub kind: String,
    /// The engine's own record to go on from.
    pub session: Option<String>,
    pub generation: i64,
    pub owed_run: Option<String>,
}

impl Pin {
    /// Of a chat an engine has not answered in yet.
    #[cfg(feature = "desktop")]
    pub fn new(kind: &str) -> Self {
        Self {
            kind: kind.into(),
            session: None,
            generation: 0,
            owed_run: None,
        }
    }
}

pub fn of(conn: &Connection, chat: i64) -> Result<Option<Pin>> {
    let sql = "SELECT engine_kind, engine_session_id, generation, owed_run
               FROM ag_engine_session WHERE conversation_id = ?1";
    let read = |r: &rusqlite::Row<'_>| {
        Ok(Pin {
            kind: r.get(0)?,
            session: r.get(1)?,
            generation: r.get(2)?,
            owed_run: r.get(3)?,
        })
    };
    Ok(conn.query_row(sql, [chat], read).optional()?)
}

/// Why a turn on `wanted` (none: an API model) is not asked in this chat.
pub fn refusal(conn: &Connection, chat: i64, wanted: Option<&str>) -> Result<Option<String>> {
    let pinned = of(conn, chat)?.map(|pin| pin.kind);
    if pinned.as_deref() == wanted || (pinned.is_none() && !has_turns(conn, chat)?) {
        return Ok(None);
    }
    let named = |kind: Option<&str>| kind.map_or("API models", title);
    Ok(Some(format!(
        "This conversation runs on {}. Start a new conversation to use {}.",
        named(pinned.as_deref()),
        named(wanted)
    )))
}

/// Whether a model was asked or has answered in the chat. An automation's
/// report is information there and no turn.
fn has_turns(conn: &Connection, chat: i64) -> Result<bool> {
    let sql = "SELECT EXISTS (SELECT 1 FROM ag_message
                WHERE conversation_id = ?1
                  AND (role = 'user' OR (role = 'assistant' AND NOT EXISTS
                       (SELECT 1 FROM json_each(COALESCE(notices, '[]')) AS notice
                        WHERE notice.value ->> 'type' = ?2))))";
    Ok(conn.query_row(sql, params![chat, REPORT], |r| r.get(0))?)
}

/// Pin the chat to `kind`, unless it is pinned.
#[cfg(feature = "desktop")]
pub fn pin(conn: &Connection, chat: i64, kind: &str, now: DateTime<Utc>) -> Result<()> {
    conn.execute(
        "INSERT INTO ag_engine_session (conversation_id, engine_kind, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?3) ON CONFLICT (conversation_id) DO NOTHING",
        params![chat, kind, stamp(now)],
    )?;
    Ok(())
}

/// Keep the engine's record of the chat, unless messages were removed since
/// `generation` was read.
#[cfg(feature = "desktop")]
pub fn keep_session(
    conn: &Connection,
    chat: i64,
    generation: i64,
    session: &str,
    now: DateTime<Utc>,
) -> Result<()> {
    conn.execute(
        "UPDATE ag_engine_session SET engine_session_id = ?3, updated_at = ?4
         WHERE conversation_id = ?1 AND generation = ?2",
        params![chat, generation, session, stamp(now)],
    )?;
    Ok(())
}

/// The engine has lost its record of the chat.
#[cfg(feature = "desktop")]
pub fn lose_session(
    conn: &Connection,
    chat: i64,
    generation: i64,
    now: DateTime<Utc>,
) -> Result<()> {
    conn.execute(
        "UPDATE ag_engine_session SET engine_session_id = NULL, updated_at = ?3
         WHERE conversation_id = ?1 AND generation = ?2",
        params![chat, generation, stamp(now)],
    )?;
    Ok(())
}

/// Messages were removed, or are not read any more: what the engine remembers is not this chat any
/// more. In the caller's transaction.
pub fn messages_removed(conn: &Connection, chat: i64, now: DateTime<Utc>) -> Result<()> {
    conn.execute(
        "UPDATE ag_engine_session SET engine_session_id = NULL, owed_run = NULL,
            generation = generation + 1, updated_at = ?2 WHERE conversation_id = ?1",
        params![chat, stamp(now)],
    )?;
    Ok(())
}

#[cfg(feature = "desktop")]
mod owed;
#[cfg(feature = "desktop")]
pub use owed::{outcomes, owe, owed, told, Outcome};

#[cfg(all(test, feature = "desktop"))]
mod tests;
