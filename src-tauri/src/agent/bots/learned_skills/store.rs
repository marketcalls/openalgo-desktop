//! The learned skills in `openalgo.db` (migration `129_agent_bot_skills`),
//! column for column as the web's:
//!
//! - `ag_skill`: one row for each skill of a bot.
//! - `ag_skill_change`: each write with the skill before and after it, who
//!   made it and from which chat; [`CHANGES_KEPT`] for each bot.
//!
//! A deleted skill stays in that history until it is pruned or the bot is
//! deleted, as on the web: it is what Undo puts back.

use super::{Rules, Skill};
use crate::agent::bots::memory::store::{Actor, Change};
use crate::agent::bots::memory::text::{first_chars, mask};
use crate::agent::bots::store::{exists, Owner};
use crate::agent::conversations::store::{iso, stamp};
use crate::db::sqlite::write_transaction;
use crate::error::Result;
use chrono::{DateTime, Utc};
use rusqlite::{params, Connection, OptionalExtension, Row, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap};

/// Changes kept for one bot, the newest (the web's `SKILL_CHANGES_KEPT`).
pub const CHANGES_KEPT: i64 = 200;
/// Changes one answer shows.
const CHANGES_SHOWN: i64 = 50;
const SUMMARY_CHARS: usize = 300;

/// Migration `129_agent_bot_skills`.
pub fn migrate(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS ag_skill (
            id INTEGER PRIMARY KEY,
            user_id TEXT NOT NULL,
            bot_id INTEGER NOT NULL,
            name TEXT NOT NULL,
            description TEXT NOT NULL,
            body TEXT NOT NULL,
            revision INTEGER NOT NULL DEFAULT 1,
            enabled INTEGER NOT NULL DEFAULT 1,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL,
            UNIQUE (user_id, bot_id, name)
        );
        CREATE TABLE IF NOT EXISTS ag_skill_change (
            id INTEGER PRIMARY KEY,
            user_id TEXT NOT NULL,
            bot_id INTEGER NOT NULL,
            at TEXT NOT NULL,
            actor TEXT NOT NULL,
            conversation_id INTEGER,
            name TEXT NOT NULL,
            summary TEXT NOT NULL,
            before TEXT,
            after TEXT
        );
        CREATE INDEX IF NOT EXISTS ix_ag_skill_change_owner
            ON ag_skill_change (user_id, bot_id, id);",
    )?;
    Ok(())
}

/// How a write ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Saved,
    /// Saved, and it starts off: the bot deleted such a skill while the
    /// trader had it off.
    SavedOff,
    /// Another write was stored first.
    Moved,
    /// The change to undo is not the latest one.
    NotLatest,
    /// The change to undo is not in this bot's history.
    NoChange,
    /// The bot was deleted meanwhile, with everything it kept.
    NoBot,
}

/// A skill as the history keeps it: whether it was on is said only when the
/// trader had it off.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Kept {
    #[serde(flatten)]
    rules: Rules,
    #[serde(default = "on", skip_serializing_if = "is_on")]
    enabled: bool,
}

fn on() -> bool {
    true
}

fn is_on(enabled: &bool) -> bool {
    *enabled
}

impl Kept {
    /// SECURITY: every text of a skill that is stored, in its row or in the
    /// history, passes here, whoever wrote it: the model, or Undo putting
    /// back what an earlier version of the app had kept.
    fn masked(&self) -> Kept {
        Kept {
            rules: Rules {
                description: mask(&self.rules.description),
                body: mask(&self.rules.body),
            },
            enabled: self.enabled,
        }
    }

    fn of(skill: &Skill) -> Kept {
        Kept {
            rules: skill.rules.clone(),
            enabled: skill.enabled,
        }
    }
}

fn skill(row: &Row<'_>) -> rusqlite::Result<Skill> {
    Ok(Skill {
        name: row.get(0)?,
        rules: Rules {
            description: row.get(1)?,
            body: row.get(2)?,
        },
        revision: row.get(3)?,
        enabled: row.get(4)?,
    })
}

/// The bot's skills by name.
pub fn list(conn: &Connection, owner: &Owner) -> Result<Vec<Skill>> {
    let mut rows = conn.prepare(
        "SELECT name, description, body, revision, enabled FROM ag_skill
         WHERE user_id = ?1 AND bot_id = ?2 ORDER BY name",
    )?;
    let found = rows
        .query_map(params![owner.user, owner.key()], skill)?
        .collect::<rusqlite::Result<_>>()?;
    Ok(found)
}

fn get(conn: &Connection, owner: &Owner, name: &str) -> Result<Option<Skill>> {
    Ok(conn
        .query_row(
            "SELECT name, description, body, revision, enabled FROM ag_skill
             WHERE user_id = ?1 AND bot_id = ?2 AND name = ?3",
            params![owner.user, owner.key(), name],
            skill,
        )
        .optional()?)
}

/// Store `after` as skill `name`, or delete it, if it is still at
/// `revision` (0 for a new one), with the change.
pub fn write(
    conn: &Connection,
    owner: &Owner,
    name: &str,
    after: Option<&Rules>,
    revision: i64,
    change: &Change,
    now: DateTime<Utc>,
) -> Result<Outcome> {
    let tx = write_transaction(conn)?;
    let outcome = write_in(&tx, owner, name, after, revision, change, now)?;
    if matches!(outcome, Outcome::Saved | Outcome::SavedOff) {
        tx.commit()?;
    }
    Ok(outcome)
}

/// [`write`] in an open transaction.
pub fn write_in(
    tx: &Transaction<'_>,
    owner: &Owner,
    name: &str,
    after: Option<&Rules>,
    revision: i64,
    change: &Change,
    now: DateTime<Utc>,
) -> Result<Outcome> {
    if !exists(tx, owner)? {
        return Ok(Outcome::NoBot);
    }
    let before = get(tx, owner, name)?;
    if before.as_ref().map_or(0, |skill| skill.revision) != revision
        || (before.is_none() && after.is_none())
    {
        return Ok(Outcome::Moved);
    }
    let starts_off = match (&before, after) {
        (None, Some(made)) if change.actor == Actor::Bot => {
            bot_deleted_it_off(tx, owner, name, made)?
        }
        _ => false,
    };
    let after = after.map(|rules| Kept {
        rules: rules.clone(),
        enabled: before.as_ref().map_or(!starts_off, |skill| skill.enabled),
    });
    put(tx, owner, name, before.as_ref(), after, change, now)?;
    Ok(match starts_off {
        true => Outcome::SavedOff,
        false => Outcome::Saved,
    })
}

/// One line of a skill's history from a file.
pub struct Earlier<'a> {
    pub at: DateTime<Utc>,
    pub actor: &'a str,
    pub summary: &'a str,
    /// The rules before it and after it, as JSON.
    pub before: Option<&'a str>,
    pub after: Option<&'a str>,
}

/// Add a skill from a file under a name the bot has none of, **off**, with
/// its history and then `change`. Only the newest of that history that fit
/// beside the bot's own come: [`CHANGES_KEPT`] drops none of its own for
/// them.
pub fn import_in(
    tx: &Transaction<'_>,
    owner: &Owner,
    name: &str,
    rules: &Rules,
    history: &[Earlier<'_>],
    change: &Change,
    now: DateTime<Utc>,
) -> Result<()> {
    let kept: i64 = tx.query_row(
        "SELECT COUNT(*) FROM ag_skill_change WHERE user_id = ?1 AND bot_id = ?2",
        params![owner.user, owner.key()],
        |r| r.get(0),
    )?;
    let room = usize::try_from(CHANGES_KEPT - 1 - kept).unwrap_or(0);
    for earlier in history.iter().skip(history.len().saturating_sub(room)) {
        tx.execute(
            "INSERT INTO ag_skill_change (user_id, bot_id, at, actor, name, summary, before, after)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                owner.user,
                owner.key(),
                stamp(earlier.at),
                earlier.actor,
                name,
                first_chars(earlier.summary, SUMMARY_CHARS),
                earlier.before,
                earlier.after,
            ],
        )?;
    }
    let off = Kept {
        rules: rules.clone(),
        enabled: false,
    };
    put(tx, owner, name, None, Some(off), change, now)
}

/// One write with its row in the history. A skill that is there keeps its
/// switch.
fn put(
    tx: &Transaction<'_>,
    owner: &Owner,
    name: &str,
    before: Option<&Skill>,
    after: Option<Kept>,
    change: &Change,
    now: DateTime<Utc>,
) -> Result<()> {
    let (user, key, at) = (&owner.user, owner.key(), stamp(now));
    let after = after.map(|kept| kept.masked());
    match &after {
        None => tx.execute(
            "DELETE FROM ag_skill WHERE user_id = ?1 AND bot_id = ?2 AND name = ?3",
            params![user, key, name],
        )?,
        Some(kept) => tx.execute(
            "INSERT INTO ag_skill (user_id, bot_id, name, description, body, revision, enabled,
                 created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, 1, ?6, ?7, ?7)
             ON CONFLICT (user_id, bot_id, name) DO UPDATE SET
                 description = ?4, body = ?5, revision = revision + 1, updated_at = ?7",
            params![
                user,
                key,
                name,
                kept.rules.description,
                kept.rules.body,
                kept.enabled,
                at
            ],
        )?,
    };
    let before = before.map(|skill| Kept::of(skill).masked());
    let text = |kept: &Option<Kept>| kept.as_ref().map(serde_json::to_string).transpose();
    tx.execute(
        "INSERT INTO ag_skill_change (user_id, bot_id, at, actor, conversation_id, name, summary,
             before, after)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            user,
            key,
            at,
            change.actor.as_str(),
            change.conversation_id,
            name,
            first_chars(&mask(&change.summary), SUMMARY_CHARS),
            text(&before)?,
            text(&after)?
        ],
    )?;
    tx.execute(
        "DELETE FROM ag_skill_change WHERE user_id = ?1 AND bot_id = ?2 AND id NOT IN (
             SELECT id FROM ag_skill_change WHERE user_id = ?1 AND bot_id = ?2
             ORDER BY id DESC LIMIT ?3)",
        params![user, key, CHANGES_KEPT],
    )?;
    Ok(())
}

/// One row of the history.
struct Past {
    id: i64,
    at: String,
    name: String,
    actor: String,
    summary: String,
    before: Option<Kept>,
    after: Option<Kept>,
}

impl Past {
    /// The skill the bot deleted with this change.
    fn bot_deleted(&self) -> Option<&Kept> {
        let deleted = self.actor == Actor::Bot.as_str() && self.after.is_none();
        self.before.as_ref().filter(|_| deleted)
    }
}

/// A bot's history, newest first.
fn history(conn: &Connection, owner: &Owner) -> Result<Vec<Past>> {
    let mut rows = conn.prepare(
        "SELECT id, name, actor, summary, before, after, at FROM ag_skill_change
         WHERE user_id = ?1 AND bot_id = ?2 ORDER BY id DESC",
    )?;
    let found = rows
        .query_map(params![owner.user, owner.key()], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, Option<String>>(5)?,
                r.get::<_, String>(6)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    found
        .into_iter()
        .map(|(id, name, actor, summary, before, after, at)| {
            let kept = |text: Option<String>| -> Result<Option<Kept>> {
                Ok(text.map(|t| serde_json::from_str(&t)).transpose()?)
            };
            Ok(Past {
                id,
                at,
                name,
                actor,
                summary,
                before: kept(before)?,
                after: kept(after)?,
            })
        })
        .collect()
}

/// One change as an agent file tells it.
pub struct Told {
    /// As stored.
    pub at: String,
    pub actor: String,
    pub summary: String,
    pub before: Option<Rules>,
    pub after: Option<Rules>,
}

/// A bot's history by the name of the skill, the oldest change first.
pub fn told(conn: &Connection, owner: &Owner) -> Result<HashMap<String, Vec<Told>>> {
    let mut found: HashMap<String, Vec<Told>> = HashMap::new();
    for past in history(conn, owner)?.into_iter().rev() {
        found.entry(past.name).or_default().push(Told {
            at: past.at,
            actor: past.actor,
            summary: past.summary,
            before: past.before.map(|kept| kept.rules),
            after: past.after.map(|kept| kept.rules),
        });
    }
    Ok(found)
}

/// Whether `made` is a skill the bot deleted while the trader had it off,
/// made again: under its name, a near form of it, or its description. A bot
/// cannot switch a skill on by deleting it and writing it anew.
fn bot_deleted_it_off(conn: &Connection, owner: &Owner, name: &str, made: &Rules) -> Result<bool> {
    let past = history(conn, owner)?;
    let same = |change: &&Past| {
        change.bot_deleted().is_some_and(|deleted| {
            folded_name(&change.name) == folded_name(name)
                || folded_words(&deleted.rules.description) == folded_words(&made.description)
        })
    };
    let names: BTreeSet<&str> = past.iter().filter(same).map(|c| c.name.as_str()).collect();
    let deleted = names.into_iter().any(|name| {
        let last = past.iter().find(|change| change.name == name);
        last.and_then(Past::bot_deleted)
            .is_some_and(|deleted| !deleted.enabled)
    });
    Ok(deleted)
}

/// `trade-plans` and `tradeplan` read alike.
fn folded_name(name: &str) -> String {
    name.split('-')
        .map(|part| part.strip_suffix('s').unwrap_or(part))
        .collect()
}

/// The words of a description, whatever stands between them. In every
/// script (the web reads a to z alone, so two descriptions in Hindi are the
/// same to it).
fn folded_words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_string)
        .collect()
}

/// The newest change in the bot's history of skills, 0 before the first.
pub fn newest_change(conn: &Connection, owner: &Owner) -> Result<i64> {
    Ok(conn.query_row(
        "SELECT COALESCE(MAX(id), 0) FROM ag_skill_change WHERE user_id = ?1 AND bot_id = ?2",
        params![owner.user, owner.key()],
        |r| r.get(0),
    )?)
}

/// The skills that are new since the change `since` and the bot's own doing
/// alone.
pub fn made_by_bot(conn: &Connection, owner: &Owner, since: i64) -> Result<BTreeSet<String>> {
    let mut rows = conn.prepare(
        "SELECT name FROM ag_skill_change WHERE user_id = ?1 AND bot_id = ?2 AND id > ?3
         GROUP BY name HAVING SUM(actor <> ?4) = 0 AND SUM(before IS NULL) > 0",
    )?;
    let bot = Actor::Bot.as_str();
    let found = rows
        .query_map(params![owner.user, owner.key(), since, bot], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(found)
}

/// Turn a skill on or off; whether the bot has it.
pub fn switch(conn: &Connection, owner: &Owner, name: &str, enabled: bool) -> Result<bool> {
    let changed = conn.execute(
        "UPDATE ag_skill SET enabled = ?4 WHERE user_id = ?1 AND bot_id = ?2 AND name = ?3",
        params![owner.user, owner.key(), name, enabled],
    )?;
    Ok(changed > 0)
}

/// Put back the skill that `change` wrote, when that is the bot's latest
/// change and the skill is still as it left it.
pub fn undo(conn: &Connection, owner: &Owner, change: i64, now: DateTime<Utc>) -> Result<Outcome> {
    let tx = write_transaction(conn)?;
    if !exists(&tx, owner)? {
        return Ok(Outcome::NoBot);
    }
    let past = history(&tx, owner)?;
    let Some(latest) = past.first().filter(|latest| latest.id == change) else {
        return Ok(match past.iter().any(|c| c.id == change) {
            true => Outcome::NotLatest,
            false => Outcome::NoChange,
        });
    };
    let current = get(&tx, owner, &latest.name)?;
    let left = latest.after.as_ref().map(|kept| &kept.rules);
    if current.as_ref().map(|skill| &skill.rules) != left
        || (left.is_none() && latest.before.is_none())
    {
        return Ok(Outcome::Moved);
    }
    let undone = Change {
        actor: Actor::Undo,
        summary: format!("Undid: {}", latest.summary),
        conversation_id: None,
    };
    let before = latest.before.clone();
    put(
        &tx,
        owner,
        &latest.name,
        current.as_ref(),
        before,
        &undone,
        now,
    )?;
    tx.commit()?;
    Ok(Outcome::Saved)
}

/// The bot's skill writes, newest first, as the page reads them.
pub fn changes(conn: &Connection, owner: &Owner) -> Result<Vec<Value>> {
    let mut rows = conn.prepare(
        "SELECT id, at, actor, conversation_id, name, summary FROM ag_skill_change
         WHERE user_id = ?1 AND bot_id = ?2 ORDER BY id DESC LIMIT ?3",
    )?;
    let found = rows
        .query_map(params![owner.user, owner.key(), CHANGES_SHOWN], |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "at": iso(&r.get::<_, String>(1)?),
                "actor": r.get::<_, String>(2)?,
                "conversation_id": r.get::<_, Option<i64>>(3)?,
                "name": r.get::<_, String>(4)?,
                "summary": r.get::<_, String>(5)?,
            }))
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(found)
}

/// Remove a deleted bot's skills with their history.
pub fn delete(conn: &Connection, owner: &Owner) -> Result<()> {
    for sql in [
        "DELETE FROM ag_skill WHERE user_id = ?1 AND bot_id = ?2",
        "DELETE FROM ag_skill_change WHERE user_id = ?1 AND bot_id = ?2",
    ] {
        conn.execute(sql, params![owner.user, owner.key()])?;
    }
    Ok(())
}
