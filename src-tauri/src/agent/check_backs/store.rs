//! `ag_check_back` (migration `152_agent_check_backs`), column for column as
//! the web's; `run_id`, the answer it started, and `seen`, what a watch that
//! became it saw, are the desktop's own.
//!
//! What a note or a broker's words bring into a chat from outside is kept on
//! the chat and not on the row ([`note_outside`]): the note stands in the
//! prompt of every answer there until its time comes.
//!
//! A row goes from `pending` (or `paused` by the trader, and back) to
//! `starting` to `started`, or ends as `failed` or `cancelled`. Every step is
//! one update that names the state it starts from, so of two that reach for a
//! row one gets it. `ended_at` is when nothing more comes of it: a `started`
//! one has none while its answer runs or waits for the trader.

use super::times::label;
use crate::agent::also_send::{SendTo, SetWith};
use crate::agent::bots::lasting::note_outside;
use crate::agent::bots::store::Owner;
use crate::agent::conversations::store::{iso, stamp, STORED};
use crate::db::sqlite::write_transaction;
use crate::error::Result;
use chrono::{DateTime, Duration, NaiveDateTime, Utc};
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde_json::{json, Map, Value};

/// Check-backs to come in one chat, and of one bot (the web's).
pub const PER_CHAT: i64 = 10;
pub const PER_BOT: i64 = 50;
/// The states of one that is still to come.
pub const TO_COME: [&str; 2] = ["pending", "paused"];
/// Ended ones kept for one chat.
const KEPT: i64 = 50;
const OUTCOME_CHARS: usize = 300;
/// Later than this, its answer says how late it starts.
const ON_TIME_MINUTES: i64 = 2;

pub const CHAT_DELETED: &str = "This chat was deleted";

/// Migration `152_agent_check_backs`. Ids are never given twice
/// (`AUTOINCREMENT`): a bot names one by its number long after it ended.
pub fn migrate(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS ag_check_back (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            user_id TEXT NOT NULL,
            bot_id INTEGER,
            conversation_id INTEGER NOT NULL
                REFERENCES ag_conversation (id) ON DELETE CASCADE,
            note TEXT NOT NULL,
            due_at TEXT NOT NULL,
            retry_at TEXT,
            status TEXT NOT NULL DEFAULT 'pending',
            outcome TEXT,
            options TEXT NOT NULL DEFAULT '{}',
            watch_id INTEGER,
            seen TEXT,
            sent TEXT,
            resumed_at TEXT,
            run_id TEXT,
            created_at TEXT NOT NULL,
            ended_at TEXT
        );
        CREATE INDEX IF NOT EXISTS ix_ag_check_back_conversation
            ON ag_check_back (conversation_id);
        CREATE INDEX IF NOT EXISTS ix_ag_check_back_status_due
            ON ag_check_back (status, due_at);",
    )?;
    Ok(())
}

/// One check-back as it is kept.
#[derive(Debug, Clone, PartialEq)]
pub struct CheckBack {
    pub id: i64,
    pub user: String,
    pub bot: Option<i64>,
    pub conversation: i64,
    pub note: String,
    pub due_at: DateTime<Utc>,
    pub status: String,
    pub outcome: Option<String>,
    pub set_with: SetWith,
    /// The watch that became it, and what that saw.
    pub watch: Option<i64>,
    pub seen: Option<String>,
    sent: Option<String>,
    pub resumed_at: Option<DateTime<Utc>>,
    pub run_id: Option<String>,
    created_at: String,
}

/// A time as it is stored; the oldest there is where it cannot be read, so
/// that the row is found late and not never.
pub fn time(stored: &str) -> DateTime<Utc> {
    NaiveDateTime::parse_from_str(stored, STORED)
        .map(|at| at.and_utc())
        .unwrap_or(DateTime::UNIX_EPOCH)
}

/// The one reading of check-backs.
macro_rules! check_backs {
    ($($which:expr),+) => {
        concat!(
            "SELECT id, user_id, bot_id, conversation_id, note, due_at, status, outcome,
                options, watch_id, seen, sent, resumed_at, run_id, created_at
             FROM ag_check_back WHERE ",
            $($which),+
        )
    };
}

impl CheckBack {
    fn from_row(r: &Row<'_>) -> rusqlite::Result<CheckBack> {
        Ok(CheckBack {
            id: r.get(0)?,
            user: r.get(1)?,
            bot: r.get(2)?,
            conversation: r.get(3)?,
            note: r.get(4)?,
            due_at: time(&r.get::<_, String>(5)?),
            status: r.get(6)?,
            outcome: r.get(7)?,
            set_with: SetWith::read(&r.get::<_, String>(8)?),
            watch: r.get(9)?,
            seen: r.get(10)?,
            sent: r.get(11)?,
            resumed_at: r.get::<_, Option<String>>(12)?.map(|at| time(&at)),
            run_id: r.get(13)?,
            created_at: r.get(14)?,
        })
    }

    pub fn is_paused(&self) -> bool {
        self.status == "paused"
    }

    /// What it is about, without its time.
    pub fn subject(&self) -> String {
        match &self.seen {
            Some(seen) => format!("{}: {}", seen, self.note),
            None => self.note.clone(),
        }
    }

    /// The message its answer starts with at `now`; a fired watch's says
    /// what it saw.
    pub fn opening(&self, now: DateTime<Utc>) -> String {
        let mut text = if self.watch.is_some() {
            format!("[Watch] {}", self.subject())
        } else {
            format!(
                "[Check back] Check-back set for {}: {}",
                label(self.due_at),
                self.note
            )
        };
        let late = now - self.due_at;
        if late > Duration::minutes(ON_TIME_MINUTES) {
            let minutes = late.num_minutes();
            text.push_str(&format!(" (started {} minutes after its time)", minutes));
        }
        text
    }

    /// Its time, or its resume where it came due while it was paused:
    /// lateness counts from here.
    pub fn late_from(&self) -> DateTime<Utc> {
        self.resumed_at
            .map_or(self.due_at, |at| at.max(self.due_at))
    }

    /// As the page reads it (the web's `check_back_to_dict`).
    pub fn to_json(&self) -> Value {
        let sent: Option<Value> = self
            .sent
            .as_deref()
            .and_then(|sent| serde_json::from_str(sent).ok());
        let mut row = Map::new();
        row.insert("id".into(), json!(self.id));
        row.insert("conversation_id".into(), json!(self.conversation));
        row.insert("note".into(), json!(self.note));
        row.insert("due_at".into(), iso(&stamp(self.due_at)));
        row.insert("status".into(), json!(self.status));
        row.insert("outcome".into(), json!(self.outcome));
        row.insert("watch_id".into(), json!(self.watch));
        row.insert("bot_id".into(), json!(self.bot));
        self.set_with.to.write_into(&mut row);
        row.insert("sent".into(), json!(sent));
        row.insert("created_at".into(), iso(&self.created_at));
        Value::Object(row)
    }
}

/// A check-back to set.
pub struct NewCheckBack<'a> {
    pub user: &'a str,
    pub bot: Option<i64>,
    pub conversation: i64,
    pub note: &'a str,
    pub due_at: DateTime<Utc>,
    pub set_with: &'a SetWith,
    /// The answer that sets it has read text from outside OpenAlgo.
    pub outside: bool,
}

/// Set one, unless its chat or its bot waits for as many as they may; its
/// number, or why not, for the bot to read.
pub fn add(
    conn: &Connection,
    new: &NewCheckBack<'_>,
    now: DateTime<Utc>,
) -> Result<std::result::Result<i64, String>> {
    let tx = write_transaction(conn)?;
    let count = |sql: &str, of: Option<i64>| -> Result<i64> {
        Ok(tx.query_row(sql, params![new.user, of], |r| r.get(0))?)
    };
    let in_chat = count(
        "SELECT COUNT(*) FROM ag_check_back WHERE user_id = ?1
         AND status IN ('pending', 'paused') AND conversation_id = ?2",
        Some(new.conversation),
    )?;
    if in_chat >= PER_CHAT {
        return Ok(Err(format!(
            "This chat already has {} check-backs waiting.",
            PER_CHAT
        )));
    }
    let of_bot = count(
        "SELECT COUNT(*) FROM ag_check_back WHERE user_id = ?1
         AND status IN ('pending', 'paused') AND bot_id IS ?2",
        new.bot,
    )?;
    if of_bot >= PER_BOT {
        return Ok(Err(format!(
            "This bot already has {} check-backs waiting.",
            PER_BOT
        )));
    }
    let stored = tx.execute(
        "INSERT INTO ag_check_back
            (user_id, bot_id, conversation_id, note, due_at, options, created_at)
         SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7
         WHERE EXISTS (SELECT 1 FROM ag_conversation WHERE id = ?3 AND user_id = ?1)",
        params![
            new.user,
            new.bot,
            new.conversation,
            new.note,
            stamp(new.due_at),
            new.set_with.stored()?,
            stamp(now),
        ],
    )?;
    if stored == 0 {
        return Ok(Err(CHAT_DELETED.into()));
    }
    let id = tx.last_insert_rowid();
    note_outside(&tx, new.conversation, new.outside)?;
    prune(&tx, new.conversation)?;
    tx.commit()?;
    Ok(Ok(id))
}

/// A watch was met: one that is due now, with what the watch saw, in the
/// transaction that ends the watch. Nothing holds it back: the watch counted
/// against limits of its own.
pub fn add_of_watch(
    tx: &Connection,
    new: &NewCheckBack<'_>,
    watch: i64,
    saw: &str,
    now: DateTime<Utc>,
) -> Result<()> {
    tx.execute(
        "INSERT INTO ag_check_back
            (user_id, bot_id, conversation_id, note, due_at, options, watch_id, seen, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            new.user,
            new.bot,
            new.conversation,
            new.note,
            stamp(new.due_at),
            new.set_with.stored()?,
            watch,
            saw,
            stamp(now),
        ],
    )?;
    note_outside(tx, new.conversation, new.outside)?;
    prune(tx, new.conversation)
}

/// Forget a chat's oldest ended ones.
fn prune(tx: &Connection, chat: i64) -> Result<()> {
    tx.execute(
        "DELETE FROM ag_check_back WHERE id IN
            (SELECT id FROM ag_check_back WHERE conversation_id = ?1 AND ended_at IS NOT NULL
             ORDER BY id DESC LIMIT -1 OFFSET ?2)",
        params![chat, KEPT],
    )?;
    Ok(())
}

/// A chat's check-backs to come, and the ones that failed, soonest first.
pub fn of_chat(conn: &Connection, chat: i64, user: &str) -> Result<Vec<CheckBack>> {
    let mut found = conn.prepare(check_backs!(
        "conversation_id = ?1 AND user_id = ?2
         AND status IN ('pending', 'paused', 'starting', 'failed') ORDER BY due_at, id"
    ))?;
    let found = found.query_map(params![chat, user], CheckBack::from_row)?;
    Ok(found.collect::<rusqlite::Result<_>>()?)
}

/// The check-backs to come of one bot, or of every bot, soonest first.
pub fn to_come(conn: &Connection, user: &str, of: Bots) -> Result<Vec<CheckBack>> {
    let (every, bot) = of.parts();
    let mut found = conn.prepare(check_backs!(
        "user_id = ?1 AND status IN ('pending', 'paused') AND (?2 OR bot_id IS ?3)
         ORDER BY due_at, id"
    ))?;
    let found = found.query_map(params![user, every, bot], CheckBack::from_row)?;
    Ok(found.collect::<rusqlite::Result<_>>()?)
}

/// Whose rows a list holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bots {
    Every,
    /// None is the built-in bot.
    One(Option<i64>),
}

impl Bots {
    pub fn parts(self) -> (bool, Option<i64>) {
        match self {
            Bots::Every => (true, None),
            Bots::One(bot) => (false, bot),
        }
    }
}

/// One of the trader's, whatever became of it.
pub fn get(conn: &Connection, id: i64, user: &str) -> Result<Option<CheckBack>> {
    let found = conn
        .query_row(
            check_backs!("id = ?1 AND user_id = ?2"),
            params![id, user],
            CheckBack::from_row,
        )
        .optional()?;
    Ok(found)
}

/// Change where the answer of one to come also goes; false when there is no
/// such one in the chat.
pub fn change_send_to(
    conn: &Connection,
    id: i64,
    chat: i64,
    user: &str,
    to: &SendTo,
) -> Result<bool> {
    let tx = write_transaction(conn)?;
    let Some(row) = get(&tx, id, user)?.filter(|row| row.conversation == chat) else {
        return Ok(false);
    };
    let set_with = SetWith {
        to: to.clone(),
        ..row.set_with
    };
    let changed = tx.execute(
        "UPDATE ag_check_back SET options = ?2
         WHERE id = ?1 AND status IN ('pending', 'paused')",
        params![id, set_with.stored()?],
    )?;
    tx.commit()?;
    Ok(changed == 1)
}

/// Cancel one to come, or clear a failed one from the chat.
pub fn cancel(
    conn: &Connection,
    id: i64,
    chat: i64,
    user: &str,
    now: DateTime<Utc>,
) -> Result<bool> {
    let changed = conn.execute(
        "UPDATE ag_check_back SET status = 'cancelled', ended_at = ?4
         WHERE id = ?1 AND conversation_id = ?2 AND user_id = ?3
         AND status IN ('pending', 'paused', 'failed')",
        params![id, chat, user, stamp(now)],
    )?;
    Ok(changed == 1)
}

/// Pause one that waits, or let a paused one go on; the row as it stands
/// then, none when it is not the trader's. One whose time passed while it was
/// paused starts at the next look.
pub fn set_paused(
    conn: &Connection,
    id: i64,
    user: &str,
    paused: bool,
    now: DateTime<Utc>,
) -> Result<Option<CheckBack>> {
    if paused {
        conn.execute(
            "UPDATE ag_check_back SET status = 'paused'
             WHERE id = ?1 AND user_id = ?2 AND status = 'pending'",
            params![id, user],
        )?;
    } else {
        conn.execute(
            "UPDATE ag_check_back SET status = 'pending', resumed_at = ?3, retry_at = NULL
             WHERE id = ?1 AND user_id = ?2 AND status = 'paused'",
            params![id, user, stamp(now)],
        )?;
    }
    get(conn, id, user)
}

/// Whether the bot of a row of `$table` may start anything by itself: Pause
/// all is off, and its own "Automations on" is on.
macro_rules! automations_on {
    ($table:literal) => {
        concat!(
            "NOT EXISTS (SELECT 1 FROM ag_setting p
                         WHERE p.key = 'automations_paused' AND p.value = 'true')
             AND CASE WHEN ",
            $table,
            ".bot_id IS NULL
                THEN NOT EXISTS (SELECT 1 FROM ag_builtin_bot b WHERE b.automations_on = 0)
                ELSE EXISTS (SELECT 1 FROM ag_bot b WHERE b.id = ",
            $table,
            ".bot_id AND b.automations_on <> 0)
             END"
        )
    };
}
pub(in crate::agent) use automations_on;

/// A switch over a bot's automations, or over every bot's for none, is on
/// again: what came due behind it counts its lateness from now, so none of it
/// is too late for that reason.
pub fn held_no_more(tx: &Connection, of: Option<&Owner>, now: DateTime<Utc>) -> Result<()> {
    tx.execute(
        "UPDATE ag_check_back SET resumed_at = ?1
         WHERE status = 'pending' AND due_at <= ?1
         AND (?2 IS NULL OR (user_id = ?2 AND bot_id IS ?3))",
        params![stamp(now), of.map(|of| &of.user), of.and_then(|of| of.bot)],
    )?;
    Ok(())
}

/// What has come due by `now`, or is to be tried again by then, the earliest
/// first.
pub fn due(
    conn: &Connection,
    user: &str,
    now: DateTime<Utc>,
    limit: usize,
) -> Result<Vec<CheckBack>> {
    let mut found = conn.prepare(check_backs!(
        "user_id = ?1 AND status = 'pending' AND COALESCE(retry_at, due_at) <= ?2 AND ",
        automations_on!("ag_check_back"),
        " ORDER BY due_at, id LIMIT ?3"
    ))?;
    let limit = i64::try_from(limit).unwrap_or(i64::MAX);
    let found = found.query_map(params![user, stamp(now), limit], CheckBack::from_row)?;
    Ok(found.collect::<rusqlite::Result<_>>()?)
}

/// Take one that waits, to start it or to give it up: the row as it stands
/// now. None when something else has it, or it was paused or cancelled
/// meanwhile.
pub fn claim(conn: &Connection, id: i64) -> Result<Option<CheckBack>> {
    let tx = write_transaction(conn)?;
    let claimed = tx.execute(
        concat!(
            "UPDATE ag_check_back SET status = 'starting' WHERE id = ?1 AND status = 'pending' AND ",
            automations_on!("ag_check_back")
        ),
        [id],
    )?;
    if claimed == 0 {
        return Ok(None);
    }
    let row = tx.query_row(check_backs!("id = ?1"), [id], CheckBack::from_row)?;
    tx.commit()?;
    Ok(Some(row))
}

/// The trader's check-backs that are claimed, or whose answer has not ended.
pub fn begun(conn: &Connection, user: &str) -> Result<Vec<CheckBack>> {
    let mut found = conn.prepare(check_backs!(
        "user_id = ?1 AND (status = 'starting' OR (status = 'started' AND ended_at IS NULL))"
    ))?;
    let found = found.query_map([user], CheckBack::from_row)?;
    Ok(found.collect::<rusqlite::Result<_>>()?)
}

/// A claimed one answers, in run `run_id`. One whose answer has ended by now
/// is left as it is.
pub fn started(conn: &Connection, id: i64, run_id: &str) -> Result<()> {
    conn.execute(
        "UPDATE ag_check_back
         SET status = 'started', run_id = ?2, outcome = NULL, retry_at = NULL
         WHERE id = ?1 AND status = 'starting'",
        params![id, run_id],
    )?;
    Ok(())
}

/// Give a claimed one back: it is tried again at once, or from `again` on,
/// with why it did not start.
pub fn put_back(conn: &Connection, id: i64, again: Option<(DateTime<Utc>, &str)>) -> Result<()> {
    let (at, why) = again.unzip();
    conn.execute(
        "UPDATE ag_check_back SET status = 'pending', retry_at = ?2, outcome = ?3
         WHERE id = ?1 AND status = 'starting'",
        params![id, at.map(stamp), why.map(outcome)],
    )?;
    Ok(())
}

fn outcome(why: &str) -> String {
    why.chars().take(OUTCOME_CHARS).collect()
}

/// A claimed one could not start; false when it is not claimed.
pub fn failed(tx: &Connection, id: i64, why: &str, now: DateTime<Utc>) -> Result<bool> {
    let failed = tx.execute(
        "UPDATE ag_check_back
         SET status = 'failed', outcome = ?2, retry_at = NULL, ended_at = ?3
         WHERE id = ?1 AND status = 'starting'",
        params![id, outcome(why), stamp(now)],
    )?;
    Ok(failed == 1)
}

/// The answer one started, in run `run_id`, has ended: the row, none when it
/// was closed before or is another run's.
pub fn close(
    tx: &Connection,
    id: i64,
    run_id: &str,
    now: DateTime<Utc>,
) -> Result<Option<CheckBack>> {
    let closed = tx.execute(
        "UPDATE ag_check_back SET status = 'started', run_id = ?2, ended_at = ?3
         WHERE id = ?1 AND ended_at IS NULL
         AND (status = 'starting' OR (status = 'started' AND run_id = ?2))",
        params![id, run_id, stamp(now)],
    )?;
    if closed == 0 {
        return Ok(None);
    }
    let row = tx.query_row(check_backs!("id = ?1"), [id], CheckBack::from_row);
    Ok(row.optional()?)
}

/// Keep how `channel` took the answer.
pub fn record_sent(conn: &Connection, id: i64, channel: &str, how: &str) -> Result<()> {
    let tx = write_transaction(conn)?;
    let sent: Option<Option<String>> = tx
        .query_row("SELECT sent FROM ag_check_back WHERE id = ?1", [id], |r| {
            r.get(0)
        })
        .optional()?;
    let Some(sent) = sent else {
        return Ok(());
    };
    let mut kept: Map<String, Value> = sent
        .and_then(|sent| serde_json::from_str(&sent).ok())
        .unwrap_or_default();
    kept.insert(channel.to_string(), json!(how));
    tx.execute(
        "UPDATE ag_check_back SET sent = ?2 WHERE id = ?1",
        params![id, serde_json::to_string(&kept)?],
    )?;
    tx.commit()?;
    Ok(())
}

/// What a row's answer was set with, for the prompt of that answer.
pub fn set_with(conn: &Connection, id: i64) -> Result<SetWith> {
    let options: Option<String> = conn
        .query_row(
            "SELECT options FROM ag_check_back WHERE id = ?1",
            [id],
            |r| r.get(0),
        )
        .optional()?;
    Ok(options.as_deref().map(SetWith::read).unwrap_or_default())
}

/// Forget the check-backs of a chat that is deleted.
pub fn forget_chat(tx: &Connection, chat: i64) -> Result<()> {
    tx.execute(
        "DELETE FROM ag_check_back WHERE conversation_id = ?1",
        [chat],
    )?;
    Ok(())
}

/// Forget the check-backs of a bot that is deleted: nobody is there to come
/// back.
pub fn forget_bot(tx: &Connection, bot: i64, user: &str) -> Result<()> {
    tx.execute(
        "DELETE FROM ag_check_back WHERE bot_id = ?1 AND user_id = ?2",
        params![bot, user],
    )?;
    Ok(())
}

/// How many wait to start by themselves, for the question at quit.
pub fn waiting(conn: &Connection) -> Result<i64> {
    let count = "SELECT COUNT(*) FROM ag_check_back WHERE status = 'pending'";
    Ok(conn.query_row(count, [], |r| r.get(0))?)
}
