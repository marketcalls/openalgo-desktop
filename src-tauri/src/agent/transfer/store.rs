//! What an export reads and an import writes (the web's
//! `database/agent_transfer_db.py`), in `openalgo.db` (migration
//! `157_agent_transfer`):
//!
//! - `ag_transfer`: each file the trader imported, by its digest, and the bot
//!   here each of its bots went into. The same file goes there again.
//! - `ag_imported_call`: the journal of a bot on another OpenAlgo. Apart from
//!   the audit trail on purpose: the trail says what ran **here**, and the
//!   limits on orders count its rows.
//! - `ag_from_file` (the desktop's own): the bots that hold notes, skills or
//!   instructions from a file ([`crate::agent::bots::lasting`]).

use super::package::{Call, MAX_CALLS};
use crate::agent::bots::store::Owner;
use crate::agent::conversations::store::{stamp, STORED};
use crate::error::Result;
use chrono::{DateTime, NaiveDateTime, Utc};
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};

/// Migration `157_agent_transfer`.
pub fn migrate(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS ag_transfer (
            id INTEGER PRIMARY KEY,
            user_id TEXT NOT NULL,
            sha256 TEXT NOT NULL,
            kind TEXT NOT NULL,
            label TEXT NOT NULL DEFAULT '',
            bots TEXT,
            counts TEXT,
            imported_at TEXT NOT NULL,
            UNIQUE (user_id, sha256)
        );
        CREATE TABLE IF NOT EXISTS ag_imported_call (
            id INTEGER PRIMARY KEY,
            user_id TEXT NOT NULL,
            bot_id INTEGER,
            at TEXT NOT NULL,
            tool TEXT NOT NULL,
            line TEXT NOT NULL DEFAULT '',
            outcome TEXT NOT NULL,
            paper INTEGER,
            order_ids TEXT,
            chat TEXT,
            transfer_id INTEGER
        );
        CREATE INDEX IF NOT EXISTS ix_ag_imported_call_owner_at
            ON ag_imported_call (user_id, bot_id, at);
        CREATE TABLE IF NOT EXISTS ag_from_file (
            user_id TEXT NOT NULL,
            bot_id INTEGER NOT NULL,
            since TEXT NOT NULL,
            PRIMARY KEY (user_id, bot_id)
        );",
    )?;
    Ok(())
}

/// A stored time; the epoch for one that cannot be read.
pub fn time_of(stored: &str) -> DateTime<Utc> {
    NaiveDateTime::parse_from_str(stored, STORED)
        .map(|at| at.and_utc())
        .unwrap_or_default()
}

/// The bot holds something from a file, for good.
pub fn mark_from_file(conn: &Connection, owner: &Owner, now: DateTime<Utc>) -> Result<()> {
    conn.execute(
        "INSERT OR IGNORE INTO ag_from_file (user_id, bot_id, since) VALUES (?1, ?2, ?3)",
        params![owner.user, owner.key(), stamp(now)],
    )?;
    Ok(())
}

/// Whether the bot holds notes, skills, instructions or automations from a file.
pub fn is_from_file(conn: &Connection, owner: &Owner) -> Result<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM ag_from_file WHERE user_id = ?1 AND bot_id = ?2)",
        params![owner.user, owner.key()],
        |r| r.get(0),
    )?)
}

/// A bot is deleted, while its chats are still its own: its imported calls go
/// to the built-in bot, as what it did here does, and its mark goes with it.
///
/// SECURITY: its chats go there as well, with answers that had the file's
/// text in their prompt, so each counts from then on as one that has read
/// text from outside ([`crate::agent::bots::lasting`]).
pub fn bot_deleted(conn: &Connection, owner: &Owner) -> Result<()> {
    conn.execute(
        "UPDATE ag_conversation SET read_outside = 1
         WHERE user_id = ?1 AND bot_id = ?2 AND EXISTS
             (SELECT 1 FROM ag_from_file WHERE user_id = ?1 AND bot_id = ?2)",
        params![owner.user, owner.key()],
    )?;
    conn.execute(
        "UPDATE ag_imported_call SET bot_id = NULL WHERE user_id = ?1 AND bot_id IS ?2",
        params![owner.user, owner.bot],
    )?;
    conn.execute(
        "DELETE FROM ag_from_file WHERE user_id = ?1 AND bot_id = ?2",
        params![owner.user, owner.key()],
    )?;
    Ok(())
}

/// One imported call with its row's number.
pub struct Imported {
    pub id: i64,
    /// As stored.
    pub at: String,
    pub call: Call,
}

fn imported(r: &Row<'_>) -> rusqlite::Result<Imported> {
    let at: String = r.get(1)?;
    let order_ids: Option<String> = r.get(6)?;
    Ok(Imported {
        id: r.get(0)?,
        call: Call {
            at: time_of(&at),
            tool: r.get(2)?,
            line: r.get(3)?,
            outcome: r.get(4)?,
            sandbox: r.get(5)?,
            order_ids: order_ids
                .and_then(|ids| serde_json::from_str(&ids).ok())
                .unwrap_or_default(),
            chat: r.get(7)?,
        },
        at,
    })
}

/// A bot's imported calls stored from `from` and before `until`, the oldest
/// `most` of them, oldest first.
pub fn imported_calls(
    conn: &Connection,
    owner: &Owner,
    from: &str,
    until: &str,
    most: usize,
) -> Result<Vec<Imported>> {
    let mut rows = conn.prepare(
        "SELECT id, at, tool, line, outcome, paper, order_ids, chat FROM ag_imported_call
         WHERE user_id = ?1 AND bot_id IS ?2 AND at >= ?3 AND at < ?4 ORDER BY at, id LIMIT ?5",
    )?;
    let found = rows
        .query_map(
            params![owner.user, owner.bot, from, until, most as i64],
            imported,
        )?
        .collect::<rusqlite::Result<_>>()?;
    Ok(found)
}

/// Add `calls` to a bot's journal as imported.
pub fn add_calls(conn: &Connection, owner: &Owner, calls: &[&Call], transfer: i64) -> Result<()> {
    let mut insert = conn.prepare(
        "INSERT INTO ag_imported_call
             (user_id, bot_id, at, tool, line, outcome, paper, order_ids, chat, transfer_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
    )?;
    for call in calls {
        insert.execute(params![
            owner.user,
            owner.bot,
            stamp(call.at),
            call.tool,
            call.line,
            call.outcome,
            call.sandbox,
            json!(call.order_ids).to_string(),
            call.chat,
            transfer,
        ])?;
    }
    Ok(())
}

/// The stored time and the tool of each call in a bot's journal, its own and
/// the imported ones: what finds a call that is here already.
pub fn call_keys(
    conn: &Connection,
    logs: &Connection,
    owner: &Owner,
) -> Result<HashSet<(String, String)>> {
    let mut found = HashSet::new();
    let brought = "SELECT at, tool FROM ag_imported_call WHERE user_id = ?1 AND bot_id IS ?2
                   ORDER BY at DESC LIMIT ?3";
    let own = "SELECT ts, tool FROM ag_audit WHERE user_id = ?1 AND bot_id IS ?2
                   AND phase IN ('result', 'decision') ORDER BY ts DESC LIMIT ?3";
    // Twice what a file holds, so a file made here finds all of its own.
    let most = (2 * MAX_CALLS) as i64;
    for (db, sql) in [(conn, brought), (logs, own)] {
        let mut rows = db.prepare(sql)?;
        let keys = rows.query_map(params![owner.user, owner.bot, most], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
        for key in keys {
            found.insert(key?);
        }
    }
    Ok(found)
}

/// The title and the stored start of each of a bot's chats: what finds a
/// chat that is here already.
pub fn chat_keys(conn: &Connection, owner: &Owner) -> Result<HashSet<(Option<String>, String)>> {
    let mut rows = conn.prepare(
        "SELECT title, created_at FROM ag_conversation WHERE user_id = ?1 AND bot_id IS ?2",
    )?;
    let found = rows
        .query_map(params![owner.user, owner.bot], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(found)
}

/// A chat an export carries.
pub struct ChatHead {
    pub id: i64,
    pub title: Option<String>,
    pub surface: String,
    pub created_at: String,
}

/// A bot's newest `most` chats, newest first. The chat a run of an automation
/// worked in is left out, as what came of it is in the chat it reported into.
pub fn newest_chats(conn: &Connection, owner: &Owner, most: usize) -> Result<Vec<ChatHead>> {
    let mut rows = conn.prepare(
        "SELECT id, title, surface, created_at FROM ag_conversation
         WHERE user_id = ?1 AND bot_id IS ?2 AND kind IS NOT 'run' ORDER BY id DESC LIMIT ?3",
    )?;
    let found = rows
        .query_map(params![owner.user, owner.bot, most as i64], |r| {
            Ok(ChatHead {
                id: r.get(0)?,
                title: r.get(1)?,
                surface: r.get(2)?,
                created_at: r.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(found)
}

/// How many chats an export would carry, their messages, and about how many
/// bytes those are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ChatTotals {
    pub chats: i64,
    pub messages: i64,
    pub bytes: i64,
}

impl ChatTotals {
    pub fn to_json(self) -> Value {
        json!({"count": self.chats, "messages": self.messages, "bytes": self.bytes})
    }
}

/// The chats of one bot, or of all of them for none.
pub fn chat_totals(conn: &Connection, user: &str, owner: Option<&Owner>) -> Result<ChatTotals> {
    let (every, bot) = (owner.is_none(), owner.and_then(|o| o.bot));
    Ok(conn.query_row(
        "SELECT COUNT(DISTINCT c.id), COUNT(m.id),
                COALESCE(SUM(LENGTH(CAST(m.content AS BLOB)) + COALESCE(LENGTH(CAST(m.tools AS BLOB)), 0)), 0)
         FROM ag_conversation c LEFT JOIN ag_message m ON m.conversation_id = c.id
         WHERE c.user_id = ?1 AND (?2 OR c.bot_id IS ?3) AND c.kind IS NOT 'run'",
        params![user, every, bot],
        |r| {
            Ok(ChatTotals {
                chats: r.get(0)?,
                messages: r.get(1)?,
                bytes: r.get(2)?,
            })
        },
    )?)
}

/// A chat is as it came from a file: text from outside, already looked
/// through for facts, and last written when it was there.
pub fn settle_chat(conn: &Connection, chat: i64, created_at: DateTime<Utc>) -> Result<()> {
    conn.execute(
        "UPDATE ag_conversation SET read_outside = 1, created_at = ?2,
             noticed_through = COALESCE(
                 (SELECT MAX(id) FROM ag_message WHERE conversation_id = ?1), noticed_through)
         WHERE id = ?1",
        params![chat, stamp(created_at)],
    )?;
    Ok(())
}

/// The bots an earlier import of the same file went into, by their key in
/// the file; the built-in bot is 0.
pub type Went = BTreeMap<String, i64>;

/// The earlier import of the file with this digest.
pub fn earlier(conn: &Connection, user: &str, sha256: &str) -> Result<Option<Went>> {
    let bots: Option<Option<String>> = conn
        .query_row(
            "SELECT bots FROM ag_transfer WHERE user_id = ?1 AND sha256 = ?2",
            [user, sha256],
            |r| r.get(0),
        )
        .optional()?;
    Ok(bots.map(|bots| {
        bots.and_then(|b| serde_json::from_str(&b).ok())
            .unwrap_or_default()
    }))
}

/// The row of a file that is being imported.
pub struct Ledger<'a> {
    pub user: &'a str,
    pub sha256: &'a str,
    pub kind: &'a str,
    pub label: &'a str,
}

/// Open the file's row, or find the one it has; its number.
pub fn open_ledger(conn: &Connection, file: &Ledger<'_>, now: DateTime<Utc>) -> Result<i64> {
    Ok(conn.query_row(
        "INSERT INTO ag_transfer (user_id, sha256, kind, label, imported_at)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (user_id, sha256) DO UPDATE SET imported_at = excluded.imported_at
         RETURNING id",
        params![file.user, file.sha256, file.kind, file.label, stamp(now)],
        |r| r.get(0),
    )?)
}

/// Where its bots went and what was added.
pub fn close_ledger(conn: &Connection, id: i64, went: &Went, counts: &Value) -> Result<()> {
    conn.execute(
        "UPDATE ag_transfer SET bots = ?2, counts = ?3 WHERE id = ?1",
        params![id, json!(went).to_string(), counts.to_string()],
    )?;
    Ok(())
}
