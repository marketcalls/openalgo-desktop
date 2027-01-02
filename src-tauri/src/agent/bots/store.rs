//! The bots' tables in `openalgo.db` (migration `127_agent_bots`), column
//! for column as the web's:
//!
//! - `ag_bot`: one row per bot the trader made. An id is never given twice,
//!   so nothing kept under a deleted bot's id can reach a later one.
//! - `ag_builtin_bot`: the built-in bot's row, number 1. It has every field
//!   but `archived` and `position`.
//! - `ag_bot_change`: one row per changed field of a bot, before and after,
//!   and who changed it; [`CHANGES_KEPT`] for each bot.
//!
//! A bot that cannot be read is an error, never the built-in bot, which may
//! have every tool and trade.

use super::history::Change;
use super::{learned_skills, memory, Bot};
use crate::agent::chat_apps;
use crate::agent::check_backs;
use crate::agent::conversations::store::{iso, stamp};
use crate::agent::follow_ups::store::{bot_deleted, Left};
use crate::agent::inbox;
use crate::agent::routines;
use crate::agent::transfer;
use crate::agent::watches;
use crate::db::sqlite::write_transaction;
use crate::error::Result;
use chrono::{DateTime, Utc};
use rusqlite::types::Type;
use rusqlite::{params, Connection, OptionalExtension, Row, ToSql};
use serde_json::{json, Value};
use std::collections::HashMap;

/// What became of what a deleted bot asked.
pub const DELETED: &str = "The bot was deleted.";

/// Changes kept for one bot, the newest (the web's `BOT_CHANGES_KEPT`).
const CHANGES_KEPT: i64 = 200;
/// Changes one answer shows.
const CHANGES_SHOWN: i64 = 50;

macro_rules! profile {
    () => {
        "name, description, instructions, color, face_color, shape, model_id, reasoning_effort, \
         toolkits, connectors, skills, may_trade, paper, automations_on, created_at, updated_at"
    };
}

/// The same columns in an update, `?1` to `?15`, without `created_at`.
macro_rules! assigned {
    () => {
        "name = ?1, description = ?2, instructions = ?3, color = ?4, face_color = ?5, \
         shape = ?6, model_id = ?7, reasoning_effort = ?8, toolkits = ?9, connectors = ?10, \
         skills = ?11, may_trade = ?12, paper = ?13, automations_on = ?14, updated_at = ?15"
    };
}

/// Migration `127_agent_bots`.
///
/// The built-in bot starts as the Agent has answered until now: every
/// toolkit and connector, the default model, trading as the account's
/// switch and the page say, on the account analyzer mode says. What the
/// trader has set for the Agent stays where it is: the trading switch, the
/// order limits, analyzer only, the model and its reasoning, and their own
/// instructions, which still replace the ones OpenAlgo ships.
pub fn migrate(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS ag_bot (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            user_id TEXT NOT NULL,
            name TEXT NOT NULL,
            description TEXT,
            instructions TEXT,
            color TEXT,
            face_color TEXT,
            shape TEXT,
            model_id INTEGER,
            reasoning_effort TEXT,
            toolkits TEXT,
            connectors TEXT,
            skills TEXT,
            may_trade INTEGER NOT NULL DEFAULT 0,
            paper INTEGER NOT NULL DEFAULT 0,
            automations_on INTEGER NOT NULL DEFAULT 1,
            archived INTEGER NOT NULL DEFAULT 0,
            position INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS ix_ag_bot_user_id ON ag_bot (user_id);
        CREATE TABLE IF NOT EXISTS ag_builtin_bot (
            id INTEGER PRIMARY KEY CHECK (id = 1),
            name TEXT NOT NULL,
            description TEXT,
            instructions TEXT,
            color TEXT,
            face_color TEXT,
            shape TEXT,
            model_id INTEGER,
            reasoning_effort TEXT,
            toolkits TEXT,
            connectors TEXT,
            skills TEXT,
            may_trade INTEGER NOT NULL DEFAULT 1,
            paper INTEGER NOT NULL DEFAULT 0,
            automations_on INTEGER NOT NULL DEFAULT 1,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );
        INSERT OR IGNORE INTO ag_builtin_bot (id, name, color, shape, created_at, updated_at)
        VALUES (1, 'OpenAlgo', 'green', 'hexagon',
                strftime('%Y-%m-%d %H:%M:%f000', 'now'), strftime('%Y-%m-%d %H:%M:%f000', 'now'));
        CREATE TABLE IF NOT EXISTS ag_bot_change (
            id INTEGER PRIMARY KEY,
            user_id TEXT NOT NULL,
            bot_id INTEGER NOT NULL,
            at TEXT NOT NULL,
            actor TEXT NOT NULL,
            field TEXT NOT NULL,
            summary TEXT NOT NULL,
            before TEXT NOT NULL,
            after TEXT NOT NULL,
            restorable INTEGER NOT NULL DEFAULT 0
        );
        CREATE INDEX IF NOT EXISTS ix_ag_bot_change_owner
            ON ag_bot_change (user_id, bot_id, id);",
    )?;
    Ok(())
}

/// A stored list of names. One that cannot be read is an error: read as
/// none, it would mean every toolkit or connector.
fn names(r: &Row<'_>, column: usize) -> rusqlite::Result<Option<Vec<String>>> {
    let Some(stored) = r.get::<_, Option<String>>(column)? else {
        return Ok(None);
    };
    serde_json::from_str(&stored)
        .map(Some)
        .map_err(|e| rusqlite::Error::FromSqlConversionFailure(column, Type::Text, Box::new(e)))
}

fn as_text(names: &Option<Vec<String>>) -> Option<String> {
    names.as_ref().map(|n| json!(n).to_string())
}

fn from_row(r: &Row<'_>) -> rusqlite::Result<Bot> {
    Ok(Bot {
        id: r.get(0)?,
        archived: r.get(1)?,
        position: r.get(2)?,
        name: r.get(3)?,
        description: r.get(4)?,
        instructions: r.get(5)?,
        color: r.get(6)?,
        face_color: r.get(7)?,
        shape: r.get(8)?,
        model_id: r.get(9)?,
        reasoning_effort: r.get(10)?,
        toolkits: names(r, 11)?,
        connectors: names(r, 12)?,
        skills: names(r, 13)?,
        may_trade: r.get(14)?,
        sandbox: r.get(15)?,
        automations_on: r.get(16)?,
        created_at: r.get(17)?,
        updated_at: r.get(18)?,
    })
}

/// One of `user`'s bots, the built-in one for none; `None` when there is no
/// such bot.
pub fn get(conn: &Connection, id: Option<i64>, user: &str) -> Result<Option<Bot>> {
    let Some(id) = id else {
        let sql = concat!(
            "SELECT NULL, 0, 0, ",
            profile!(),
            " FROM ag_builtin_bot WHERE id = 1"
        );
        return Ok(Some(conn.query_row(sql, [], from_row)?));
    };
    let sql = concat!(
        "SELECT id, archived, position, ",
        profile!(),
        " FROM ag_bot WHERE id = ?1 AND user_id = ?2"
    );
    Ok(conn
        .query_row(sql, params![id, user], from_row)
        .optional()?)
}

/// A user's bots in the sidebar's order, the archived ones among them and
/// the built-in one not.
pub fn list(conn: &Connection, user: &str) -> Result<Vec<Bot>> {
    let mut rows = conn.prepare(concat!(
        "SELECT id, archived, position, ",
        profile!(),
        " FROM ag_bot WHERE user_id = ?1 ORDER BY position, id"
    ))?;
    let bots = rows
        .query_map([user], from_row)?
        .collect::<rusqlite::Result<_>>()?;
    Ok(bots)
}

/// How many bots a user made, the archived ones among them.
pub fn count(conn: &Connection, user: &str) -> Result<i64> {
    Ok(conn.query_row(
        "SELECT COUNT(*) FROM ag_bot WHERE user_id = ?1",
        [user],
        |r| r.get(0),
    )?)
}

/// Add a bot; the same bot with its id and times.
pub fn insert(conn: &Connection, user: &str, bot: Bot, now: DateTime<Utc>) -> Result<Bot> {
    let at = stamp(now);
    conn.execute(
        "INSERT INTO ag_bot (user_id, name, description, instructions, color, face_color, shape,
             model_id, reasoning_effort, toolkits, connectors, skills, may_trade, paper,
             automations_on, archived, position, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17,
             ?18, ?18)",
        params![
            user,
            bot.name,
            bot.description,
            bot.instructions,
            bot.color,
            bot.face_color,
            bot.shape,
            bot.model_id,
            bot.reasoning_effort,
            as_text(&bot.toolkits),
            as_text(&bot.connectors),
            as_text(&bot.skills),
            bot.may_trade,
            bot.sandbox,
            bot.automations_on,
            bot.archived,
            bot.position,
            at,
        ],
    )?;
    Ok(Bot {
        id: Some(conn.last_insert_rowid()),
        created_at: at.clone(),
        updated_at: at,
        ..bot
    })
}

/// Store a changed bot; the same bot with its new time. The built-in one
/// has no place in the list to keep.
pub fn save(conn: &Connection, user: &str, bot: Bot, now: DateTime<Utc>) -> Result<Bot> {
    let at = stamp(now);
    let lists = [&bot.toolkits, &bot.connectors, &bot.skills].map(as_text);
    let mut values: Vec<&dyn ToSql> = vec![
        &bot.name,
        &bot.description,
        &bot.instructions,
        &bot.color,
        &bot.face_color,
        &bot.shape,
        &bot.model_id,
        &bot.reasoning_effort,
        &lists[0],
        &lists[1],
        &lists[2],
        &bot.may_trade,
        &bot.sandbox,
        &bot.automations_on,
        &at,
    ];
    let sql = match &bot.id {
        None => concat!("UPDATE ag_builtin_bot SET ", assigned!(), " WHERE id = 1"),
        Some(id) => {
            values.extend([&bot.archived as &dyn ToSql, &bot.position, id, &user]);
            concat!(
                "UPDATE ag_bot SET ",
                assigned!(),
                ", archived = ?16, position = ?17 WHERE id = ?18 AND user_id = ?19"
            )
        }
    };
    conn.execute(sql, values.as_slice())?;
    drop(values);
    Ok(Bot {
        updated_at: at,
        ..bot
    })
}

/// Remove a bot with its history and all it kept: its memory and its skills.
/// Its chats and what they spent stay, under the built-in bot, which forgets
/// from then on what this one was asked to. None when there is no such bot,
/// else what it left waiting: those messages were written to it, and are not
/// asked as the built-in bot unless the trader sends them again.
///
/// What it asked there leaves the Inbox with it.
///
/// An approval that waits in one of them ends here: it was asked for with
/// this bot's switches, and the built-in bot may trade where this one may
/// not, or Live where this one trades in the sandbox.
pub fn delete(
    conn: &Connection,
    id: i64,
    user: &str,
    now: DateTime<Utc>,
) -> Result<Option<Vec<Left>>> {
    let tx = write_transaction(conn)?;
    if tx.execute(
        "DELETE FROM ag_bot WHERE id = ?1 AND user_id = ?2",
        params![id, user],
    )? == 0
    {
        return Ok(None);
    }
    let waiting = bot_deleted(&tx, id, user)?;
    tx.execute(
        "UPDATE ag_paused_run SET expires_at = ?3
         WHERE state = 'paused' AND expires_at > ?3 AND conversation_id IN
             (SELECT id FROM ag_conversation WHERE bot_id = ?1 AND user_id = ?2)",
        params![id, user, stamp(now)],
    )?;
    let owner = Owner {
        user: user.to_string(),
        bot: Some(id),
    };
    transfer::store::bot_deleted(&tx, &owner)?;
    inbox::store::settle_of_bot(&tx, id, user, DELETED, now)?;
    // The one its automations reported into is a plain chat from here on: it
    // is not the built-in bot's for its own.
    tx.execute(
        "UPDATE ag_conversation SET bot_id = NULL, kind = NULLIF(kind, 'main')
         WHERE bot_id = ?1 AND user_id = ?2",
        params![id, user],
    )?;
    tx.execute(
        "UPDATE ag_usage SET bot_id = NULL WHERE bot_id = ?1 AND user_id = ?2",
        params![id, user],
    )?;
    tx.execute(
        "DELETE FROM ag_bot_change WHERE bot_id = ?1 AND user_id = ?2",
        params![id, user],
    )?;
    memory::store::hand_over_forgotten(&tx, &owner, now)?;
    memory::store::delete(&tx, &owner)?;
    learned_skills::store::delete(&tx, &owner)?;
    routines::bot_deleted(&tx, &owner, now)?;
    check_backs::store::forget_bot(&tx, id, user)?;
    watches::store::forget_bot(&tx, id, user)?;
    chat_apps::store::bot_deleted(&tx, id, user)?;
    tx.commit()?;
    Ok(Some(waiting))
}

/// What every bot is called, the built-in one under none.
pub fn bot_names(conn: &Connection) -> Result<HashMap<Option<i64>, String>> {
    let mut rows = conn
        .prepare("SELECT NULL, name FROM ag_builtin_bot UNION ALL SELECT id, name FROM ag_bot")?;
    let found = rows
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(found)
}

/// Every bot that chose a model goes back to the default one (a deleted
/// model's id can be given again). Their automations do not trade on their own
/// any more: the trader let another model do that.
pub fn forget_model(conn: &Connection, model: i64, now: DateTime<Utc>) -> rusqlite::Result<()> {
    routines::store::asks_again_after(conn, model, now)?;
    conn.execute(
        "UPDATE ag_bot SET model_id = NULL WHERE model_id = ?1",
        [model],
    )?;
    conn.execute(
        "UPDATE ag_builtin_bot SET model_id = NULL WHERE model_id = ?1",
        [model],
    )?;
    Ok(())
}

macro_rules! skill_moved {
    ($bots:literal) => {
        concat!(
            "UPDATE ",
            $bots,
            " SET updated_at = ?3, skills =
                 (SELECT json_group_array(name) FROM
                     (SELECT CASE value WHEN ?1 THEN ?2 ELSE value END AS name
                      FROM json_each(",
            $bots,
            ".skills) ORDER BY name)
                  WHERE name IS NOT NULL)
             WHERE skills IS NOT NULL
                 AND EXISTS (SELECT 1 FROM json_each(",
            $bots,
            ".skills) WHERE value = ?1)"
        )
    };
}

/// Move every bot's switch for the skill `name` to its `new` name, or turn it
/// off for all of them. The caller's own write to the skill is in the same
/// transaction.
pub fn move_skill(
    conn: &Connection,
    name: &str,
    new: Option<&str>,
    now: DateTime<Utc>,
) -> Result<()> {
    let at = stamp(now);
    conn.execute(skill_moved!("ag_builtin_bot"), params![name, new, at])?;
    conn.execute(skill_moved!("ag_bot"), params![name, new, at])?;
    Ok(())
}

/// Whether any bot, the built-in one among them, trades in the sandbox.
pub fn any_in_sandbox(conn: &Connection) -> Result<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM ag_builtin_bot WHERE paper = 1)
             OR EXISTS (SELECT 1 FROM ag_bot WHERE paper = 1)",
        [],
        |r| r.get(0),
    )?)
}

/// The built-in bot in the tables that keep something for a bot (the web's
/// `BUILTIN_BOT_KEY`).
fn key(id: Option<i64>) -> i64 {
    id.unwrap_or(0)
}

/// One bot of one trader, as what it keeps is stored under it: its memory
/// and its skills.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Owner {
    pub user: String,
    /// None for the built-in bot.
    pub bot: Option<i64>,
}

impl Owner {
    pub fn key(&self) -> i64 {
        key(self.bot)
    }
}

/// Whether the trader still has the bot. What a bot keeps is written in the
/// transaction that asks this, so an answer that runs on after its bot was
/// deleted leaves nothing behind under its id.
pub fn exists(conn: &Connection, owner: &Owner) -> Result<bool> {
    let Some(id) = owner.bot else {
        return Ok(true);
    };
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM ag_bot WHERE id = ?1 AND user_id = ?2)",
        params![id, owner.user],
        |r| r.get(0),
    )?)
}

/// Keep what one save of the trader's changed.
pub fn record(
    conn: &Connection,
    user: &str,
    id: Option<i64>,
    changes: &[Change],
    now: DateTime<Utc>,
) -> Result<()> {
    let at = stamp(now);
    for c in changes {
        conn.execute(
            "INSERT INTO ag_bot_change (user_id, bot_id, at, actor, field, summary, before, after,
                 restorable)
             VALUES (?1, ?2, ?3, 'person', ?4, ?5, ?6, ?7, ?8)",
            params![
                user,
                key(id),
                at,
                c.field,
                c.summary.chars().take(300).collect::<String>(),
                c.before,
                c.after,
                c.restorable
            ],
        )?;
    }
    conn.execute(
        "DELETE FROM ag_bot_change WHERE user_id = ?1 AND bot_id = ?2 AND id NOT IN (
             SELECT id FROM ag_bot_change WHERE user_id = ?1 AND bot_id = ?2
             ORDER BY id DESC LIMIT ?3)",
        params![user, key(id), CHANGES_KEPT],
    )?;
    Ok(())
}

/// A bot's latest changes, the newest save first and one save's fields in
/// the editor's order, as the page reads them.
pub fn changes(conn: &Connection, user: &str, id: Option<i64>) -> Result<Vec<Value>> {
    let mut rows = conn.prepare(
        "SELECT id, at, actor, field, summary, before, after, restorable FROM ag_bot_change
         WHERE user_id = ?1 AND bot_id = ?2 ORDER BY at DESC, id LIMIT ?3",
    )?;
    let found = rows
        .query_map(params![user, key(id), CHANGES_SHOWN], |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "at": iso(&r.get::<_, String>(1)?),
                "actor": r.get::<_, String>(2)?,
                "field": r.get::<_, String>(3)?,
                "summary": r.get::<_, String>(4)?,
                "before": r.get::<_, String>(5)?,
                "after": r.get::<_, String>(6)?,
                "restorable": r.get::<_, bool>(7)?,
            }))
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(found)
}
