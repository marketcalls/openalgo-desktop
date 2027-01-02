//! The runs of automations, and the times that did not run.
//!
//! A run is open until `finished_at` is set: it starts, answers, or a call in
//! it waits for the trader. What is written of an open run names what it was
//! read as, so of two that close it one does.

use super::orders::OrderCall;
use super::{chats, maybe_moment, moment, read_json, shown};
use crate::agent::conversations::store::stamp;
use crate::error::Result;
use chrono::{DateTime, Duration, Utc};
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde_json::{json, Value};

/// The newest runs an automation keeps.
const KEPT: i64 = 200;
/// The newest runs the page lists.
pub const SHOWN: i64 = 50;
/// How long a run that counts for a day is kept: longer than a day in India.
const COUNTED_FOR: Duration = Duration::hours(24);
/// The longest reason a row keeps.
const OUTCOME_CHARS: usize = 300;

/// What became of a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// It was called, and waits for its turn ([`super::calls`]).
    Waiting,
    /// It has its row, and its answer is being started.
    Starting,
    /// It answered, or does.
    Started,
    /// It ran its script, or looked at what it watches, and asked nobody
    /// ([`super::pages`], [`super::scripts`]).
    Ran,
    /// It could not start.
    Failed,
    /// OpenAlgo was not running at its time.
    Missed,
    /// Its time was passed by.
    Skipped,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Waiting => "waiting",
            Status::Starting => "starting",
            Status::Started => "started",
            Status::Ran => "ran",
            Status::Failed => "failed",
            Status::Missed => "missed",
            Status::Skipped => "skipped",
        }
    }
}

/// What started a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Schedule,
    /// The trader, with Run now.
    Manual,
    /// Something that happened to an order or a position.
    Event,
    /// A call to its address.
    Webhook,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Source::Schedule => "schedule",
            Source::Manual => "manual",
            Source::Event => "event",
            Source::Webhook => "webhook",
        }
    }

    /// The source a row names.
    pub fn named(name: &str) -> Option<Source> {
        [
            Source::Schedule,
            Source::Manual,
            Source::Event,
            Source::Webhook,
        ]
        .into_iter()
        .find(|source| source.as_str() == name)
    }
}

/// A run to record.
#[derive(Debug, Clone, Copy)]
pub struct NewRun<'a> {
    pub routine: i64,
    pub user: &'a str,
    pub scheduled_for: DateTime<Utc>,
    pub source: Source,
    pub status: Status,
    pub outcome: Option<&'a str>,
}

/// One run as it is kept.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub id: i64,
    pub routine: i64,
    pub scheduled_for: DateTime<Utc>,
    pub source: String,
    pub status: String,
    pub outcome: Option<String>,
    /// It asked the bot, which the daily limit counts.
    pub ai: bool,
    /// How many times this row stands for, and the first of them.
    pub times: i64,
    pub first_for: Option<DateTime<Utc>>,
    pub chat: Option<i64>,
    /// The answer's run.
    pub run_id: Option<String>,
    /// How it reported ([`super::reports`]), and into which chat.
    pub report: Option<String>,
    pub report_to: Option<i64>,
    /// How each alert channel took it, by the channel's name.
    pub sent: Option<Value>,
    /// The orders it placed with nobody asked.
    pub orders: Vec<OrderCall>,
    /// What its script found, and how long it took.
    pub output: Option<String>,
    pub duration_ms: Option<i64>,
    pub started_at: Option<DateTime<Utc>>,
    pub finished_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

impl Run {
    /// It was called, and waits for its turn.
    pub fn is_waiting(&self) -> bool {
        self.status == Status::Waiting.as_str()
    }

    /// The web's `routine_run_to_dict`. A script here has no errors beside the
    /// reason its run failed with, which is the outcome.
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "routine_id": self.routine,
            "scheduled_for": shown(Some(self.scheduled_for)),
            "status": self.status,
            "manual": self.source == Source::Manual.as_str(),
            "source": self.source,
            "conversation_id": self.chat,
            "outcome": self.outcome,
            "times": self.times,
            "first_for": shown(self.first_for),
            "started_at": shown(self.started_at),
            "ai": self.ai,
            "output": self.output,
            "errors": null,
            "duration_ms": self.duration_ms,
            "orders": self.orders.iter().map(OrderCall::to_json).collect::<Vec<_>>(),
            "report": self.report,
            "report_to": self.report_to,
            "finished_at": shown(self.finished_at),
            "sent": self.sent.clone().unwrap_or_else(|| json!({})),
            "created_at": shown(Some(self.created_at)),
        })
    }

    fn from_row(r: &Row<'_>) -> rusqlite::Result<Run> {
        Ok(Run {
            id: r.get(0)?,
            routine: r.get(1)?,
            scheduled_for: moment(r, 2)?,
            source: r.get(3)?,
            status: r.get(4)?,
            outcome: r.get(5)?,
            times: r.get(6)?,
            first_for: maybe_moment(r, 7)?,
            chat: r.get(8)?,
            run_id: r.get(9)?,
            report: r.get(10)?,
            report_to: r.get(11)?,
            started_at: maybe_moment(r, 12)?,
            finished_at: maybe_moment(r, 13)?,
            created_at: moment(r, 14)?,
            sent: read_json(r, 15)?,
            ai: r.get(16)?,
            orders: read_json(r, 17)?.unwrap_or_default(),
            output: r.get(18)?,
            duration_ms: r.get(19)?,
        })
    }
}

/// The one reading of runs.
macro_rules! runs {
    ($which:literal) => {
        concat!(
            "SELECT id, routine_id, scheduled_for, source, status, outcome, times, first_for, \
             conversation_id, run_id, report, report_to, started_at, finished_at, created_at, \
             sent, ai, orders, output, duration_ms FROM ag_routine_run WHERE ",
            $which
        )
    };
}

/// An automation's newest `limit` runs, the newest first.
pub fn newest(conn: &Connection, routine: i64, limit: i64) -> Result<Vec<Run>> {
    let rows = conn
        .prepare(runs!("routine_id = ?1 ORDER BY id DESC LIMIT ?2"))?
        .query_map(params![routine, limit], Run::from_row)?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// One run.
pub fn get(conn: &Connection, id: i64) -> Result<Option<Run>> {
    Ok(conn
        .query_row(runs!("id = ?1"), [id], Run::from_row)
        .optional()?)
}

fn cut(outcome: &str) -> String {
    outcome.chars().take(OUTCOME_CHARS).collect()
}

/// Record a run; its id, or none when its scheduled time has one already.
/// Drops the oldest past [`KEPT`].
pub fn claim(tx: &Connection, run: &NewRun<'_>, now: DateTime<Utc>) -> Result<Option<i64>> {
    let open = matches!(run.status, Status::Starting | Status::Started);
    let added = tx.execute(
        "INSERT OR IGNORE INTO ag_routine_run
             (routine_id, user_id, scheduled_for, source, status, outcome, finished_at,
              created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            run.routine,
            run.user,
            stamp(run.scheduled_for),
            run.source.as_str(),
            run.status.as_str(),
            run.outcome.map(cut),
            (!open).then(|| stamp(now)),
            stamp(now),
        ],
    )?;
    if added == 0 {
        return Ok(None);
    }
    let id = tx.last_insert_rowid();
    trim(tx, run.routine, now)?;
    Ok(Some(id))
}

/// Drop the oldest runs past [`KEPT`], each with its chat unless the trader
/// wrote in it: none that is open, none that counts for the day, and never
/// the newest scheduled time, which says what has run.
pub(super) fn trim(tx: &Connection, routine: i64, now: DateTime<Utc>) -> Result<()> {
    let old: Vec<(i64, Option<i64>)> = tx
        .prepare(
            "SELECT id, conversation_id FROM ag_routine_run
             WHERE routine_id = ?1 AND finished_at IS NOT NULL
               AND id <= COALESCE((SELECT id FROM ag_routine_run WHERE routine_id = ?1
                                   ORDER BY id DESC LIMIT 1 OFFSET ?2), 0)
               AND NOT (source <> 'manual' AND status = 'started' AND started_at >= ?3)
               AND id <> COALESCE((SELECT id FROM ag_routine_run
                                   WHERE routine_id = ?1 AND source = 'schedule'
                                   ORDER BY scheduled_for DESC LIMIT 1), 0)",
        )?
        .query_map(params![routine, KEPT, stamp(now - COUNTED_FOR)], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    for (id, chat) in old {
        if let Some(chat) = chat {
            chats::drop_of_run(tx, chat)?;
        }
        tx.execute("DELETE FROM ag_routine_run WHERE id = ?1", [id])?;
    }
    Ok(())
}

/// Record a time or a call that did not run, and why. It joins the newest row
/// when that is one skipped for the same reason: an automation every
/// minute behind a long run adds one row, not hundreds.
pub fn skip(tx: &Connection, time: &NewRun<'_>, now: DateTime<Utc>) -> Result<bool> {
    let why = cut(time.outcome.unwrap_or_default());
    let joined = tx.execute(
        "UPDATE ag_routine_run
         SET first_for = COALESCE(first_for, scheduled_for), scheduled_for = ?2,
             times = times + 1, finished_at = ?4
         WHERE id = (SELECT MAX(id) FROM ag_routine_run WHERE routine_id = ?1)
           AND status = 'skipped' AND source = ?5 AND outcome = ?3
           AND scheduled_for < ?2
           AND NOT EXISTS (SELECT 1 FROM ag_routine_run
                           WHERE routine_id = ?1 AND source = 'schedule' AND scheduled_for = ?2)",
        params![
            time.routine,
            stamp(time.scheduled_for),
            why,
            stamp(now),
            time.source.as_str(),
        ],
    )?;
    if joined == 1 {
        return Ok(true);
    }
    Ok(claim(tx, time, now)?.is_some())
}

/// The newest time of its schedule an automation has a row for.
pub fn last_scheduled(conn: &Connection, routine: i64) -> Result<Option<DateTime<Utc>>> {
    let sql = "SELECT MAX(scheduled_for) FROM ag_routine_run
               WHERE routine_id = ?1 AND source = 'schedule'";
    Ok(conn.query_row(sql, [routine], |r| maybe_moment(r, 0))?)
}

/// How many runs count against the day that began at `since`: those its
/// trigger started in it, and one that is being started. What the trader
/// starts never counts, nor does a run that only read its page.
pub fn counted_since(conn: &Connection, routine: i64, since: DateTime<Utc>) -> Result<i64> {
    let sql = "SELECT COUNT(*) FROM ag_routine_run
               WHERE routine_id = ?1 AND source <> 'manual' AND ai = 1
                 AND (status = 'starting' OR (status = 'started' AND started_at >= ?2))";
    Ok(conn.query_row(sql, params![routine, stamp(since)], |r| r.get(0))?)
}

/// The chat a run answers in.
pub fn answers_in(tx: &Connection, id: i64, chat: i64) -> Result<()> {
    tx.execute(
        "UPDATE ag_routine_run SET conversation_id = ?2 WHERE id = ?1",
        [id, chat],
    )?;
    Ok(())
}

/// The answer of a run has begun: its run is kept, and false when it has
/// ended by now, which has written that itself ([`ended`]).
pub fn started(tx: &Connection, id: i64, run_id: &str, at: DateTime<Utc>) -> Result<bool> {
    let begun = tx.execute(
        "UPDATE ag_routine_run SET status = 'started', run_id = ?2, started_at = ?3
         WHERE id = ?1 AND status = 'starting'",
        params![id, run_id, stamp(at)],
    )?;
    Ok(begun == 1)
}

/// A run could not start, and why.
pub fn failed(tx: &Connection, id: i64, why: &str, now: DateTime<Utc>) -> Result<bool> {
    let failed = tx.execute(
        "UPDATE ag_routine_run SET status = 'failed', outcome = ?2, finished_at = ?3
         WHERE id = ?1 AND status = 'starting'",
        params![id, cut(why), stamp(now)],
    )?;
    Ok(failed == 1)
}

/// Give back a run that could not start yet: its time is due again.
pub fn give_back(tx: &Connection, id: i64) -> Result<()> {
    tx.execute(
        "DELETE FROM ag_routine_run WHERE id = ?1 AND status = 'starting'",
        [id],
    )?;
    Ok(())
}

/// The answer of a run has ended, with a word on how where it did not end
/// well; true for whoever closes it. It may have ended before [`started`]
/// was told that it began.
pub fn ended(
    tx: &Connection,
    id: i64,
    run_id: &str,
    outcome: Option<&str>,
    now: DateTime<Utc>,
) -> Result<bool> {
    let closed = tx.execute(
        "UPDATE ag_routine_run
         SET status = 'started', run_id = ?2, started_at = COALESCE(started_at, ?4),
             finished_at = ?4, outcome = ?3
         WHERE id = ?1 AND finished_at IS NULL AND status IN ('starting', 'started')
           AND (run_id IS NULL OR run_id = ?2)",
        params![id, run_id, outcome.map(cut), stamp(now)],
    )?;
    Ok(closed == 1)
}

/// Whether the run has its row yet.
pub fn exists(conn: &Connection, id: i64) -> Result<bool> {
    let sql = "SELECT EXISTS (SELECT 1 FROM ag_routine_run WHERE id = ?1)";
    Ok(conn.query_row(sql, [id], |r| r.get(0))?)
}

/// A run that has not ended.
#[derive(Debug, Clone)]
pub struct OpenRun {
    pub id: i64,
    pub routine: i64,
    pub chat: Option<i64>,
    /// None while its answer is being started.
    pub run_id: Option<String>,
    pub created_at: DateTime<Utc>,
    /// A call in it waits for the trader.
    pub waits: bool,
    /// Its approval ran out, or was taken back.
    pub unanswered: bool,
}

/// The runs of `user`'s automations that have begun and not ended.
pub fn open(conn: &Connection, user: &str) -> Result<Vec<OpenRun>> {
    let rows = conn
        .prepare(
            "SELECT r.id, r.routine_id, r.conversation_id, r.run_id, r.created_at,
                 COALESCE(p.state, '')
             FROM ag_routine_run r LEFT JOIN ag_paused_run p ON p.run_id = r.run_id
             WHERE r.finished_at IS NULL AND r.user_id = ?1 AND r.status <> 'waiting'
             ORDER BY r.id",
        )?
        .query_map([user], |r| {
            let state: String = r.get(5)?;
            Ok(OpenRun {
                id: r.get(0)?,
                routine: r.get(1)?,
                chat: r.get(2)?,
                run_id: r.get(3)?,
                created_at: moment(r, 4)?,
                waits: state == "paused",
                unanswered: state == "expired",
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// Whether a run of the automation waits for its turn, is being started or
/// answers now. One that waits for the trader holds up no other.
pub fn is_running(conn: &Connection, routine: i64) -> Result<bool> {
    is_running_beside(conn, routine, 0)
}

/// [`is_running`], of the runs other than `run`.
pub fn is_running_beside(conn: &Connection, routine: i64, run: i64) -> Result<bool> {
    let sql = "SELECT EXISTS (
                   SELECT 1 FROM ag_routine_run r LEFT JOIN ag_paused_run p ON p.run_id = r.run_id
                   WHERE r.routine_id = ?1 AND r.finished_at IS NULL AND r.id <> ?2
                     AND COALESCE(p.state, '') NOT IN ('paused', 'expired'))";
    Ok(conn.query_row(sql, [routine, run], |r| r.get(0))?)
}

/// Whether a run of the automation waits for the trader's approval.
pub fn waits_for_approval(conn: &Connection, routine: i64) -> Result<bool> {
    let sql = "SELECT EXISTS (
                   SELECT 1 FROM ag_routine_run r JOIN ag_paused_run p ON p.run_id = r.run_id
                   WHERE r.routine_id = ?1 AND r.finished_at IS NULL AND p.state = 'paused')";
    Ok(conn.query_row(sql, [routine], |r| r.get(0))?)
}

/// Whether a time of its schedule was taken at `since` or later.
pub fn any_taken_since(conn: &Connection, routine: i64, since: DateTime<Utc>) -> Result<bool> {
    let sql = "SELECT EXISTS (
                   SELECT 1 FROM ag_routine_run
                   WHERE routine_id = ?1 AND source = 'schedule' AND created_at >= ?2)";
    Ok(conn.query_row(sql, params![routine, stamp(since)], |r| r.get(0))?)
}
