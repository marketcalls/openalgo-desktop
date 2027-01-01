//! What an automation that watches a page keeps (migration
//! `164_agent_routine_page`): the page's address, what the page said when it
//! was read last, and which of its runs asked the bot.

use super::runs::{self, Source, Status};
use super::{read_json, stamp};
use crate::agent::routines::pages::reading::Kept;
use crate::db::sqlite::migrations::add_column;
use crate::error::Result;
use chrono::{DateTime, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::json;

/// Migration `164_agent_routine_page`, with the web's column names.
pub fn migrate(conn: &Connection) -> Result<()> {
    add_column(conn, "ag_routine", "check_spec", "TEXT")?;
    add_column(conn, "ag_routine", "check_state", "TEXT")?;
    add_column(conn, "ag_routine_run", "ai", "INTEGER NOT NULL DEFAULT 1")
}

/// What its page said when it was read last; none before the first time and
/// after its address was changed.
pub fn kept(conn: &Connection, routine: i64) -> Result<Option<Kept>> {
    let sql = "SELECT check_state FROM ag_routine WHERE id = ?1";
    let kept: Option<Option<Kept>> = conn
        .query_row(sql, [routine], |r| read_json(r, 0))
        .optional()?;
    Ok(kept.flatten())
}

/// When its page was read last; none before the first time.
pub fn read_at(conn: &Connection, routine: i64) -> Result<Option<DateTime<Utc>>> {
    let sql = "SELECT json_extract(check_state, '$.at') FROM ag_routine WHERE id = ?1";
    let at: Option<Option<String>> = conn.query_row(sql, [routine], |r| r.get(0)).optional()?;
    let at = at.flatten();
    let at = at.and_then(|at| DateTime::parse_from_rfc3339(&at).ok());
    Ok(at.map(|at| at.with_timezone(&Utc)))
}

/// Keep what its page says now, while `url` is still the page it watches.
pub fn keep(tx: &Connection, routine: i64, url: &str, page: &Kept) -> Result<()> {
    tx.execute(
        "UPDATE ag_routine SET check_state = ?3
         WHERE id = ?1 AND json_extract(check_spec, '$.url') = ?2",
        params![routine, url, json!(page).to_string()],
    )?;
    Ok(())
}

/// A run reads a page first: until it asks the bot it is no AI run, and the
/// daily limit does not count it.
pub fn reads_first(tx: &Connection, run: i64) -> Result<()> {
    tx.execute("UPDATE ag_routine_run SET ai = 0 WHERE id = ?1", [run])?;
    Ok(())
}

/// A run that read its page asks the bot.
pub fn asks_the_bot(tx: &Connection, run: i64) -> Result<()> {
    tx.execute("UPDATE ag_routine_run SET ai = 1 WHERE id = ?1", [run])?;
    Ok(())
}

/// A run read its page and asked nobody. One of its schedule joins the run
/// before it when that ended the same: a page read every minute adds one row,
/// not hundreds.
pub fn was_quiet(tx: &Connection, run: i64, outcome: &str, now: DateTime<Utc>) -> Result<()> {
    tx.execute(
        "UPDATE ag_routine_run
         SET status = ?4, outcome = ?2, started_at = ?3, finished_at = ?3
         WHERE id = ?1 AND status = 'starting'",
        params![run, outcome, stamp(now), Status::Ran.as_str()],
    )?;
    let Some(ended) = runs::get(tx, run)?.filter(|r| r.source == Source::Schedule.as_str()) else {
        return Ok(());
    };
    let before: Option<i64> = tx
        .query_row(
            "SELECT id FROM ag_routine_run
             WHERE id = (SELECT MAX(id) FROM ag_routine_run WHERE routine_id = ?1 AND id < ?2)
               AND status = ?4 AND source = 'schedule' AND outcome = ?3",
            params![ended.routine, run, outcome, Status::Ran.as_str()],
            |r| r.get(0),
        )
        .optional()?;
    let Some(before) = before else {
        return Ok(());
    };
    // Gone first: a time of a schedule has one row.
    tx.execute("DELETE FROM ag_routine_run WHERE id = ?1", [run])?;
    tx.execute(
        "UPDATE ag_routine_run
         SET first_for = COALESCE(first_for, scheduled_for), scheduled_for = ?2,
             times = times + 1, started_at = ?3, finished_at = ?3
         WHERE id = ?1",
        params![before, stamp(ended.scheduled_for), stamp(now)],
    )?;
    Ok(())
}
