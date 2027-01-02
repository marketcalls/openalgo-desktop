//! What a run reports, on its own row (migration
//! `161_agent_routine_reports`, the web's columns).
//!
//! How a run reports is written once, when its answer ends. A report then
//! waits as `held` until it is in its chat, and every step names the state it
//! was read in, so it is written there once.

use super::{maybe_moment, shown, Options};
use crate::agent::also_send::deliver::DELIVERED;
use crate::agent::also_send::SendTo;
use crate::agent::conversations::store::{stamp, Message};
use crate::db::sqlite::migrations::add_column;
use crate::db::sqlite::write_transaction;
use crate::error::Result;
use crate::messaging::channels::ChannelName;
use chrono::{DateTime, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Map, Value};

/// The notice that makes a message of a chat an automation's report, which no
/// model wrote there.
pub const NOTICE: &str = "report";

/// What an automation is called where its name is not known.
pub const UNNAMED: &str = "An automation";

/// The longest report and the longest question a run keeps.
pub const REPORT_CHARS: usize = 8000;
/// The longest notice of what could not be sent.
const ERROR_CHARS: usize = 300;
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
    add_column(conn, "ag_routine_run", "sent", "TEXT")?;
    add_column(conn, "ag_routine", "delivery_error", "TEXT")?;
    add_column(conn, "ag_routine", "delivery_failed_at", "TEXT")?;
    conn.execute_batch(
        "CREATE INDEX IF NOT EXISTS ix_ag_routine_run_held
             ON ag_routine_run (user_id, finished_at) WHERE report = 'held';
         CREATE INDEX IF NOT EXISTS ix_ag_routine_run_report_to
             ON ag_routine_run (report_to);",
    )?;
    Ok(())
}

/// Migration `210_agent_report_alert`: what the alert of a held report's
/// question says ([`keep_alert`]).
pub fn migrate_alert(conn: &Connection) -> Result<()> {
    add_column(conn, "ag_routine_run", "report_alert", "TEXT")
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

/// Keep what the alert of a held report's question will say: its `words`, in
/// the transaction that holds it. Nothing for a report that asks nothing.
pub fn keep_alert(tx: &Connection, run: i64, words: impl Fn(&str) -> String) -> Result<()> {
    let sql = "SELECT report_question FROM ag_routine_run
               WHERE id = ?1 AND report = 'held' AND report_question IS NOT NULL";
    let question: Option<String> = tx.query_row(sql, [run], |r| r.get(0)).optional()?;
    if let Some(question) = question {
        tx.execute(
            "UPDATE ag_routine_run SET report_alert = ?2 WHERE id = ?1",
            params![run, words(&question)],
        )?;
    }
    Ok(())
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
    /// What the alert of its question says ([`keep_alert`]).
    pub alert: Option<String>,
    pub finished_at: Option<DateTime<Utc>>,
}

/// The reports of `user`'s that wait, in the order their runs ended.
pub fn held(conn: &Connection, user: &str) -> Result<Vec<Held>> {
    let rows = conn
        .prepare(
            "SELECT id, routine_id, report_to, COALESCE(report_text, ''),
                 report_question, finished_at, report_alert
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
                alert: r.get(6)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// Whether the report of a run is still on its way to its chat.
pub fn waits(conn: &Connection, run: i64) -> Result<bool> {
    let sql = "SELECT EXISTS (SELECT 1 FROM ag_routine_run WHERE id = ?1 AND report = 'held')";
    Ok(conn.query_row(sql, [run], |r| r.get(0))?)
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

/// The alert channels the report of a run also goes to.
pub fn sends_to(conn: &Connection, run: i64) -> Result<SendTo> {
    let sql = "SELECT r.options FROM ag_routine r
               JOIN ag_routine_run n ON n.routine_id = r.id WHERE n.id = ?1";
    let options: Option<String> = conn.query_row(sql, [run], |r| r.get(0)).optional()?;
    Ok(match options {
        Some(options) => serde_json::from_str::<Options>(&options)?.to,
        None => SendTo::default(),
    })
}

/// Keep how `channel` took a run's report. What could not be sent is then
/// the automation's own notice, until a later report goes through: an older
/// run's late failure never stands over a newer one's.
pub fn record_sent(
    conn: &Connection,
    run: i64,
    channel: ChannelName,
    how: &str,
    now: DateTime<Utc>,
) -> Result<()> {
    let tx = write_transaction(conn)?;
    let sql = "SELECT routine_id, sent FROM ag_routine_run WHERE id = ?1";
    let row: Option<(i64, Option<String>)> = tx
        .query_row(sql, [run], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    let Some((routine, sent)) = row else {
        return Ok(());
    };
    let mut sent: Map<String, Value> = match sent {
        Some(sent) => serde_json::from_str(&sent)?,
        None => Map::new(),
    };
    sent.insert(channel.name().into(), how.into());
    tx.execute(
        "UPDATE ag_routine_run SET sent = ?2 WHERE id = ?1",
        params![run, serde_json::to_string(&sent)?],
    )?;
    let failures: Vec<String> = ChannelName::ALL
        .iter()
        .filter_map(|channel| Some((channel, sent.get(channel.name())?.as_str()?)))
        .filter(|(_, how)| *how != DELIVERED)
        .map(|(channel, why)| format!("{}: {}", channel.label(), why))
        .collect();
    let error: String = failures.join("; ").chars().take(ERROR_CHARS).collect();
    let error = Some(error).filter(|error| !error.is_empty());
    tx.execute(
        "UPDATE ag_routine SET delivery_error = ?2, delivery_failed_at = ?3
         WHERE id = ?1 AND NOT EXISTS (
             SELECT 1 FROM ag_routine_run
             WHERE routine_id = ?1 AND id > ?4 AND sent IS NOT NULL)",
        params![routine, error, error.as_ref().map(|_| stamp(now)), run],
    )?;
    tx.commit()?;
    Ok(())
}

/// Forget that a report could not be sent: the trader chose other channels.
pub fn sends_elsewhere(tx: &Connection, routine: i64) -> Result<()> {
    tx.execute(
        "UPDATE ag_routine SET delivery_error = NULL, delivery_failed_at = NULL WHERE id = ?1",
        [routine],
    )?;
    Ok(())
}

/// The automation a message with these notices is a report of.
pub fn named(notices: &Value) -> Option<&str> {
    notice_of(notices).map(|notice| notice["routine"].as_str().unwrap_or_default())
}

fn notice_of(notices: &Value) -> Option<&Value> {
    let mut notices = notices.as_array().into_iter().flatten();
    notices.find(|notice| notice["type"] == NOTICE)
}

/// A message as the page shows it: a report with the question it asked.
pub fn with_question(message: &Message) -> String {
    let question = notice_of(&message.notices).and_then(|notice| notice["question"].as_str());
    match question {
        Some(question) => format!("{}\n\n{}", message.content, question),
        None => message.content.clone(),
    }
}

/// What marks a message from a file as the report of `routine`, which is on
/// another computer: there is no run to open and no automation to go to.
pub fn from_file(routine: &str, at: DateTime<Utc>) -> Value {
    // The page takes one without a name for the bot's own words.
    let routine = match routine.trim() {
        "" => UNNAMED,
        routine => routine,
    };
    json!({
        "type": NOTICE,
        "routine_id": null,
        "routine": routine,
        "run_id": null,
        "run_chat": null,
        "at": shown(Some(at)),
    })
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
