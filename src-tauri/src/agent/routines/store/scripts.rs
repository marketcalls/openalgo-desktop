//! What an automation made of code keeps (migration
//! `183_agent_routine_script`): its script and chart, the script the trader
//! approved, the newest bar a run has looked at, and what each run said.

use super::runs::Status;
use crate::agent::routines::script::Script;
use crate::db::sqlite::migrations::add_column;
use crate::error::Result;
use chrono::{DateTime, Utc};
use rusqlite::{params, Connection, OptionalExtension};

/// Migration `183_agent_routine_script`, with the web's column names where it
/// has them: `chart` and `seen_bar` are the desktop's.
pub fn migrate(conn: &Connection) -> Result<()> {
    for (column, kind) in [
        ("code", "TEXT"),
        ("chart", "TEXT"),
        ("time_limit", "INTEGER"),
        ("approved_code", "TEXT"),
        ("seen_bar", "INTEGER"),
    ] {
        add_column(conn, "ag_routine", column, kind)?;
    }
    add_column(conn, "ag_routine_run", "output", "TEXT")?;
    add_column(conn, "ag_routine_run", "duration_ms", "INTEGER")
}

/// The trader has read `script` whole and said that it may run. SECURITY: only
/// what shows them all of it calls this, in the transaction that stored it.
pub fn approve(tx: &Connection, routine: i64, script: &Script) -> Result<()> {
    tx.execute(
        "UPDATE ag_routine SET approved_code = ?2 WHERE id = ?1",
        params![routine, script.hash()],
    )?;
    Ok(())
}

/// The newest bar a run of its script has looked at, in seconds since 1970;
/// none before the first and after another script was stored.
pub fn seen_bar(conn: &Connection, routine: i64) -> Result<Option<i64>> {
    let sql = "SELECT seen_bar FROM ag_routine WHERE id = ?1";
    let bar: Option<Option<i64>> = conn.query_row(sql, [routine], |r| r.get(0)).optional()?;
    Ok(bar.flatten())
}

/// A run has looked at every bar up to `bar`.
pub fn saw(tx: &Connection, routine: i64, bar: i64) -> Result<()> {
    tx.execute(
        "UPDATE ag_routine SET seen_bar = ?2 WHERE id = ?1",
        [routine, bar],
    )?;
    Ok(())
}

/// Keep what a run of a script found, where it did, and how long it took.
pub fn said(tx: &Connection, run: i64, found: Option<&str>, took_ms: i64) -> Result<()> {
    tx.execute(
        "UPDATE ag_routine_run SET output = ?2, duration_ms = ?3 WHERE id = ?1",
        params![run, found, took_ms],
    )?;
    Ok(())
}

/// A run of a script has ended with something to tell; true for whoever
/// closes it.
pub fn ran(tx: &Connection, run: i64, now: DateTime<Utc>) -> Result<bool> {
    let closed = tx.execute(
        "UPDATE ag_routine_run SET status = ?2, started_at = ?3, finished_at = ?3
         WHERE id = ?1 AND status = ?4",
        params![
            run,
            Status::Ran.as_str(),
            super::stamp(now),
            Status::Starting.as_str()
        ],
    )?;
    Ok(closed == 1)
}
