//! What a chat's media is, in the database (`ag_media`), beside its files
//! ([`super::file`]). A file is reached only through its row, and a row only
//! with its chat: deleting the chat or resetting the account deletes the rows
//! in the same transaction and the files after it. What a stop in between
//! leaves behind goes at the next start ([`sweep`]).

use super::file::{self, Part};
use super::found::{by_name, MediaType};
use super::Why;
use crate::agent::conversations::store::stamp;
use crate::db::sqlite::write_transaction;
use crate::error::Result;
use crate::state::AppState;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The most items one chat keeps.
pub const MAX_PER_CHAT: i64 = 200;
/// The most bytes every chat together keeps.
pub const MAX_BYTES: i64 = 2 * 1024 * 1024 * 1024;

pub fn migrate(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS ag_media (
            id TEXT PRIMARY KEY,
            conversation_id INTEGER NOT NULL
                REFERENCES ag_conversation (id) ON DELETE CASCADE,
            mime TEXT NOT NULL,
            bytes INTEGER NOT NULL,
            alt TEXT NOT NULL,
            source TEXT NOT NULL,
            created_at TEXT NOT NULL,
            UNIQUE (conversation_id, source)
        );",
    )?;
    Ok(())
}

/// One item that is kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kept {
    pub id: String,
    pub media: &'static MediaType,
    pub bytes: i64,
    /// Its description.
    pub alt: String,
}

impl Kept {
    pub fn path(&self, data_dir: &Path, chat: i64) -> PathBuf {
        file::path(data_dir, chat, &self.id, self.media.ending)
    }

    /// What it is called once it is outside OpenAlgo.
    pub fn name(&self) -> String {
        let (kind, ending) = (self.media.kind.as_str(), self.media.ending);
        let id: String = self.id.chars().take(8).collect();
        format!("openalgo-{}-{}.{}", kind, id, ending)
    }
}

/// An item about to be kept.
pub struct New {
    pub id: String,
    pub chat: i64,
    pub media: &'static MediaType,
    pub alt: String,
    /// What it came from, hashed: the same one is not fetched twice.
    pub source: String,
}

const BY_ID: &str =
    "SELECT id, mime, bytes, alt FROM ag_media WHERE conversation_id = ?1 AND id = ?2";
const BY_SOURCE: &str =
    "SELECT id, mime, bytes, alt FROM ag_media WHERE conversation_id = ?1 AND source = ?2";

fn one(conn: &Connection, sql: &str, chat: i64, is: &str) -> Result<Option<Kept>> {
    let row = conn
        .query_row(sql, params![chat, is], |r| {
            let (id, bytes, alt): (String, i64, String) = (r.get(0)?, r.get(2)?, r.get(3)?);
            Ok((id, r.get::<_, String>(1)?, bytes, alt))
        })
        .optional()?;
    Ok(row.and_then(|(id, mime, bytes, alt)| {
        Some(Kept {
            id,
            media: by_name(&mime)?,
            bytes,
            alt,
        })
    }))
}

/// The item kept under `id` in a chat, already known to be the caller's.
pub fn find(conn: &Connection, chat: i64, id: &str) -> Result<Option<Kept>> {
    match file::is_id(id) {
        true => one(conn, BY_ID, chat, id),
        false => Ok(None),
    }
}

/// Why a chat can keep nothing more.
fn full(conn: &Connection, chat: i64, bytes: i64) -> Result<Option<Why>> {
    let count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM ag_media WHERE conversation_id = ?1",
        [chat],
        |r| r.get(0),
    )?;
    let all: i64 = conn.query_row("SELECT COALESCE(SUM(bytes), 0) FROM ag_media", [], |r| {
        r.get(0)
    })?;
    Ok(if count >= MAX_PER_CHAT {
        Some(Why::ChatFull)
    } else if all.saturating_add(bytes) > MAX_BYTES {
        Some(Why::StoreFull)
    } else {
        None
    })
}

/// Before anything is fetched: the item from `source` this chat has already,
/// or why it can have no other.
pub fn before(
    app: &AppState,
    chat: i64,
    source: &str,
) -> Result<std::result::Result<Option<Kept>, Why>> {
    let conn = app.sqlite.conn()?;
    if let Some(kept) = one(&conn, BY_SOURCE, chat, source)? {
        if kept.path(&app.data_dir, chat).is_file() {
            return Ok(Ok(Some(kept)));
        }
        conn.execute("DELETE FROM ag_media WHERE id = ?1", [&kept.id])?;
    }
    Ok(full(&conn, chat, 0)?.map_or(Ok(None), Err))
}

/// Keep a file that is whole, unless its chat was deleted or filled up
/// meanwhile. The row and the file's name go together.
pub fn add(app: &AppState, new: New, part: Part) -> Result<std::result::Result<Kept, Why>> {
    let conn = app.sqlite.conn()?;
    let tx = write_transaction(&conn)?;
    let chat: Option<i64> = tx
        .query_row(
            "SELECT id FROM ag_conversation WHERE id = ?1",
            [new.chat],
            |r| r.get(0),
        )
        .optional()?;
    if chat.is_none() {
        return Ok(Err(Why::Unreachable));
    }
    if let Some(kept) = one(&tx, BY_SOURCE, new.chat, &new.source)? {
        return Ok(Ok(kept));
    }
    let bytes = i64::try_from(part.size()).unwrap_or(i64::MAX);
    if let Some(why) = full(&tx, new.chat, bytes)? {
        return Ok(Err(why));
    }
    tx.execute(
        "INSERT INTO ag_media (id, conversation_id, mime, bytes, alt, source, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            new.id,
            new.chat,
            new.media.mime,
            bytes,
            new.alt,
            new.source,
            stamp(app.now())
        ],
    )?;
    let named = part.keep(new.media.ending)?;
    if let Err(e) = tx.commit() {
        file::remove(&named);
        return Err(e.into());
    }
    Ok(Ok(Kept {
        id: new.id,
        media: new.media,
        bytes,
        alt: new.alt,
    }))
}

/// The rows of a deleted chat, in the transaction that deletes it.
pub fn forget_chat(conn: &Connection, chat: i64) -> Result<()> {
    conn.execute("DELETE FROM ag_media WHERE conversation_id = ?1", [chat])?;
    Ok(())
}

/// Every row, in the transaction that resets the account.
pub fn forget_all(conn: &Connection) -> Result<()> {
    conn.execute("DELETE FROM ag_media", [])?;
    Ok(())
}

/// At the start: remove the files no row names, the rows with no file, and the
/// folders of chats that are gone. A file written since `started` belongs to an
/// answer that runs already.
pub fn sweep(app: &AppState, started: SystemTime) -> Result<()> {
    let conn = app.sqlite.conn()?;
    let mut rows = conn.prepare("SELECT id, conversation_id, mime FROM ag_media")?;
    let rows = rows.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, String>(2)?,
        ))
    })?;
    let (mut named, mut lost) = (HashSet::new(), Vec::new());
    for row in rows {
        let (id, chat, mime) = row?;
        let ending = by_name(&mime).map_or("", |media| media.ending);
        let path = file::path(&app.data_dir, chat, &id, ending);
        if path.is_file() {
            named.insert(path);
        } else {
            lost.push(id);
        }
    }
    for id in lost {
        conn.execute("DELETE FROM ag_media WHERE id = ?1", [id])?;
    }
    let inside = |folder: &Path| {
        let entries = std::fs::read_dir(folder).into_iter().flatten();
        entries.filter_map(|e| Some(e.ok()?.path()))
    };
    for folder in inside(&file::root(&app.data_dir)) {
        for path in inside(&folder) {
            let earlier = path.metadata().and_then(|m| m.modified());
            if earlier.is_ok_and(|at| at < started) && !named.contains(&path) {
                file::remove(&path);
            }
        }
        // An answer of a chat that is there may be about to write into it.
        if !is_of_a_chat(&conn, &folder)? {
            // Only when nothing is left in it.
            let _ = std::fs::remove_dir(&folder);
        }
    }
    Ok(())
}

/// Whether a folder's chat is there. Asked once the folder is, which is made
/// after its chat.
fn is_of_a_chat(conn: &Connection, folder: &Path) -> Result<bool> {
    let name = folder.file_name().and_then(|name| name.to_str());
    let Some(chat) = name.and_then(|name| name.parse::<i64>().ok()) else {
        return Ok(false);
    };
    let sql = "SELECT EXISTS (SELECT 1 FROM ag_conversation WHERE id = ?1)";
    Ok(conn.query_row(sql, [chat], |r| r.get(0))?)
}
