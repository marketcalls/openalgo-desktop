//! The two switches over every automation: Pause all, and each bot's own
//! (the web's `automation_switches.py` and the switches of `agent_db`).
//!
//! An automation runs while its own switch and both of these are on, and its
//! bot is not archived. They are read in the transaction that claims a run,
//! so what the trader has just paused does not start. A switch that cannot be
//! read starts nothing.
//!
//! A bot's check-backs and watches obey the same two (the `automations_on!`
//! of [`crate::agent::check_backs::store`]): one that came due meanwhile
//! starts once both are on, and its lateness counts from then.

use super::store;
use crate::agent::bots::store::{self as bots, Owner};
use crate::agent::bots::{history, Bot, BUILTIN_REF};
use crate::agent::check_backs::store::held_no_more;
use crate::agent::transfer::store::is_from_file;
use crate::error::Result;
use chrono::{DateTime, Utc};
use rusqlite::{Connection, OptionalExtension};
use serde_json::{json, Map, Value};

/// The setting of Pause all, the web's.
const PAUSED: &str = "automations_paused";

/// Whether Pause all is on.
pub fn all_paused(conn: &Connection) -> Result<bool> {
    let sql = "SELECT value FROM ag_setting WHERE key = ?1";
    let stored: Option<Option<String>> = conn.query_row(sql, [PAUSED], |r| r.get(0)).optional()?;
    Ok(stored.flatten().as_deref() == Some("true"))
}

/// Whether the automations of a bot may start runs now.
pub fn may_run(conn: &Connection, bot: Option<i64>) -> Result<bool> {
    if all_paused(conn)? {
        return Ok(false);
    }
    let on = match bot {
        None => conn.query_row(
            "SELECT automations_on FROM ag_builtin_bot WHERE id = 1",
            [],
            |r| r.get(0),
        ),
        Some(id) => conn.query_row(
            "SELECT automations_on AND NOT archived FROM ag_bot WHERE id = ?1",
            [id],
            |r| r.get(0),
        ),
    };
    Ok(on.optional()?.unwrap_or(false))
}

/// What a bot is called in an address.
fn of(bot: Option<i64>) -> String {
    bot.map_or_else(|| BUILTIN_REF.into(), |id| id.to_string())
}

/// Pause all, and "Automations on" of one bot or, for none, of every one of
/// the trader's; and which of them hold something from an imported file, so
/// that the page can say why no automation of theirs trades on its own.
pub fn states(conn: &Connection, user: &str, one: Option<Option<i64>>) -> Result<Value> {
    let named = bots::get(conn, one.flatten(), user)?;
    let others = match one {
        Some(_) => Vec::new(),
        None => bots::list(conn, user)?,
    };
    let bots: Vec<Bot> = named.into_iter().chain(others).collect();
    let on = bots
        .iter()
        .map(|bot| (of(bot.id), json!(bot.automations_on)));
    let on: Map<String, Value> = on.collect();
    let mut from_file = Vec::new();
    for bot in &bots {
        let owner = Owner {
            user: user.into(),
            bot: bot.id,
        };
        if is_from_file(conn, &owner)? {
            from_file.push(of(bot.id));
        }
    }
    Ok(json!({"paused_all": all_paused(conn)?, "on": on, "from_file": from_file}))
}

/// Turn a bot's automations on or off, in the caller's transaction; false
/// when the trader has no such bot. Turned on, none of them runs a time that
/// passed while it was off.
pub fn set_bot(tx: &Connection, owner: &Owner, on: bool, now: DateTime<Utc>) -> Result<bool> {
    let Some(before) = bots::get(tx, owner.bot, &owner.user)? else {
        return Ok(false);
    };
    let mut after = before.clone();
    after.automations_on = on;
    let after = bots::save(tx, &owner.user, after, now)?;
    let told = history::changes(tx, &before, &after);
    bots::record(tx, &owner.user, owner.bot, &told, now)?;
    if on && !before.automations_on {
        store::due_from_now(tx, Some(owner), now)?;
        held_no_more(tx, Some(owner), now)?;
    }
    Ok(true)
}

/// Turn Pause all on or off, in the caller's transaction. Each automation
/// and each bot keeps its own switch; none runs a time that passed meanwhile.
pub fn set_all_paused(tx: &Connection, paused: bool, now: DateTime<Utc>) -> Result<()> {
    if all_paused(tx)? && !paused {
        store::due_from_now(tx, None, now)?;
        held_no_more(tx, None, now)?;
    }
    tx.execute(
        "INSERT INTO ag_setting (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        [PAUSED, if paused { "true" } else { "false" }],
    )?;
    Ok(())
}
