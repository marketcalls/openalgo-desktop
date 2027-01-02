//! The skills the trader uploaded, in `openalgo.db` (migration
//! `130_agent_uploaded_skills`), column for column as the web's:
//! `ag_uploaded_skill`, one row for each, with every text of it in `files`.
//!
//! A skill and the bots' switches for it are written in one transaction: a new
//! one arrives off for every bot, whatever a deleted one of its name left, and
//! a deleted one is off everywhere.

use super::uploads::{Files, Pack};
use crate::agent::bots;
use crate::agent::conversations::store::{iso, stamp};
use crate::db::sqlite::migrations::column_exists;
use crate::db::sqlite::write_transaction;
use crate::error::Result;
use chrono::{DateTime, Utc};
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde_json::{json, Value};

/// Migration `130_agent_uploaded_skills`.
///
/// Until this version every answer had the skills that ship. An install whose
/// Agent was in use (a model added, a chat, an answer paid for) keeps them on
/// for its built-in bot, so the update takes away nothing that worked. A new
/// install, and every bot the trader makes, starts with each skill off, as on
/// the web. A choice already made is never touched.
pub fn migrate(conn: &Connection) -> Result<()> {
    if column_exists(conn, "ag_uploaded_skill", "id")? {
        return Ok(());
    }
    conn.execute_batch(
        "CREATE TABLE ag_uploaded_skill (
            id INTEGER PRIMARY KEY,
            name TEXT NOT NULL UNIQUE,
            description TEXT NOT NULL,
            files TEXT NOT NULL,
            sha256 TEXT NOT NULL,
            size INTEGER NOT NULL DEFAULT 0,
            source TEXT NOT NULL DEFAULT 'uploaded',
            revision INTEGER NOT NULL DEFAULT 1,
            uploaded_at TEXT NOT NULL
        );
        UPDATE ag_builtin_bot SET skills = '[\"flow-builder\",\"openscript\"]'
        WHERE skills IS NULL
            AND (EXISTS (SELECT 1 FROM ag_provider_model)
                 OR EXISTS (SELECT 1 FROM ag_conversation)
                 OR EXISTS (SELECT 1 FROM ag_usage));",
    )?;
    Ok(())
}

/// One uploaded skill.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Uploaded {
    pub name: String,
    pub description: String,
    /// None at all when the stored texts cannot be read: the skill is then
    /// shown as one that cannot be.
    pub files: Files,
    pub sha256: String,
    size: i64,
    source: String,
    revision: i64,
    uploaded_at: String,
}

impl Uploaded {
    /// The web's `uploaded_skill_to_dict`, without the texts.
    pub fn to_json(&self) -> Value {
        json!({
            "name": self.name,
            "description": self.description,
            "sha256": self.sha256,
            "size": self.size,
            "source": self.source,
            "revision": self.revision,
            "uploaded_at": iso(&self.uploaded_at),
            "paths": self.files.keys().collect::<Vec<_>>(),
        })
    }
}

fn from_row(r: &Row<'_>) -> rusqlite::Result<Uploaded> {
    Ok(Uploaded {
        name: r.get(0)?,
        description: r.get(1)?,
        files: serde_json::from_str(&r.get::<_, String>(2)?).unwrap_or_default(),
        sha256: r.get(3)?,
        size: r.get(4)?,
        source: r.get(5)?,
        revision: r.get(6)?,
        uploaded_at: r.get(7)?,
    })
}

/// The names of the uploaded skills, sorted.
pub fn names(conn: &Connection) -> Result<Vec<String>> {
    let mut rows = conn.prepare("SELECT name FROM ag_uploaded_skill ORDER BY name")?;
    let names = rows
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(names)
}

/// Every uploaded skill by name.
pub fn list(conn: &Connection) -> Result<Vec<Uploaded>> {
    let mut rows = conn.prepare(
        "SELECT name, description, files, sha256, size, source, revision, uploaded_at
         FROM ag_uploaded_skill ORDER BY name",
    )?;
    let skills = rows
        .query_map([], from_row)?
        .collect::<rusqlite::Result<_>>()?;
    Ok(skills)
}

pub fn get(conn: &Connection, name: &str) -> Result<Option<Uploaded>> {
    Ok(conn
        .query_row(
            "SELECT name, description, files, sha256, size, source, revision, uploaded_at
             FROM ag_uploaded_skill WHERE name = ?1",
            [name],
            from_row,
        )
        .optional()?)
}

/// Add a skill, off for every bot; false when one has its name.
pub fn add(conn: &Connection, pack: &Pack, now: DateTime<Utc>) -> Result<bool> {
    let tx = write_transaction(conn)?;
    let added = add_in(&tx, pack, now)?;
    if added {
        tx.commit()?;
    }
    Ok(added)
}

/// [`add`] in an open transaction.
pub fn add_in(tx: &Connection, pack: &Pack, now: DateTime<Utc>) -> Result<bool> {
    let added = tx.execute(
        "INSERT OR IGNORE INTO ag_uploaded_skill
             (name, description, files, sha256, size, uploaded_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            pack.name,
            pack.description,
            json!(pack.files).to_string(),
            pack.sha256,
            pack.size as i64,
            stamp(now),
        ],
    )?;
    if added == 0 {
        return Ok(false);
    }
    bots::store::move_skill(tx, &pack.name, None, now)?;
    Ok(true)
}

/// Put `pack` in the place of the skill of its name, which stays on where it
/// is on: whether its text changed, or none when there is no such skill.
pub fn replace(conn: &Connection, pack: &Pack, now: DateTime<Utc>) -> Result<Option<bool>> {
    let tx = write_transaction(conn)?;
    let Some(before) = get(&tx, &pack.name)? else {
        return Ok(None);
    };
    tx.execute(
        "UPDATE ag_uploaded_skill SET description = ?2, files = ?3, sha256 = ?4, size = ?5,
             uploaded_at = ?6, revision = revision + 1
         WHERE name = ?1",
        params![
            pack.name,
            pack.description,
            json!(pack.files).to_string(),
            pack.sha256,
            pack.size as i64,
            stamp(now),
        ],
    )?;
    tx.commit()?;
    Ok(Some(before.sha256 != pack.sha256))
}

/// Delete a skill and turn it off for every bot; false when there is none.
pub fn delete(conn: &Connection, name: &str, now: DateTime<Utc>) -> Result<bool> {
    let tx = write_transaction(conn)?;
    if tx.execute("DELETE FROM ag_uploaded_skill WHERE name = ?1", [name])? == 0 {
        return Ok(false);
    }
    bots::store::move_skill(&tx, name, None, now)?;
    tx.commit()?;
    Ok(true)
}

/// Keep the skill `name` as `renamed`, every bot's switch following it.
pub fn rename(conn: &Connection, name: &str, renamed: &Pack, now: DateTime<Utc>) -> Result<()> {
    let tx = write_transaction(conn)?;
    tx.execute(
        "UPDATE ag_uploaded_skill SET name = ?2, files = ?3, sha256 = ?4, size = ?5,
             revision = revision + 1
         WHERE name = ?1",
        params![
            name,
            renamed.name,
            json!(renamed.files).to_string(),
            renamed.sha256,
            renamed.size as i64,
        ],
    )?;
    bots::store::move_skill(&tx, name, Some(&renamed.name), now)?;
    tx.commit()?;
    Ok(())
}
