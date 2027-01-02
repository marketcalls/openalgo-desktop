//! The runs something outside a chat started: an event, a call (migration
//! `162_agent_routine_calls`, the web's columns).
//!
//! What came is a row of its own from the start, `waiting` until the clock
//! gives it its turn, so it is not lost when OpenAlgo stops in between, and
//! the same thing told twice finds its row ([`NewCall::delivery`]).

use super::runs::{self, Source};
use super::{maybe_moment, moment, read_json, Routine};
use crate::agent::conversations::store::stamp;
use crate::db::sqlite::migrations::add_column;
use crate::error::Result;
use chrono::{DateTime, Duration, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::json;

/// How long it is remembered that an event was noticed: as long as the
/// strategy book knows whose an order is.
const NOTICED_FOR: Duration = Duration::days(30);

/// How long the same body sent again is the same call.
const SAME_WITHIN: Duration = Duration::seconds(60);

/// Migration `162_agent_routine_calls`.
pub fn migrate(conn: &Connection) -> Result<()> {
    add_column(conn, "ag_routine", "event", "TEXT")?;
    add_column(conn, "ag_routine_run", "delivery", "TEXT")?;
    add_column(conn, "ag_routine_run", "said", "TEXT")?;
    conn.execute_batch(
        "CREATE UNIQUE INDEX IF NOT EXISTS ux_ag_routine_run_delivery
            ON ag_routine_run (routine_id, delivery) WHERE delivery IS NOT NULL;
        CREATE INDEX IF NOT EXISTS ix_ag_routine_run_waiting
            ON ag_routine_run (user_id) WHERE status = 'waiting';
        CREATE TABLE IF NOT EXISTS ag_routine_noticed (
            event TEXT PRIMARY KEY,
            noticed_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS ix_ag_routine_noticed_at
            ON ag_routine_noticed (noticed_at);
        CREATE TABLE IF NOT EXISTS ag_connector_call (
            id INTEGER PRIMARY KEY,
            began_at TEXT NOT NULL,
            ended_at TEXT
        );
        CREATE INDEX IF NOT EXISTS ix_ag_connector_call_began
            ON ag_connector_call (began_at);",
    )?;
    Ok(())
}

/// What came, as the run it starts is told of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Said {
    /// What happened, in OpenAlgo's own words; empty for a call.
    pub happened: String,
    /// What somebody outside OpenAlgo wrote of it.
    pub text: String,
}

/// What makes an event or a call the same when it comes again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Delivery {
    /// A name it has: an event's own, or the one its sender gave it.
    Named(String),
    /// A call is known by what it says alone, and so for [`SAME_WITHIN`]
    /// only: a sender that thinks the first did not arrive sends it again,
    /// and an alert may say the same thing later.
    Unnamed(String),
}

/// An event or a call to record for one automation.
#[derive(Debug, Clone, Copy)]
pub struct NewCall<'a> {
    pub source: Source,
    pub delivery: &'a Delivery,
    pub said: &'a Said,
}

/// Record a run that waits for its turn. Refused by the table when this
/// delivery has one: the caller looks first ([`delivered`]).
pub fn wait(
    tx: &Connection,
    routine: &Routine,
    call: NewCall<'_>,
    now: DateTime<Utc>,
) -> Result<i64> {
    let delivery = match call.delivery {
        Delivery::Named(name) => name.clone(),
        Delivery::Unnamed(body) => format!("{}@{}", body, stamp(now)),
    };
    tx.execute(
        "INSERT INTO ag_routine_run
             (routine_id, user_id, scheduled_for, source, status, delivery, said, created_at)
         VALUES (?1, ?2, ?3, ?4, 'waiting', ?5, ?6, ?3)",
        params![
            routine.id,
            routine.owner.user,
            stamp(now),
            call.source.as_str(),
            delivery,
            json!(call.said).to_string(),
        ],
    )?;
    let run = tx.last_insert_rowid();
    runs::trim(tx, routine.id, now)?;
    Ok(run)
}

/// The run a delivery has.
pub fn delivered(
    conn: &Connection,
    routine: i64,
    delivery: &Delivery,
    now: DateTime<Utc>,
) -> Result<Option<i64>> {
    let row = match delivery {
        Delivery::Named(name) => conn.query_row(
            "SELECT id FROM ag_routine_run WHERE routine_id = ?1 AND delivery = ?2",
            params![routine, name],
            |r| r.get(0),
        ),
        Delivery::Unnamed(body) => conn.query_row(
            "SELECT id FROM ag_routine_run
             WHERE routine_id = ?1 AND substr(delivery, 1, length(?2)) = ?2 AND created_at > ?3
             ORDER BY id DESC LIMIT 1",
            params![routine, format!("{}@", body), stamp(now - SAME_WITHIN)],
            |r| r.get(0),
        ),
    };
    Ok(row.optional()?)
}

/// How many events and calls an automation took on since `since`, those that
/// were skipped aside.
pub fn taken_on_since(conn: &Connection, routine: i64, since: DateTime<Utc>) -> Result<i64> {
    let sql = "SELECT COUNT(*) FROM ag_routine_run
               WHERE routine_id = ?1 AND source NOT IN ('schedule', 'manual')
                 AND status <> 'skipped' AND created_at >= ?2";
    Ok(conn.query_row(sql, params![routine, stamp(since)], |r| r.get(0))?)
}

/// A run that waits for its turn.
#[derive(Debug, Clone, PartialEq)]
pub struct WaitingRun {
    pub id: i64,
    pub routine: i64,
    pub at: DateTime<Utc>,
    pub source: Source,
    pub said: Said,
}

const WAITING: &str = "SELECT id, routine_id, scheduled_for, source, said FROM ag_routine_run
     WHERE status = 'waiting' AND user_id = ?1 AND (?2 = 0 OR id = ?2) ORDER BY id";

/// The runs of `user`'s automations that wait for their turn, the earliest
/// first; only the one of `run` for a number that is not 0.
pub fn waiting(conn: &Connection, user: &str, run: i64) -> Result<Vec<WaitingRun>> {
    let rows = conn
        .prepare(WAITING)?
        .query_map(params![user, run], |r| {
            let source: String = r.get(3)?;
            Ok(WaitingRun {
                id: r.get(0)?,
                routine: r.get(1)?,
                at: moment(r, 2)?,
                source: Source::named(&source)
                    .ok_or_else(|| rusqlite::Error::InvalidColumnName(source))?,
                said: read_json(r, 4)?.ok_or(rusqlite::Error::InvalidQuery)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// Its turn has come; false when it waits no more.
pub fn take(tx: &Connection, run: i64) -> Result<bool> {
    let sql = "UPDATE ag_routine_run SET status = 'starting' WHERE id = ?1 AND status = 'waiting'";
    Ok(tx.execute(sql, [run])? == 1)
}

/// It could not start yet, and waits again.
pub fn wait_again(tx: &Connection, run: i64) -> Result<()> {
    tx.execute(
        "UPDATE ag_routine_run SET status = 'waiting', conversation_id = NULL
         WHERE id = ?1 AND status = 'starting'",
        [run],
    )?;
    Ok(())
}

/// It will not run, and why; false when it waits no more.
pub fn pass_by(tx: &Connection, run: i64, why: &str, now: DateTime<Utc>) -> Result<bool> {
    let passed = tx.execute(
        "UPDATE ag_routine_run SET status = 'skipped', outcome = ?2, finished_at = ?3
         WHERE id = ?1 AND status = 'waiting'",
        params![run, why, stamp(now)],
    )?;
    Ok(passed == 1)
}

/// What came has been told to its run, or will not be: it is kept no longer.
pub fn forget_said(tx: &Connection, run: i64) -> Result<()> {
    tx.execute("UPDATE ag_routine_run SET said = NULL WHERE id = ?1", [run])?;
    Ok(())
}

/// Note that an event was noticed; false when it was before, by whoever and
/// however long ago (up to [`NOTICED_FOR`]).
pub fn first_notice(tx: &Connection, event: &str, now: DateTime<Utc>) -> Result<bool> {
    tx.execute(
        "DELETE FROM ag_routine_noticed WHERE noticed_at < ?1",
        [stamp(now - NOTICED_FOR)],
    )?;
    let noted = tx.execute(
        "INSERT OR IGNORE INTO ag_routine_noticed (event, noticed_at) VALUES (?1, ?2)",
        params![event, stamp(now)],
    )?;
    Ok(noted == 1)
}

/// Whether an event was noticed before.
pub fn noticed(conn: &Connection, event: &str) -> Result<bool> {
    let sql = "SELECT EXISTS(SELECT 1 FROM ag_routine_noticed WHERE event = ?1)";
    Ok(conn.query_row(sql, [event], |r| r.get(0))?)
}

/// A tool of a connector is being called; the call's number. What it does
/// there is not known here, only when it was under way.
pub fn connector_begins(tx: &Connection, now: DateTime<Utc>) -> Result<i64> {
    tx.execute(
        "DELETE FROM ag_connector_call WHERE began_at < ?1",
        [stamp(now - NOTICED_FOR)],
    )?;
    tx.execute(
        "INSERT INTO ag_connector_call (began_at) VALUES (?1)",
        [stamp(now)],
    )?;
    Ok(tx.last_insert_rowid())
}

pub fn connector_ended(tx: &Connection, call: i64, now: DateTime<Utc>) -> Result<()> {
    tx.execute(
        "UPDATE ag_connector_call SET ended_at = ?2 WHERE id = ?1",
        params![call, stamp(now)],
    )?;
    Ok(())
}

/// When a connector's tool was called, and when it answered; none for one
/// that did not.
pub type ConnectorCall = (DateTime<Utc>, Option<DateTime<Utc>>);

/// When the connectors' tools were called since `since`.
pub fn connector_calls(conn: &Connection, since: DateTime<Utc>) -> Result<Vec<ConnectorCall>> {
    let calls = conn
        .prepare("SELECT began_at, ended_at FROM ag_connector_call WHERE began_at >= ?1")?
        .query_map([stamp(since)], |r| Ok((moment(r, 0)?, maybe_moment(r, 1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(calls)
}
