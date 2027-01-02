//! The automations' tables in `openalgo.db` (migration `160_agent_routines`),
//! named and laid out as the web's (`AgRoutine` and `AgRoutineRun` of
//! `database/agent_db.py`).
//!
//! - `ag_routine`: one row per automation. An id is never given twice, so
//!   nothing kept under a deleted one's id can reach a later one.
//! - `ag_routine_run` ([`runs`]): one row per run, or per time that did not
//!   run and why; the orders it placed with nobody asked ([`orders`]).
//! - `ag_conversation` gains what a chat is to an automation ([`chats`]).
//!
//! A time is claimed by the row of its run: a scheduled time has one row at
//! most, whoever finds it due first.

pub mod address;
pub mod calls;
pub mod chats;
pub mod orders;
pub mod pages;
pub mod reports;
pub mod runs;
pub mod scripts;

use super::pages::Check;
use super::schedule::Schedule;
use super::script::{Chart, Kind, Script};
use super::triggers::WaitsFor;
use crate::agent::also_send::SendTo;
use crate::agent::bots::store::Owner;
use crate::agent::conversations::store::{iso, maybe_moment, moment, stamp};
use crate::db::sqlite::migrations::add_column;
use crate::error::Result;
use chrono::{DateTime, Utc};
use rusqlite::types::Type;
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, Value};

/// Automations one bot may have.
pub const PER_BOT: i64 = 20;

pub const NOT_FOUND: &str = "Automation not found";

/// Migration `160_agent_routines`.
pub fn migrate(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS ag_routine (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            user_id TEXT NOT NULL,
            bot_id INTEGER,
            name TEXT NOT NULL,
            task TEXT NOT NULL,
            search_words TEXT NOT NULL DEFAULT '',
            trigger TEXT NOT NULL DEFAULT 'schedule',
            schedule TEXT,
            enabled INTEGER NOT NULL DEFAULT 1,
            options TEXT NOT NULL,
            ai_runs_per_day INTEGER NOT NULL,
            capped_on TEXT,
            runs_left INTEGER,
            failures INTEGER NOT NULL DEFAULT 0,
            failed_at TEXT,
            due_from TEXT,
            undo TEXT,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS ix_ag_routine_owner ON ag_routine (user_id, bot_id);
        CREATE TABLE IF NOT EXISTS ag_routine_run (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            routine_id INTEGER NOT NULL REFERENCES ag_routine (id) ON DELETE CASCADE,
            user_id TEXT NOT NULL,
            scheduled_for TEXT NOT NULL,
            source TEXT NOT NULL,
            status TEXT NOT NULL,
            outcome TEXT,
            times INTEGER NOT NULL DEFAULT 1,
            first_for TEXT,
            conversation_id INTEGER,
            run_id TEXT,
            started_at TEXT,
            finished_at TEXT,
            created_at TEXT NOT NULL
        );
        CREATE UNIQUE INDEX IF NOT EXISTS ux_ag_routine_run_time
            ON ag_routine_run (routine_id, scheduled_for) WHERE source = 'schedule';
        CREATE INDEX IF NOT EXISTS ix_ag_routine_run_routine
            ON ag_routine_run (routine_id, id);
        CREATE INDEX IF NOT EXISTS ix_ag_routine_run_open
            ON ag_routine_run (routine_id) WHERE finished_at IS NULL;
        CREATE INDEX IF NOT EXISTS ix_ag_routine_run_chat
            ON ag_routine_run (conversation_id);",
    )?;
    add_column(conn, "ag_conversation", "kind", "TEXT")?;
    add_column(conn, "ag_conversation", "routine_id", "INTEGER")
}

/// A time as the page reads it; null when there is none.
pub(super) fn shown(at: Option<DateTime<Utc>>) -> Value {
    at.map_or(Value::Null, |at| iso(&stamp(at)))
}

/// A stored JSON value, none for a column that holds none.
fn read_json<T: DeserializeOwned>(r: &Row<'_>, column: usize) -> rusqlite::Result<Option<T>> {
    let Some(text) = r.get::<_, Option<String>>(column)? else {
        return Ok(None);
    };
    serde_json::from_str(&text)
        .map(Some)
        .map_err(|e| rusqlite::Error::FromSqlConversionFailure(column, Type::Text, Box::new(e)))
}

fn as_json<T: Serialize>(value: &T) -> String {
    json!(value).to_string()
}

/// What starts an automation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Trigger {
    Schedule,
    /// Something that happens to an order or a position.
    Event,
    /// A call to its address ([`super::webhooks`]).
    Webhook,
}

impl Trigger {
    pub fn as_str(self) -> &'static str {
        match self {
            Trigger::Schedule => "schedule",
            Trigger::Event => "event",
            Trigger::Webhook => "webhook",
        }
    }

    pub fn named(name: &str) -> Option<Trigger> {
        [Trigger::Schedule, Trigger::Event, Trigger::Webhook]
            .into_iter()
            .find(|t| t.as_str() == name)
    }
}

/// The chat an automation reports into.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ReportTo {
    Named(ReportPlace),
    /// A chat of the bot's the trader chose.
    Chat(i64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReportPlace {
    /// The bot's own chat for them.
    Main,
    /// One the automation has to itself.
    Results,
}

/// What a run is offered, and where it reports.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Options {
    pub web_search: bool,
    /// The run is offered the order tools. Off, they are not there at all.
    /// On, every order of it still waits for the trader, unless the next
    /// switch says otherwise.
    pub trading_enabled: bool,
    /// Its scheduled runs place orders with nobody asked ([`super::alone`]).
    /// SECURITY: only the trader's page turns it on. Anything stored that is
    /// not plainly `true` is off.
    #[serde(
        default,
        deserialize_with = "plainly_true",
        skip_serializing_if = "is_off"
    )]
    pub may_trade: bool,
    pub report_to: ReportTo,
    /// The alert channels its reports also go to.
    #[serde(flatten)]
    pub to: SendTo,
}

fn plainly_true<'de, D: Deserializer<'de>>(raw: D) -> std::result::Result<bool, D::Error> {
    Ok(Value::deserialize(raw)? == true)
}

fn is_off(on: &bool) -> bool {
    !on
}

/// What the trader sets of an automation, or a bot asks for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fields {
    pub name: String,
    pub task: String,
    /// SECURITY: what the trader typed when they set the task, and nothing a
    /// model wrote: the words a run's web searches may be built from.
    pub search_words: String,
    /// None for one that waits for something other than a time.
    pub schedule: Option<Schedule>,
    /// What one waits for that an event starts.
    pub event: Option<WaitsFor>,
    /// What each run looks at before it asks the bot; none for one that asks
    /// it every time, and for one that never does.
    pub check: Option<Check>,
    /// What one made of code runs, and a check that is one.
    pub script: Option<Script>,
    pub enabled: bool,
    pub options: Options,
    /// The most runs its trigger may start in a day.
    pub ai_runs_per_day: i64,
}

impl Fields {
    pub fn kind(&self) -> Kind {
        match (&self.check, &self.script) {
            (Some(_), _) => Kind::Check,
            (None, Some(_)) => Kind::Code,
            (None, None) => Kind::Ai,
        }
    }
}

/// What the page's last change replaced, to put back.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Undo {
    pub before: Fields,
    /// The names of the fields that change was of, for the page.
    pub changed: Vec<String>,
    /// Whether it left the automation on.
    pub on: bool,
    /// The runs that were left before it.
    pub left: Option<i64>,
}

/// One automation, whole.
#[derive(Debug, Clone, PartialEq)]
pub struct Routine {
    pub id: i64,
    pub owner: Owner,
    pub trigger: Trigger,
    pub fields: Fields,
    /// The script the trader has approved, as its [`Script::hash`]. Not one of
    /// [`Fields`], so nothing that changes those, and no undo, brings one back.
    pub approved_code: Option<String>,
    /// It has an address to be called at. The address itself is not kept.
    pub has_address: bool,
    /// The runs left of a schedule that stops after so many; none for no end.
    pub runs_left: Option<i64>,
    /// Runs in a row that could not start, and when the last did not.
    pub failures: i64,
    pub failed_at: Option<DateTime<Utc>>,
    /// Why the newest report could not be sent to a channel, and when; kept
    /// by [`reports::record_sent`].
    pub delivery_error: Option<String>,
    pub delivery_failed_at: Option<DateTime<Utc>>,
    /// No time before this is due: when it was last turned on, given another
    /// schedule, or let run again with its bot.
    pub due_from: Option<DateTime<Utc>>,
    pub undo: Option<Undo>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Routine {
    /// Whether the trader has approved its script as it is stored now. One that
    /// has none needs no approval.
    pub fn script_is_approved(&self) -> bool {
        match (&self.fields.script, &self.fields.check) {
            (Some(script), _) => self.approved_code.as_deref() == Some(script.hash().as_str()),
            // A check by code whose code is gone is none that may run.
            (None, check) => *check != Some(Check::Code),
        }
    }

    /// The web's `routine_to_dict`, with the chart its script runs on.
    pub fn to_json(&self) -> Value {
        let fields = &self.fields;
        json!({
            "id": self.id,
            "bot_id": self.owner.bot,
            "name": fields.name,
            "task": fields.task,
            "trigger": self.trigger.as_str(),
            "schedule": fields.schedule.as_ref().map(Schedule::to_json),
            "event": fields.event,
            "has_address": self.has_address,
            "enabled": fields.enabled,
            "options": fields.options,
            "kind": fields.kind().as_str(),
            "code": fields.script.as_ref().map(|script| &script.code),
            "chart": fields.script.as_ref().map(|script| &script.chart),
            "check": fields.check,
            "time_limit": fields.script.as_ref().and_then(|script| script.time_limit),
            "code_approved": fields.script.is_some() && self.script_is_approved(),
            "ai_runs_per_day": fields.ai_runs_per_day,
            "runs_left": self.runs_left,
            "failures": self.failures,
            "delivery_error": self.delivery_error,
            "delivery_failed_at": shown(self.delivery_failed_at),
            "undo": self.undo.as_ref().map(|undo| &undo.changed),
            "created_at": shown(Some(self.created_at)),
            "updated_at": self.version(),
        })
    }

    /// When it was changed last, as the page has it: a request that says it
    /// saw the automation so was made with the one that is stored.
    pub fn version(&self) -> Value {
        shown(Some(self.updated_at))
    }

    fn from_row(r: &Row<'_>) -> rusqlite::Result<Routine> {
        let trigger: String = r.get(3)?;
        Ok(Routine {
            id: r.get(0)?,
            owner: Owner {
                user: r.get(1)?,
                bot: r.get(2)?,
            },
            trigger: Trigger::named(&trigger)
                .ok_or_else(|| rusqlite::Error::InvalidColumnName(trigger))?,
            fields: Fields {
                name: r.get(4)?,
                task: r.get(5)?,
                search_words: r.get(6)?,
                schedule: read_json(r, 7)?,
                event: read_json(r, 20)?,
                check: read_json(r, 22)?,
                script: script_of(r)?,
                enabled: r.get(8)?,
                options: read_json(r, 9)?.ok_or(rusqlite::Error::InvalidQuery)?,
                ai_runs_per_day: r.get(10)?,
            },
            runs_left: r.get(11)?,
            failures: r.get(12)?,
            failed_at: maybe_moment(r, 13)?,
            due_from: maybe_moment(r, 14)?,
            undo: read_json(r, 15)?,
            created_at: moment(r, 16)?,
            updated_at: moment(r, 17)?,
            delivery_error: r.get(18)?,
            delivery_failed_at: maybe_moment(r, 19)?,
            has_address: r.get(21)?,
            approved_code: r.get(26)?,
        })
    }
}

/// The script of an automation. One whose chart cannot be read keeps its code
/// with no chart, which nobody has approved: it must not turn into a task for
/// the bot.
fn script_of(r: &Row<'_>) -> rusqlite::Result<Option<Script>> {
    let Some(code) = r.get::<_, Option<String>>(23)? else {
        return Ok(None);
    };
    let chart: Option<Chart> = read_json(r, 24).unwrap_or_default();
    Ok(Some(Script {
        code,
        chart: chart.unwrap_or_default(),
        time_limit: r.get(25)?,
    }))
}

/// The one reading of automations.
macro_rules! routines {
    ($which:literal) => {
        concat!(
            "SELECT id, user_id, bot_id, trigger, name, task, search_words, schedule, enabled, \
             options, ai_runs_per_day, runs_left, failures, failed_at, due_from, undo, \
             created_at, updated_at, delivery_error, delivery_failed_at, event, \
             webhook_hash IS NOT NULL, check_spec, code, chart, time_limit, approved_code \
             FROM ag_routine WHERE ",
            $which
        )
    };
}

/// One of `user`'s automations, whichever bot's.
pub fn get(conn: &Connection, id: i64, user: &str) -> Result<Option<Routine>> {
    let sql = routines!("id = ?1 AND user_id = ?2");
    Ok(conn
        .query_row(sql, params![id, user], Routine::from_row)
        .optional()?)
}

/// Whether the runs of an automation may offer orders now; not once it is
/// gone.
pub fn offers_orders(conn: &Connection, id: i64, user: &str) -> Result<bool> {
    Ok(get(conn, id, user)?.is_some_and(|routine| routine.fields.options.trading_enabled))
}

/// A bot's automations, the oldest first.
pub fn of_bot(conn: &Connection, owner: &Owner) -> Result<Vec<Routine>> {
    let sql = routines!("user_id = ?1 AND bot_id IS ?2 ORDER BY id");
    let rows = conn
        .prepare(sql)?
        .query_map(params![owner.user, owner.bot], Routine::from_row)?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// Every automation of `user`'s, whichever bot's, the oldest first.
pub fn of_user(conn: &Connection, user: &str) -> Result<Vec<Routine>> {
    let rows = conn
        .prepare(routines!("user_id = ?1 ORDER BY id"))?
        .query_map([user], Routine::from_row)?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// The automations of `user`'s the clock looks at: on, with a schedule, and
/// with runs left. Each is read on its own, so one that cannot be read holds
/// up no other.
pub fn scheduled(conn: &Connection, user: &str) -> Result<Vec<Routine>> {
    readable(
        conn,
        user,
        routines!(
            "user_id = ?1 AND enabled = 1 AND trigger = 'schedule'
             AND (runs_left IS NULL OR runs_left > 0) ORDER BY id"
        ),
    )
}

/// The automations of `user`'s that are on and wait for an event, each read
/// on its own as those of [`scheduled`].
pub fn of_events(conn: &Connection, user: &str) -> Result<Vec<Routine>> {
    readable(
        conn,
        user,
        routines!("user_id = ?1 AND enabled = 1 AND trigger = 'event' ORDER BY id"),
    )
}

fn readable(conn: &Connection, user: &str, sql: &str) -> Result<Vec<Routine>> {
    let mut statement = conn.prepare(sql)?;
    let rows = statement.query_map([user], |r| {
        let id: i64 = r.get(0)?;
        Ok((id, Routine::from_row(r)))
    })?;
    let mut found = Vec::new();
    for row in rows {
        match row? {
            (_, Ok(routine)) => found.push(routine),
            (id, Err(e)) => tracing::warn!("Automation {} cannot be read: {}", id, e),
        }
    }
    Ok(found)
}

/// The automations that are on and have runs left, each with its bot, in the
/// order they were made.
pub fn that_are_on(conn: &Connection) -> Result<Vec<(String, Option<i64>)>> {
    let rows = conn
        .prepare(
            "SELECT name, bot_id FROM ag_routine
             WHERE enabled = 1 AND (runs_left IS NULL OR runs_left > 0) ORDER BY id",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// How many automations a bot has.
pub fn count(conn: &Connection, owner: &Owner) -> Result<i64> {
    let sql = "SELECT COUNT(*) FROM ag_routine WHERE user_id = ?1 AND bot_id IS ?2";
    Ok(conn.query_row(sql, params![owner.user, owner.bot], |r| r.get(0))?)
}

/// Add an automation; the same with its id.
pub fn insert(
    tx: &Connection,
    owner: &Owner,
    trigger: Trigger,
    fields: Fields,
    now: DateTime<Utc>,
) -> Result<Routine> {
    let runs_left = repeats(&fields);
    tx.execute(
        "INSERT INTO ag_routine (user_id, bot_id, trigger, name, task, search_words, schedule,
             enabled, options, ai_runs_per_day, runs_left, created_at, updated_at, event,
             check_spec, code, chart, time_limit)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?12, ?13, ?14, ?15, ?16,
                 ?17)",
        params![
            owner.user,
            owner.bot,
            trigger.as_str(),
            fields.name,
            fields.task,
            fields.search_words,
            fields.schedule.as_ref().map(as_json),
            fields.enabled,
            as_json(&fields.options),
            fields.ai_runs_per_day,
            runs_left,
            stamp(now),
            fields.event.as_ref().map(as_json),
            fields.check.as_ref().map(as_json),
            fields.script.as_ref().map(|script| &script.code),
            fields.script.as_ref().map(|script| as_json(&script.chart)),
            fields.script.as_ref().and_then(|script| script.time_limit),
        ],
    )?;
    Ok(Routine {
        id: tx.last_insert_rowid(),
        owner: owner.clone(),
        trigger,
        fields,
        approved_code: None,
        has_address: false,
        runs_left,
        failures: 0,
        failed_at: None,
        delivery_error: None,
        delivery_failed_at: None,
        due_from: None,
        undo: None,
        created_at: now,
        updated_at: now,
    })
}

/// The runs a schedule starts with, where it stops after so many.
pub fn repeats(fields: &Fields) -> Option<i64> {
    let repeat = fields.schedule.as_ref().map_or(0, |s| s.repeat);
    Some(repeat).filter(|runs| *runs > 0)
}

/// Write an automation as it is now, in the transaction that read it. What
/// its page said is forgotten with the page's address, and the bars its script
/// has looked at with the script. Which script is approved stays as it was.
pub fn save(tx: &Connection, routine: &Routine) -> Result<()> {
    let fields = &routine.fields;
    tx.execute(
        "UPDATE ag_routine SET name = ?2, task = ?3, search_words = ?4, schedule = ?5,
             enabled = ?6, options = ?7, ai_runs_per_day = ?8, runs_left = ?9, failures = ?10,
             failed_at = ?11, due_from = ?12, undo = ?13, updated_at = ?14, event = ?15,
             check_spec = ?16,
             check_state = CASE WHEN check_spec IS ?16 THEN check_state END,
             code = ?17, chart = ?18, time_limit = ?19,
             seen_bar = CASE WHEN code IS ?17 AND chart IS ?18 THEN seen_bar END
         WHERE id = ?1",
        params![
            routine.id,
            fields.name,
            fields.task,
            fields.search_words,
            fields.schedule.as_ref().map(as_json),
            fields.enabled,
            as_json(&fields.options),
            fields.ai_runs_per_day,
            routine.runs_left,
            routine.failures,
            routine.failed_at.map(stamp),
            routine.due_from.map(stamp),
            routine.undo.as_ref().map(as_json),
            stamp(routine.updated_at),
            fields.event.as_ref().map(as_json),
            fields.check.as_ref().map(as_json),
            fields.script.as_ref().map(|script| &script.code),
            fields.script.as_ref().map(|script| as_json(&script.chart)),
            fields.script.as_ref().and_then(|script| script.time_limit),
        ],
    )?;
    Ok(())
}

/// Delete an automation with its runs; false when there is no such one. What
/// its runs said stays in their chats, which its reports lead to.
pub fn delete(tx: &Connection, id: i64, user: &str) -> Result<bool> {
    tx.execute(
        "DELETE FROM ag_routine_run WHERE routine_id IN
             (SELECT id FROM ag_routine WHERE id = ?1 AND user_id = ?2)",
        params![id, user],
    )?;
    let gone = tx.execute(
        "DELETE FROM ag_routine WHERE id = ?1 AND user_id = ?2",
        params![id, user],
    )?;
    Ok(gone == 1)
}

/// Turn off trading on its own ([`Options::may_trade`]) for every automation
/// of a bot, in the caller's transaction: somebody else than the trader, on
/// the page, changed what the bot is. How many had it on.
pub fn asks_again(tx: &Connection, owner: &Owner, now: DateTime<Utc>) -> Result<usize> {
    Ok(tx.execute(
        "UPDATE ag_routine SET options = json_remove(options, '$.may_trade'), undo = NULL,
             updated_at = ?3
         WHERE user_id = ?1 AND bot_id IS ?2
           AND json_extract(options, '$.may_trade') IS NOT NULL",
        params![owner.user, owner.bot, stamp(now)],
    )?)
}

/// [`asks_again`], for every bot that answers with `model`, before that model
/// is deleted.
pub fn asks_again_after(
    tx: &Connection,
    model: i64,
    now: DateTime<Utc>,
) -> rusqlite::Result<usize> {
    tx.execute(
        "UPDATE ag_routine SET options = json_remove(options, '$.may_trade'), undo = NULL,
             updated_at = ?2
         WHERE json_extract(options, '$.may_trade') IS NOT NULL
           AND (bot_id IN (SELECT id FROM ag_bot WHERE model_id = ?1)
                OR (bot_id IS NULL
                    AND EXISTS (SELECT 1 FROM ag_builtin_bot WHERE model_id = ?1)))",
        params![model, stamp(now)],
    )
}

/// The automations of a bot.
pub fn of_bot_ids(conn: &Connection, owner: &Owner) -> Result<Vec<i64>> {
    let ids = conn
        .prepare("SELECT id FROM ag_routine WHERE user_id = ?1 AND bot_id IS ?2")?
        .query_map(params![owner.user, owner.bot], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(ids)
}

/// Turn off a one-time automation whose time was taken, while `ran` is still
/// its schedule: a new time set meanwhile is kept.
pub fn finish_once(tx: &Connection, id: i64, ran: &Schedule) -> Result<()> {
    if ran.is_once() && still_has(tx, id, ran)? {
        tx.execute("UPDATE ag_routine SET enabled = 0 WHERE id = ?1", [id])?;
    }
    Ok(())
}

/// Whether `ran`, read before this transaction, is still its schedule.
fn still_has(tx: &Connection, id: i64, ran: &Schedule) -> Result<bool> {
    let sql = "SELECT schedule FROM ag_routine WHERE id = ?1";
    let now: Option<Option<Schedule>> = tx.query_row(sql, [id], |r| read_json(r, 0)).optional()?;
    Ok(now.flatten().as_ref() == Some(ran))
}

/// Count down the runs left after a scheduled one started, while `ran` is
/// still its schedule: another one set meanwhile begins its own count. The
/// last turns it off.
pub fn spend_run(tx: &Connection, id: i64, ran: &Schedule) -> Result<()> {
    if !still_has(tx, id, ran)? {
        return Ok(());
    }
    tx.execute(
        "UPDATE ag_routine SET runs_left = runs_left - 1,
             enabled = CASE WHEN runs_left = 1 THEN 0 ELSE enabled END
         WHERE id = ?1 AND runs_left > 0",
        [id],
    )?;
    Ok(())
}

/// A run could not start: how many in a row now.
pub fn failed(tx: &Connection, id: i64, now: DateTime<Utc>) -> Result<i64> {
    let count = "UPDATE ag_routine SET failures = failures + 1, failed_at = ?2
                 WHERE id = ?1 RETURNING failures";
    let row = tx.query_row(count, params![id, stamp(now)], |r| r.get(0));
    Ok(row.optional()?.unwrap_or(0))
}

/// A run started: the failures before it are over.
pub fn recovered(tx: &Connection, id: i64) -> Result<()> {
    tx.execute(
        "UPDATE ag_routine SET failures = 0, failed_at = NULL WHERE id = ?1 AND failures > 0",
        [id],
    )?;
    Ok(())
}

/// Note that the daily limit was reached on `day`; true for the first note
/// that day.
pub fn mark_capped(tx: &Connection, id: i64, day: &str) -> Result<bool> {
    let noted = tx.execute(
        "UPDATE ag_routine SET capped_on = ?2 WHERE id = ?1 AND capped_on IS NOT ?2",
        params![id, day],
    )?;
    Ok(noted == 1)
}

/// No time before `now` is due any more: of one bot's automations, or of
/// every one for none.
pub fn due_from_now(tx: &Connection, of: Option<&Owner>, now: DateTime<Utc>) -> Result<()> {
    let at = stamp(now);
    match of {
        None => tx.execute(
            "UPDATE ag_routine SET due_from = ?1 WHERE enabled = 1",
            [at],
        )?,
        Some(owner) => tx.execute(
            "UPDATE ag_routine SET due_from = ?1
             WHERE enabled = 1 AND user_id = ?2 AND bot_id IS ?3",
            params![at, owner.user, owner.bot],
        )?,
    };
    Ok(())
}
