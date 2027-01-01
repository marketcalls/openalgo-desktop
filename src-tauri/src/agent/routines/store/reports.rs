//! What a run reports, on its own row (migration
//! `161_agent_routine_reports`, the web's columns).
//!
//! How a run reports is written once, when its answer ends. A report then
//! waits as `held` until it is in its chat, and every step names the state it
//! was read in, so it is written there once.

use super::maybe_moment;
use crate::db::sqlite::migrations::add_column;
use crate::error::Result;
use chrono::{DateTime, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::Value;

/// The notice that makes a message of a chat an automation's report, which no
/// model wrote there.
pub const NOTICE: &str = "report";

/// The longest report and the longest question a run keeps.
const REPORT_CHARS: usize = 8000;
/// The most reports written in one look.
const AT_ONCE: i64 = 50;

/// Migration `161_agent_routine_reports`.
pub fn migrate(conn: &Connection) -> Result<()> {
    for (column, kind) in [
        ("report", "TEXT"),
        ("report_text", "TEXT"),
        ("report_question", "TEXT"),
        ("report_to", "INTEGER"),
    ] {
        add_column(conn, "ag_routine_run", column, kind)?;
    }
    conn.execute_batch(
        "CREATE INDEX IF NOT EXISTS ix_ag_routine_run_held
             ON ag_routine_run (user_id, finished_at) WHERE report = 'held';
         CREATE INDEX IF NOT EXISTS ix_ag_routine_run_report_to
             ON ag_routine_run (report_to);",
    )?;
    Ok(())
}

/// A run found nothing worth the trader's attention, or said nothing at all.
/// False when it had reported by now.
pub fn nothing(tx: &Connection, run: i64, quiet: bool) -> Result<bool> {
    let report = if quiet { "quiet" } else { "none" };
    let written = tx.execute(
        "UPDATE ag_routine_run SET report = ?2 WHERE id = ?1 AND report IS NULL",
        params![run, report],
    )?;
    Ok(written == 1)
}

fn cut(text: &str) -> String {
    text.chars().take(REPORT_CHARS).collect()
}

/// A run's report waits for its chat. False when it had reported by now.
pub fn hold(
    tx: &Connection,
    run: i64,
    text: &str,
    question: Option<&str>,
    chat: i64,
) -> Result<bool> {
    let held = tx.execute(
        "UPDATE ag_routine_run
         SET report = 'held', report_text = ?2, report_question = ?3, report_to = ?4
         WHERE id = ?1 AND report IS NULL",
        params![run, cut(text), question.map(cut), chat],
    )?;
    Ok(held == 1)
}

/// A report that waits for its chat.
#[derive(Debug, Clone, PartialEq)]
pub struct Held {
    pub run: i64,
    pub routine: i64,
    /// Where it goes; none once that chat was deleted.
    pub to: Option<i64>,
    pub text: String,
    pub question: Option<String>,
    pub finished_at: Option<DateTime<Utc>>,
}

/// The reports of `user`'s that wait, in the order their runs ended.
pub fn held(conn: &Connection, user: &str) -> Result<Vec<Held>> {
    let rows = conn
        .prepare(
            "SELECT id, routine_id, report_to, COALESCE(report_text, ''),
                 report_question, finished_at
             FROM ag_routine_run WHERE report = 'held' AND user_id = ?1
             ORDER BY finished_at, id LIMIT ?2",
        )?
        .query_map(params![user, AT_ONCE], |r| {
            Ok(Held {
                run: r.get(0)?,
                routine: r.get(1)?,
                to: r.get(2)?,
                text: r.get(3)?,
                question: r.get(4)?,
                finished_at: maybe_moment(r, 5)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// Point a report that waits at another chat.
pub fn moved(tx: &Connection, run: i64, chat: i64) -> Result<()> {
    tx.execute(
        "UPDATE ag_routine_run SET report_to = ?2 WHERE id = ?1 AND report = 'held'",
        params![run, chat],
    )?;
    Ok(())
}

/// A report is in `chat`: the chat its run worked in, while that is there.
/// None when it was written by now, or goes to another chat.
pub fn written(tx: &Connection, held: &Held, chat: i64) -> Result<Option<Option<i64>>> {
    let report = match held.question {
        Some(_) => "asked",
        None => "posted",
    };
    let sql = "UPDATE ag_routine_run SET report = ?2
               WHERE id = ?1 AND report = 'held' AND report_to = ?3
               RETURNING (SELECT id FROM ag_conversation WHERE id = conversation_id)";
    let written = tx.query_row(sql, params![held.run, report, chat], |r| r.get(0));
    Ok(written.optional()?)
}

/// A report as its chat holds it.
#[derive(Debug, Clone, PartialEq)]
pub struct Reported {
    pub text: String,
    /// What its message says of it ([`NOTICE`]).
    pub notice: Value,
}

/// The newest `most` reports in a chat below the message `after`, the newest
/// first. Read from the chat itself, so one stays what the trader sees of it
/// when its automation is gone.
pub fn in_chat(conn: &Connection, chat: i64, after: i64, most: i64) -> Result<Vec<Reported>> {
    let rows = conn
        .prepare(
            "SELECT m.content, n.value FROM ag_message m, json_each(m.notices) n
             WHERE m.conversation_id = ?1 AND m.id > ?2 AND m.role = 'assistant'
               AND json_extract(n.value, '$.type') = ?4
             ORDER BY m.id DESC LIMIT ?3",
        )?
        .query_map(params![chat, after, most, NOTICE], |r| {
            let notice: String = r.get(1)?;
            Ok(Reported {
                text: r.get(0)?,
                notice: serde_json::from_str(&notice).unwrap_or_default(),
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}
