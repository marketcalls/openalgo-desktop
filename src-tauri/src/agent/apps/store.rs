//! The pages connectors sent a chat and what each call gave its page (the
//! web's `mcp_app_store.py`), so that a chat opened again shows them.
//!
//! One is a file, `<data folder>/agent_apps/<chat>/<page or call>-<digest>.json`,
//! for the owner of the data folder only, with a row in `ag_app`. It is
//! reached only through its row, and a row only with its chat: deleting the
//! chat, resetting the account and starting fresh delete the rows in their own
//! transaction and the files after it. What a stop in between leaves behind
//! goes at the next start ([`sweep`]). The same page is kept once for a chat.
//!
//! SECURITY: a page is kept and sent as JSON, never as a page, so it runs on
//! no address of OpenAlgo's own. Every path is built from a chat's number and
//! a digest checked here ([`is_digest`]), never from a name a request sends.
//! What is kept is bounded in number, in size and in age.

use crate::agent::conversations::store::stamp;
use crate::agent::media::file::remove;
use crate::db::sqlite::write_transaction;
use crate::error::Result;
use crate::security::fsperm::{ensure_private_dir, write_private_file};
use crate::state::AppState;
use chrono::{DateTime, Duration, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const FOLDER: &str = "agent_apps";
/// The most pages, and the most calls, one chat keeps.
pub const MAX_PAGES: i64 = 50;
pub const MAX_CALLS: i64 = 400;
/// The most bytes every chat together keeps; the oldest goes first.
pub const MAX_BYTES: i64 = 512 * 1024 * 1024;
/// How long one is kept after an answer last showed it.
pub const MAX_AGE_DAYS: i64 = 90;

/// Migration `177_agent_apps`.
pub fn migrate(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS ag_app (
            conversation_id INTEGER NOT NULL
                REFERENCES ag_conversation (id) ON DELETE CASCADE,
            kind TEXT NOT NULL,
            digest TEXT NOT NULL,
            bytes INTEGER NOT NULL,
            shown_at TEXT NOT NULL,
            PRIMARY KEY (conversation_id, kind, digest)
        );",
    )?;
    Ok(())
}

/// What is kept: a page, or what one call gave it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Page,
    Call,
}

impl Kind {
    const fn as_str(self) -> &'static str {
        match self {
            Kind::Page => "page",
            Kind::Call => "call",
        }
    }

    const fn most(self) -> i64 {
        match self {
            Kind::Page => MAX_PAGES,
            Kind::Call => MAX_CALLS,
        }
    }
}

/// A page with where it came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptPage {
    /// The key of the connector whose tool named it.
    pub server: String,
    /// The connector's address then, hashed ([`origin_of`]).
    pub origin: String,
    pub uri: String,
    pub html: String,
    /// The hosts it says it talks to and loads from, as the server sent them
    /// ([`super::policy`] decides).
    pub connect: Vec<String>,
    pub resources: Vec<String>,
    pub border: bool,
}

/// Where a page and its call are kept, as the answer names them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Names {
    pub page: String,
    pub call: String,
}

/// A fingerprint of a connector's address. A page reaches its connector only
/// while that is where it came from.
pub fn origin_of(url: &str) -> String {
    hex::encode(Sha256::digest(url.trim().as_bytes()))
}

pub fn root(data_dir: &Path) -> PathBuf {
    data_dir.join(FOLDER)
}

pub fn folder(data_dir: &Path, chat: i64) -> PathBuf {
    root(data_dir).join(chat.to_string())
}

fn path(data_dir: &Path, chat: i64, kind: &str, digest: &str) -> PathBuf {
    folder(data_dir, chat).join(format!("{}-{}.json", kind, digest))
}

/// A digest as [`keep`] makes them.
pub fn is_digest(digest: &str) -> bool {
    let of_ours = |c: u8| c.is_ascii_digit() || (b'a'..=b'f').contains(&c);
    digest.len() == 64 && digest.bytes().all(of_ours)
}

/// Something about to be kept.
struct New {
    kind: Kind,
    digest: String,
    body: Vec<u8>,
    path: PathBuf,
    /// Its file was not there yet.
    written: bool,
}

impl New {
    fn of(data_dir: &Path, chat: i64, kind: Kind, value: &impl Serialize) -> Result<New> {
        let body = serde_json::to_vec(value)?;
        let digest = hex::encode(Sha256::digest(&body));
        Ok(New {
            path: path(data_dir, chat, kind.as_str(), &digest),
            kind,
            digest,
            body,
            written: false,
        })
    }

    fn write(&mut self) -> Result<()> {
        if !self.path.is_file() {
            write_private_file(&self.path, &self.body)?;
            self.written = true;
        }
        Ok(())
    }
}

/// Keep a page and what one call gave it in a chat; none when the chat is
/// full or gone. Blocking.
pub fn keep(app: &AppState, chat: i64, page: &KeptPage, call: &Value) -> Result<Option<Names>> {
    let _one_at_a_time = app.agent.apps().writing.lock();
    let (top, inside) = (root(&app.data_dir), folder(&app.data_dir, chat));
    ensure_private_dir(&top)?;
    ensure_private_dir(&inside)?;
    let mut new = [
        New::of(&app.data_dir, chat, Kind::Page, page)?,
        New::of(&app.data_dir, chat, Kind::Call, call)?,
    ];
    let named = new
        .iter_mut()
        .try_for_each(New::write)
        .and_then(|()| name(app, chat, &new));
    if !matches!(named, Ok(true)) {
        new.iter()
            .filter(|one| one.written)
            .for_each(|one| remove(&one.path));
        // Only when nothing is left in it: the chat may be gone.
        let _ = std::fs::remove_dir(&inside);
    }
    let [page, call] = new;
    Ok(named?.then_some(Names {
        page: page.digest,
        call: call.digest,
    }))
}

/// Write the rows of what is kept, unless the chat is gone or has all it may;
/// then make room among the oldest.
fn name(app: &AppState, chat: i64, new: &[New]) -> Result<bool> {
    let conn = app.sqlite.conn()?;
    let tx = write_transaction(&conn)?;
    let is_there = "SELECT EXISTS (SELECT 1 FROM ag_conversation WHERE id = ?1)";
    if !tx.query_row(is_there, [chat], |r| r.get::<_, bool>(0))? {
        return Ok(false);
    }
    let mut gone = forget_older(&tx, app.now())?;
    // One that is shown again after all: its row is written anew, its file stays.
    gone.retain(|old| !is_among(new, chat, old));
    for one in new {
        let of_kind: i64 = tx.query_row(
            "SELECT COUNT(*) FROM ag_app
             WHERE conversation_id = ?1 AND kind = ?2 AND digest <> ?3",
            params![chat, one.kind.as_str(), one.digest],
            |r| r.get(0),
        )?;
        if of_kind >= one.kind.most() {
            return Ok(false);
        }
        tx.execute(
            "INSERT INTO ag_app (conversation_id, kind, digest, bytes, shown_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT DO UPDATE SET shown_at = excluded.shown_at",
            params![
                chat,
                one.kind.as_str(),
                one.digest,
                one.body.len() as i64,
                stamp(app.now())
            ],
        )?;
    }
    gone.extend(make_room(&tx, chat, new)?);
    tx.commit()?;
    for (chat, kind, digest) in gone {
        remove(&path(&app.data_dir, chat, &kind, &digest));
    }
    Ok(true)
}

/// One that is kept: its chat, kind and digest.
type Kept = (i64, String, String);

fn kept(r: &rusqlite::Row<'_>) -> rusqlite::Result<Kept> {
    Ok((r.get(0)?, r.get(1)?, r.get(2)?))
}

fn is_among(new: &[New], chat: i64, one: &Kept) -> bool {
    one.0 == chat && new.iter().any(|n| n.digest == one.2)
}

fn oldest_allowed(now: DateTime<Utc>) -> String {
    stamp(now - Duration::days(MAX_AGE_DAYS))
}

/// Delete the rows no answer showed for [`MAX_AGE_DAYS`].
fn forget_older(conn: &Connection, now: DateTime<Utc>) -> Result<Vec<Kept>> {
    let mut old = conn.prepare(
        "DELETE FROM ag_app WHERE shown_at < ?1 RETURNING conversation_id, kind, digest",
    )?;
    let old = old.query_map([oldest_allowed(now)], kept)?;
    Ok(old.collect::<rusqlite::Result<_>>()?)
}

/// Delete the oldest rows while every chat together has more than
/// [`MAX_BYTES`], never what was just kept.
fn make_room(conn: &Connection, chat: i64, new: &[New]) -> Result<Vec<Kept>> {
    let all = "SELECT COALESCE(SUM(bytes), 0) FROM ag_app";
    let mut over = conn.query_row(all, [], |r| r.get::<_, i64>(0))? - MAX_BYTES;
    if over <= 0 {
        return Ok(Vec::new());
    }
    let mut oldest = conn.prepare(
        "SELECT conversation_id, kind, digest, bytes FROM ag_app ORDER BY shown_at, rowid",
    )?;
    let mut oldest = oldest.query([])?;
    let mut gone = Vec::new();
    while over > 0 {
        let Some(row) = oldest.next()? else { break };
        let (one, bytes) = (kept(row)?, row.get::<_, i64>(3)?);
        if is_among(new, chat, &one) {
            continue;
        }
        over -= bytes;
        gone.push(one);
    }
    for (chat, kind, digest) in &gone {
        conn.execute(
            "DELETE FROM ag_app WHERE conversation_id = ?1 AND kind = ?2 AND digest = ?3",
            params![chat, kind, digest],
        )?;
    }
    Ok(gone)
}

/// The body kept under `digest` for a chat, already known to be the caller's.
fn read(app: &AppState, chat: i64, kind: Kind, digest: &str) -> Result<Option<Vec<u8>>> {
    if !is_digest(digest) {
        return Ok(None);
    }
    let conn = app.sqlite.conn()?;
    let is_kept = conn
        .query_row(
            "SELECT 1 FROM ag_app
             WHERE conversation_id = ?1 AND kind = ?2 AND digest = ?3 AND shown_at >= ?4",
            params![chat, kind.as_str(), digest, oldest_allowed(app.now())],
            |_| Ok(()),
        )
        .optional()?;
    drop(conn);
    if is_kept.is_none() {
        return Ok(None);
    }
    match std::fs::read(path(&app.data_dir, chat, kind.as_str(), digest)) {
        Ok(body) => Ok(Some(body)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// A page of a chat. Blocking.
pub fn page(app: &AppState, chat: i64, digest: &str) -> Result<Option<KeptPage>> {
    let body = read(app, chat, Kind::Page, digest)?;
    Ok(body.map(|body| serde_json::from_slice(&body)).transpose()?)
}

/// What one call gave its page, as `{"input", "result"}`. Blocking.
pub fn call(app: &AppState, chat: i64, digest: &str) -> Result<Option<Value>> {
    let body = read(app, chat, Kind::Call, digest)?;
    Ok(body.map(|body| serde_json::from_slice(&body)).transpose()?)
}

/// The steps of a stored answer without the pages they came with. A page is
/// not in an exported file, and a file brings none: what a step of it says of
/// one names nothing here.
pub fn without_pages(steps: &Value) -> Value {
    let mut steps = steps.clone();
    for step in steps.as_array_mut().into_iter().flatten() {
        if let Some(step) = step.as_object_mut() {
            step.remove("app");
        }
    }
    steps
}

/// The rows of a deleted chat, in the transaction that deletes it.
pub fn forget_chat(conn: &Connection, chat: i64) -> Result<()> {
    conn.execute("DELETE FROM ag_app WHERE conversation_id = ?1", [chat])?;
    Ok(())
}

/// Every row, in the transaction that resets the account or starts fresh.
pub fn forget_all(conn: &Connection) -> Result<()> {
    conn.execute("DELETE FROM ag_app", [])?;
    Ok(())
}

/// At the start: what is too old, the files no row names and the rows with no
/// file. A file written since `started` belongs to an answer that runs
/// already.
pub fn sweep(app: &AppState, started: SystemTime) -> Result<()> {
    // An answer makes its chat's folder first and writes into it after that.
    let _one_at_a_time = app.agent.apps().writing.lock();
    let conn = app.sqlite.conn()?;
    forget_older(&conn, app.now())?;
    let mut rows = conn.prepare("SELECT conversation_id, kind, digest FROM ag_app")?;
    let rows: Vec<Kept> = rows
        .query_map([], kept)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut named = HashSet::new();
    for (chat, kind, digest) in rows {
        let path = path(&app.data_dir, chat, &kind, &digest);
        if !path.is_file() {
            conn.execute(
                "DELETE FROM ag_app WHERE conversation_id = ?1 AND kind = ?2 AND digest = ?3",
                params![chat, kind, digest],
            )?;
        }
        named.insert(path);
    }
    let inside = |folder: &Path| {
        let entries = std::fs::read_dir(folder).into_iter().flatten();
        entries.filter_map(|e| Some(e.ok()?.path()))
    };
    for folder in inside(&root(&app.data_dir)) {
        for path in inside(&folder) {
            let earlier = path.metadata().and_then(|m| m.modified());
            if earlier.is_ok_and(|at| at < started) && !named.contains(&path) {
                remove(&path);
            }
        }
        // Only when nothing is left in it.
        let _ = std::fs::remove_dir(&folder);
    }
    Ok(())
}
