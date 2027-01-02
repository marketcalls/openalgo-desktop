//! The memories in `openalgo.db` (migration `128_agent_bot_memory`), column
//! for column as the web's:
//!
//! - `ag_memory`: one row for each bot of a trader, with the revision a
//!   write has to name.
//! - `ag_memory_change`: each write with the text before and after it, who
//!   made it and from which chat; [`CHANGES_KEPT`] for each bot.
//!
//! What was forgotten stays in that history until it is pruned or the bot is
//! deleted, as on the web: it is what Undo puts back. The phrases themselves
//! go to the built-in bot with the deleted bot's chats
//! ([`hand_over_forgotten`]).

use super::notes::forgotten_with;
use super::text::{first_chars, mask, quoted};
use super::State;
use crate::agent::bots::store::{exists, Owner};
use crate::agent::conversations::store::{iso, stamp};
use crate::db::sqlite::write_transaction;
use crate::error::{AppError, Result};
use chrono::{DateTime, Utc};
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde_json::{json, Value};

/// Changes kept for one bot, the newest (the web's `MEMORY_CHANGES_KEPT`).
pub const CHANGES_KEPT: i64 = 200;
/// Changes one answer shows.
const CHANGES_SHOWN: i64 = 50;
const SUMMARY_CHARS: usize = 300;

/// Migration `128_agent_bot_memory`.
pub fn migrate(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS ag_memory (
            id INTEGER PRIMARY KEY,
            user_id TEXT NOT NULL,
            bot_id INTEGER NOT NULL,
            notes TEXT NOT NULL DEFAULT '',
            archive TEXT NOT NULL DEFAULT '',
            forgotten TEXT NOT NULL DEFAULT '',
            revision INTEGER NOT NULL DEFAULT 0,
            updated_at TEXT NOT NULL,
            UNIQUE (user_id, bot_id)
        );
        CREATE TABLE IF NOT EXISTS ag_memory_change (
            id INTEGER PRIMARY KEY,
            user_id TEXT NOT NULL,
            bot_id INTEGER NOT NULL,
            at TEXT NOT NULL,
            actor TEXT NOT NULL,
            conversation_id INTEGER,
            summary TEXT NOT NULL,
            revision INTEGER NOT NULL,
            notes_before TEXT NOT NULL,
            notes_after TEXT NOT NULL,
            archive_before TEXT,
            archive_after TEXT,
            forgotten_before TEXT,
            forgotten_after TEXT
        );
        CREATE INDEX IF NOT EXISTS ix_ag_memory_change_owner
            ON ag_memory_change (user_id, bot_id, id);",
    )?;
    Ok(())
}

/// Who changed a memory, in the web's words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Actor {
    Bot,
    Person,
    Undo,
}

impl Actor {
    pub fn as_str(self) -> &'static str {
        match self {
            Actor::Bot => "bot",
            Actor::Person => "person",
            Actor::Undo => "undo",
        }
    }
}

/// What the history says about a write.
#[derive(Debug, Clone)]
pub struct Change {
    pub actor: Actor,
    pub summary: String,
    pub conversation_id: Option<i64>,
}

/// How a write ended.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Saved(State),
    /// Another write was stored first.
    Moved,
    /// The change to undo is not the latest one.
    NotLatest,
    /// The change to undo is not in this memory's history.
    NoChange,
    /// The bot was deleted meanwhile, with everything it kept.
    NoBot,
}

fn masked(state: &State) -> State {
    State {
        notes: mask(&state.notes),
        archive: mask(&state.archive),
        forgotten: mask(&state.forgotten),
        revision: state.revision,
    }
}

/// The bot's memory: empty at revision 0 before its first write.
pub fn read(conn: &Connection, owner: &Owner) -> Result<State> {
    let found = conn
        .query_row(
            "SELECT notes, archive, forgotten, revision FROM ag_memory
             WHERE user_id = ?1 AND bot_id = ?2",
            params![owner.user, owner.key()],
            |r| {
                Ok(State {
                    notes: r.get(0)?,
                    archive: r.get(1)?,
                    forgotten: r.get(2)?,
                    revision: r.get(3)?,
                })
            },
        )
        .optional()?;
    Ok(found.unwrap_or_default())
}

/// Store `state` if the memory is still at its revision, with the change.
pub fn write(
    conn: &Connection,
    owner: &Owner,
    state: &State,
    change: &Change,
    now: DateTime<Utc>,
) -> Result<Outcome> {
    let tx = write_transaction(conn)?;
    let outcome = write_in(&tx, owner, state, change, now)?;
    if matches!(outcome, Outcome::Saved(_)) {
        tx.commit()?;
    }
    Ok(outcome)
}

/// [`write`] in an open transaction.
///
/// SECURITY: this is the one place a memory is stored, so here every text is
/// masked, whoever wrote it: the model, the trader, a noticing pass, or Undo
/// putting back what an earlier version of the app had kept.
pub fn write_in(
    tx: &Transaction<'_>,
    owner: &Owner,
    state: &State,
    change: &Change,
    now: DateTime<Utc>,
) -> Result<Outcome> {
    if !exists(tx, owner)? {
        return Ok(Outcome::NoBot);
    }
    let before = masked(&read(tx, owner)?);
    if before.revision != state.revision {
        return Ok(Outcome::Moved);
    }
    let after = State {
        revision: state.revision + 1,
        ..masked(state)
    };
    let at = stamp(now);
    tx.execute(
        "INSERT INTO ag_memory (user_id, bot_id, notes, archive, forgotten, revision, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT (user_id, bot_id) DO UPDATE SET
             notes = ?3, archive = ?4, forgotten = ?5, revision = ?6, updated_at = ?7",
        params![
            owner.user,
            owner.key(),
            after.notes,
            after.archive,
            after.forgotten,
            after.revision,
            at
        ],
    )?;
    let changed = |a: &String, b: &String| (a != b).then(|| (a.clone(), b.clone())).unzip();
    let (archive_before, archive_after) = changed(&before.archive, &after.archive);
    let (forgotten_before, forgotten_after) = changed(&before.forgotten, &after.forgotten);
    tx.execute(
        "INSERT INTO ag_memory_change (user_id, bot_id, at, actor, conversation_id, summary,
             revision, notes_before, notes_after, archive_before, archive_after,
             forgotten_before, forgotten_after)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
        params![
            owner.user,
            owner.key(),
            at,
            change.actor.as_str(),
            change.conversation_id,
            first_chars(&mask(&change.summary), SUMMARY_CHARS),
            after.revision,
            before.notes,
            after.notes,
            archive_before,
            archive_after,
            forgotten_before,
            forgotten_after
        ],
    )?;
    tx.execute(
        "DELETE FROM ag_memory_change WHERE user_id = ?1 AND bot_id = ?2 AND id NOT IN (
             SELECT id FROM ag_memory_change WHERE user_id = ?1 AND bot_id = ?2
             ORDER BY id DESC LIMIT ?3)",
        params![owner.user, owner.key(), CHANGES_KEPT],
    )?;
    Ok(Outcome::Saved(after))
}

/// Put the memory back as it was before its latest change, when that is
/// `change` and the memory is still at `revision`.
pub fn undo(
    conn: &Connection,
    owner: &Owner,
    change: i64,
    revision: i64,
    now: DateTime<Utc>,
) -> Result<Outcome> {
    let tx = write_transaction(conn)?;
    let kept = tx
        .query_row(
            "SELECT revision, summary, notes_before, archive_before, forgotten_before
             FROM ag_memory_change WHERE id = ?1 AND user_id = ?2 AND bot_id = ?3",
            params![change, owner.user, owner.key()],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, Option<String>>(4)?,
                ))
            },
        )
        .optional()?;
    let Some((changed_at, summary, notes, archive, forgotten)) = kept else {
        return Ok(Outcome::NoChange);
    };
    let current = read(&tx, owner)?;
    if current.revision != revision {
        return Ok(Outcome::Moved);
    }
    if changed_at != current.revision {
        return Ok(Outcome::NotLatest);
    }
    let restored = State {
        notes,
        archive: archive.unwrap_or(current.archive),
        forgotten: forgotten.unwrap_or(current.forgotten),
        revision,
    };
    let undone = Change {
        actor: Actor::Undo,
        summary: format!("Undid: {}", summary),
        conversation_id: None,
    };
    let outcome = write_in(&tx, owner, &restored, &undone, now)?;
    if matches!(outcome, Outcome::Saved(_)) {
        tx.commit()?;
    }
    Ok(outcome)
}

/// Whether every write between the revisions `since` and `until` was the
/// bot's own. Not when the history no longer tells of each of them.
pub fn only_by_bot(conn: &Connection, owner: &Owner, since: i64, until: i64) -> Result<bool> {
    let by_bot: i64 = conn.query_row(
        "SELECT COUNT(*) FROM ag_memory_change WHERE user_id = ?1 AND bot_id = ?2
             AND revision > ?3 AND revision <= ?4 AND actor = ?5",
        params![owner.user, owner.key(), since, until, Actor::Bot.as_str()],
        |r| r.get(0),
    )?;
    Ok(by_bot == until - since)
}

/// The bot's memory writes, newest first, as the page reads them.
pub fn changes(conn: &Connection, owner: &Owner) -> Result<Vec<Value>> {
    let mut rows = conn.prepare(
        "SELECT id, at, actor, conversation_id, summary, revision FROM ag_memory_change
         WHERE user_id = ?1 AND bot_id = ?2 ORDER BY id DESC LIMIT ?3",
    )?;
    let found = rows
        .query_map(params![owner.user, owner.key(), CHANGES_SHOWN], |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "at": iso(&r.get::<_, String>(1)?),
                "actor": r.get::<_, String>(2)?,
                "conversation_id": r.get::<_, Option<i64>>(3)?,
                "summary": r.get::<_, String>(4)?,
                "revision": r.get::<_, i64>(5)?,
            }))
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(found)
}

/// Give the built-in bot what `left` was asked to forget, in the transaction
/// that gives it the chats of `left`.
///
/// SECURITY: those chats are searched by the built-in bot from now on, and a
/// forgotten phrase would be found again there (the web drops the list with
/// the bot).
pub fn hand_over_forgotten(tx: &Transaction<'_>, left: &Owner, now: DateTime<Utc>) -> Result<()> {
    let builtin = Owner {
        user: left.user.clone(),
        bot: None,
    };
    let kept = read(tx, &builtin)?;
    let Some((forgotten, added)) = forgotten_with(&kept, &read(tx, left)?) else {
        return Ok(());
    };
    let phrases: Vec<String> = added.iter().map(|p| quoted(p)).collect();
    let change = Change {
        actor: Actor::Person,
        summary: format!(
            "Still forgotten after its bot was deleted: {}",
            phrases.join(", ")
        ),
        conversation_id: None,
    };
    match write_in(tx, &builtin, &State { forgotten, ..kept }, &change, now)? {
        Outcome::Saved(_) => Ok(()),
        // Read in this transaction, so nothing came between; were it lost,
        // the bot would not be deleted either.
        other => Err(AppError::Internal(format!(
            "What a deleted agent bot forgot was not handed over: {:?}",
            other
        ))),
    }
}

/// Remove the list of a bot's changes, which then cannot be undone. Each holds
/// the whole notes before and after it, so a text the trader had forgotten
/// stays in the others when only one of them goes.
pub fn clear_changes(conn: &Connection, owner: &Owner) -> Result<()> {
    conn.execute(
        "DELETE FROM ag_memory_change WHERE user_id = ?1 AND bot_id = ?2",
        params![owner.user, owner.key()],
    )?;
    Ok(())
}

/// Remove a deleted bot's memory with its history.
pub fn delete(conn: &Connection, owner: &Owner) -> Result<()> {
    conn.execute(
        "DELETE FROM ag_memory WHERE user_id = ?1 AND bot_id = ?2",
        params![owner.user, owner.key()],
    )?;
    clear_changes(conn, owner)
}
