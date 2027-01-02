//! `ag_watch` (migration `153_agent_watches`), column for column as the
//! web's, without its `fired_words`: what a watch saw is on the check-back it
//! became ([`CheckBack::seen`](check_backs::store::CheckBack)). `account`,
//! whose order a live one is, is the desktop's own.
//!
//! A row goes from `watching` (or `paused` by the trader, and back) to
//! `fired`, `expired` or `cancelled`, each step one update that names the
//! state it starts from. [`fire`] moves it and adds the check-back that
//! brings the bot back in one transaction, so a watch fires once, whatever
//! notices it.

use super::level::Level;
use crate::agent::also_send::{SendTo, SetWith};
use crate::agent::bots::lasting::note_outside;
use crate::agent::check_backs::store::{self as check_backs, automations_on, time, Bots};
use crate::agent::conversations::store::{iso, stamp};
use crate::db::sqlite::write_transaction;
use crate::error::Result;
use chrono::{DateTime, Utc};
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde_json::{json, Map, Value};

/// Watches at once in one chat, of one bot and of the trader (the web's).
pub const PER_CHAT: i64 = 10;
pub const PER_BOT: i64 = 50;
pub const PER_TRADER: i64 = 100;
/// The states of one that is on.
pub const ON: [&str; 2] = ["watching", "paused"];
/// Ended ones kept for one chat.
const KEPT: i64 = 50;
const ORDER: &str = "order";

/// Migration `153_agent_watches`. Ids are never given twice
/// (`AUTOINCREMENT`): a bot names one by its number long after it ended.
pub fn migrate(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS ag_watch (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            user_id TEXT NOT NULL,
            bot_id INTEGER,
            conversation_id INTEGER NOT NULL
                REFERENCES ag_conversation (id) ON DELETE CASCADE,
            symbol TEXT NOT NULL,
            exchange TEXT NOT NULL,
            orderid TEXT,
            paper INTEGER NOT NULL DEFAULT 0,
            account TEXT,
            condition TEXT NOT NULL,
            level REAL NOT NULL,
            note TEXT NOT NULL,
            status TEXT NOT NULL DEFAULT 'watching',
            set_price REAL,
            last_price REAL,
            checked_at TEXT,
            fired_price REAL,
            expires_at TEXT NOT NULL,
            options TEXT NOT NULL DEFAULT '{}',
            created_at TEXT NOT NULL,
            ended_at TEXT
        );
        CREATE INDEX IF NOT EXISTS ix_ag_watch_conversation
            ON ag_watch (conversation_id);
        CREATE INDEX IF NOT EXISTS ix_ag_watch_status ON ag_watch (status);",
    )?;
    Ok(())
}

/// An order of the sandbox's, or of a broker account.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WatchedOrder {
    pub orderid: String,
    pub sandbox: bool,
    /// Whose order a live one is, not readable
    /// ([`ties::account_now`](crate::agent::unattended::ties::account_now)):
    /// two brokers may give one number.
    pub account: Option<String>,
}

/// What a watch waits for.
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    Price(Level),
    /// The order's end.
    Order(WatchedOrder),
}

impl Target {
    fn level(&self) -> Option<&Level> {
        match self {
            Target::Price(level) => Some(level),
            Target::Order(_) => None,
        }
    }

    fn order(&self) -> Option<&WatchedOrder> {
        match self {
            Target::Price(_) => None,
            Target::Order(order) => Some(order),
        }
    }

    fn condition(&self) -> &'static str {
        self.level().map_or(ORDER, Level::side)
    }

    /// The web's `level`, which is 0 of an order.
    fn price(&self) -> f64 {
        self.level().map_or(0.0, |level| level.price)
    }
}

/// One watch as it is kept.
#[derive(Debug, Clone, PartialEq)]
pub struct Watch {
    pub id: i64,
    user: String,
    pub bot: Option<i64>,
    pub conversation: i64,
    pub symbol: String,
    pub exchange: String,
    pub target: Target,
    pub note: String,
    pub status: String,
    pub set_with: SetWith,
    pub last_price: Option<f64>,
    pub expires_at: DateTime<Utc>,
    set_price: Option<f64>,
    fired_price: Option<f64>,
    checked_at: Option<String>,
    created_at: String,
    ended_at: Option<String>,
}

/// The one reading of watches.
macro_rules! watches {
    ($($which:expr),+) => {
        concat!(
            "SELECT id, user_id, bot_id, conversation_id, symbol, exchange, orderid, paper,
                account, condition, level, note, status, options, last_price, expires_at,
                set_price, fired_price, checked_at, created_at, ended_at
             FROM ag_watch WHERE ",
            $($which),+
        )
    };
}

impl Watch {
    fn from_row(r: &Row<'_>) -> rusqlite::Result<Watch> {
        let condition: String = r.get(9)?;
        let target = if condition == ORDER {
            Target::Order(WatchedOrder {
                orderid: r.get::<_, Option<String>>(6)?.unwrap_or_default(),
                sandbox: r.get(7)?,
                account: r.get(8)?,
            })
        } else {
            Target::Price(Level {
                above: condition == "above",
                price: r.get(10)?,
            })
        };
        Ok(Watch {
            id: r.get(0)?,
            user: r.get(1)?,
            bot: r.get(2)?,
            conversation: r.get(3)?,
            symbol: r.get(4)?,
            exchange: r.get(5)?,
            target,
            note: r.get(11)?,
            status: r.get(12)?,
            set_with: SetWith::read(&r.get::<_, String>(13)?),
            last_price: r.get(14)?,
            expires_at: time(&r.get::<_, String>(15)?),
            set_price: r.get(16)?,
            fired_price: r.get(17)?,
            checked_at: r.get(18)?,
            created_at: r.get(19)?,
            ended_at: r.get(20)?,
        })
    }

    pub fn is_on(&self) -> bool {
        ON.contains(&self.status.as_str())
    }

    pub fn is_paused(&self) -> bool {
        self.status == "paused"
    }

    /// As the page reads it (the web's `watch_to_dict`).
    pub fn to_json(&self) -> Value {
        let at = |stored: &Option<String>| stored.as_deref().map(iso);
        let mut row = Map::new();
        row.insert("id".into(), json!(self.id));
        row.insert("conversation_id".into(), json!(self.conversation));
        row.insert("symbol".into(), json!(self.symbol));
        row.insert("exchange".into(), json!(self.exchange));
        let order = self.target.order().map(|order| &order.orderid);
        row.insert("orderid".into(), json!(order));
        row.insert("condition".into(), json!(self.target.condition()));
        row.insert("level".into(), json!(self.target.price()));
        row.insert("note".into(), json!(self.note));
        row.insert("status".into(), json!(self.status));
        row.insert("bot_id".into(), json!(self.bot));
        row.insert("set_price".into(), json!(self.set_price));
        row.insert("last_price".into(), json!(self.last_price));
        row.insert("checked_at".into(), json!(at(&self.checked_at)));
        row.insert("fired_price".into(), json!(self.fired_price));
        row.insert("expires_at".into(), iso(&stamp(self.expires_at)));
        row.insert("created_at".into(), iso(&self.created_at));
        row.insert("ended_at".into(), json!(at(&self.ended_at)));
        self.set_with.to.write_into(&mut row);
        Value::Object(row)
    }
}

/// A watch to set.
pub struct NewWatch<'a> {
    pub user: &'a str,
    pub bot: Option<i64>,
    pub conversation: i64,
    pub symbol: &'a str,
    pub exchange: &'a str,
    pub target: &'a Target,
    pub note: &'a str,
    /// What its instrument traded at when it was set.
    pub price: Option<f64>,
    pub expires_at: DateTime<Utc>,
    pub set_with: &'a SetWith,
    /// The answer that sets it has read text from outside OpenAlgo.
    pub outside: bool,
}

/// Set one, unless its chat, its bot or the trader has as many as they may;
/// its number, or why not, for the bot to read.
pub fn add(
    conn: &Connection,
    new: &NewWatch<'_>,
    now: DateTime<Utc>,
) -> Result<std::result::Result<i64, String>> {
    let tx = write_transaction(conn)?;
    if let Some(full) = no_room(&tx, new)? {
        return Ok(Err(full));
    }
    let Some(id) = insert(&tx, new, "watching", now)? else {
        return Ok(Err(check_backs::CHAT_DELETED.into()));
    };
    tx.commit()?;
    Ok(Ok(id))
}

/// Add one that waits for the trader to turn it on, in the caller's
/// transaction, which has looked whether there is room for it.
pub fn add_paused(tx: &Connection, new: &NewWatch<'_>, now: DateTime<Utc>) -> Result<Option<i64>> {
    insert(tx, new, "paused", now)
}

/// Its number; none when its chat is gone.
fn insert(
    tx: &Connection,
    new: &NewWatch<'_>,
    status: &str,
    now: DateTime<Utc>,
) -> Result<Option<i64>> {
    let order = new.target.order();
    let stored = tx.execute(
        "INSERT INTO ag_watch
            (user_id, bot_id, conversation_id, symbol, exchange, orderid, paper, account,
             condition, level, note, set_price, last_price, expires_at, options, created_at,
             status)
         SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?12, ?13, ?14, ?15, ?16
         WHERE EXISTS (SELECT 1 FROM ag_conversation WHERE id = ?3 AND user_id = ?1)",
        params![
            new.user,
            new.bot,
            new.conversation,
            new.symbol,
            new.exchange,
            order.map(|order| &order.orderid),
            order.is_some_and(|order| order.sandbox),
            order.and_then(|order| order.account.as_ref()),
            new.target.condition(),
            new.target.price(),
            new.note,
            new.price,
            stamp(new.expires_at),
            new.set_with.stored()?,
            stamp(now),
            status,
        ],
    )?;
    if stored == 0 {
        return Ok(None);
    }
    let id = tx.last_insert_rowid();
    note_outside(tx, new.conversation, new.outside)?;
    prune(tx, new.conversation)?;
    Ok(Some(id))
}

/// Why no more may be set; none while there is room.
fn no_room(tx: &Connection, new: &NewWatch<'_>) -> Result<Option<String>> {
    let (in_chat, of_bot, all): (i64, i64, i64) = tx.query_row(
        "SELECT COALESCE(SUM(conversation_id = ?2), 0), COALESCE(SUM(bot_id IS ?3), 0), COUNT(*)
         FROM ag_watch WHERE user_id = ?1 AND status IN ('watching', 'paused')",
        params![new.user, new.conversation, new.bot],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    Ok(if in_chat >= PER_CHAT {
        Some(format!("This chat already has {} watches.", PER_CHAT))
    } else if of_bot >= PER_BOT {
        Some(format!("This bot already has {} watches.", PER_BOT))
    } else if all >= PER_TRADER {
        Some(format!(
            "You already have {} watches across your bots.",
            PER_TRADER
        ))
    } else {
        None
    })
}

/// Forget a chat's oldest ended ones.
fn prune(tx: &Connection, chat: i64) -> Result<()> {
    tx.execute(
        "DELETE FROM ag_watch WHERE id IN
            (SELECT id FROM ag_watch WHERE conversation_id = ?1 AND ended_at IS NOT NULL
             ORDER BY id DESC LIMIT -1 OFFSET ?2)",
        params![chat, KEPT],
    )?;
    Ok(())
}

/// A chat's watches that are on, and the ones that expired, oldest first.
pub fn of_chat(conn: &Connection, chat: i64, user: &str) -> Result<Vec<Watch>> {
    let mut found = conn.prepare(watches!(
        "conversation_id = ?1 AND user_id = ?2
         AND status IN ('watching', 'paused', 'expired') ORDER BY id"
    ))?;
    let found = found.query_map(params![chat, user], Watch::from_row)?;
    Ok(found.collect::<rusqlite::Result<_>>()?)
}

/// The watches that are on of one bot, or of every bot, oldest first.
pub fn on(conn: &Connection, user: &str, of: Bots) -> Result<Vec<Watch>> {
    let (every, bot) = of.parts();
    let mut found = conn.prepare(watches!(
        "user_id = ?1 AND status IN ('watching', 'paused') AND (?2 OR bot_id IS ?3) ORDER BY id"
    ))?;
    let found = found.query_map(params![user, every, bot], Watch::from_row)?;
    Ok(found.collect::<rusqlite::Result<_>>()?)
}

/// The prices that are watched for, of the bots that may start anything by
/// themselves.
pub fn prices(conn: &Connection, user: &str, now: DateTime<Utc>) -> Result<Vec<Watch>> {
    let mut found = conn.prepare(watches!(
        "user_id = ?1 AND status = 'watching' AND expires_at > ?2 AND orderid IS NULL AND ",
        automations_on!("ag_watch"),
        " ORDER BY id"
    ))?;
    let found = found.query_map(params![user, stamp(now)], Watch::from_row)?;
    Ok(found.collect::<rusqlite::Result<_>>()?)
}

/// The orders that are watched. One of a bot whose automations are off too:
/// its end comes once, and what it becomes waits until they are on.
pub fn orders(conn: &Connection, user: &str, now: DateTime<Utc>) -> Result<Vec<Watch>> {
    let mut found = conn.prepare(watches!(
        "user_id = ?1 AND status = 'watching' AND expires_at > ?2 AND orderid IS NOT NULL
         ORDER BY id"
    ))?;
    let found = found.query_map(params![user, stamp(now)], Watch::from_row)?;
    Ok(found.collect::<rusqlite::Result<_>>()?)
}

/// One of the trader's, whatever became of it.
pub fn get(conn: &Connection, id: i64, user: &str) -> Result<Option<Watch>> {
    let found = conn
        .query_row(
            watches!("id = ?1 AND user_id = ?2"),
            params![id, user],
            Watch::from_row,
        )
        .optional()?;
    Ok(found)
}

/// Change where the answer of one that is on also goes; false when there is
/// no such one in the chat.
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
        "UPDATE ag_watch SET options = ?2
         WHERE id = ?1 AND status IN ('watching', 'paused')",
        params![id, set_with.stored()?],
    )?;
    tx.commit()?;
    Ok(changed == 1)
}

/// Stop one, or clear an expired one from the chat.
pub fn cancel(
    conn: &Connection,
    id: i64,
    chat: i64,
    user: &str,
    now: DateTime<Utc>,
) -> Result<bool> {
    let changed = conn.execute(
        "UPDATE ag_watch SET status = 'cancelled', ended_at = ?4
         WHERE id = ?1 AND conversation_id = ?2 AND user_id = ?3
         AND status IN ('watching', 'paused', 'expired')",
        params![id, chat, user, stamp(now)],
    )?;
    Ok(changed == 1)
}

/// Pause one that watches, or let a paused one go on; the row as it stands
/// then, none when it is not the trader's. A paused one still ends at its
/// time.
pub fn set_paused(conn: &Connection, id: i64, user: &str, paused: bool) -> Result<Option<Watch>> {
    let (from, to) = if paused {
        ("watching", "paused")
    } else {
        ("paused", "watching")
    };
    conn.execute(
        "UPDATE ag_watch SET status = ?4 WHERE id = ?1 AND user_id = ?2 AND status = ?3",
        params![id, user, from, to],
    )?;
    get(conn, id, user)
}

/// End the ones whose time is over; the chats they were in.
pub fn expire(conn: &Connection, user: &str, now: DateTime<Utc>) -> Result<Vec<i64>> {
    let mut ended = conn.prepare(
        "UPDATE ag_watch SET status = 'expired', ended_at = ?2
         WHERE user_id = ?1 AND status IN ('watching', 'paused') AND expires_at <= ?2
         RETURNING conversation_id",
    )?;
    let ended = ended.query_map(params![user, stamp(now)], |r| r.get(0))?;
    distinct(ended)
}

fn distinct(chats: impl Iterator<Item = rusqlite::Result<i64>>) -> Result<Vec<i64>> {
    let mut chats = chats.collect::<rusqlite::Result<Vec<i64>>>()?;
    chats.sort_unstable();
    chats.dedup();
    Ok(chats)
}

/// Keep what the watched instruments trade at, for the page to show; the
/// chats of the ones still on.
pub fn record_prices(
    conn: &Connection,
    moved: &[(i64, f64)],
    now: DateTime<Utc>,
) -> Result<Vec<i64>> {
    let (tx, mut chats) = (write_transaction(conn)?, Vec::new());
    for (id, price) in moved {
        let chat = tx
            .query_row(
                "UPDATE ag_watch SET last_price = ?2, checked_at = ?3
                 WHERE id = ?1 AND status = 'watching' RETURNING conversation_id",
                params![id, price, stamp(now)],
                |r| r.get(0),
            )
            .optional()?;
        chats.extend(chat.map(Ok));
    }
    tx.commit()?;
    distinct(chats.into_iter())
}

/// What a watch saw.
#[derive(Debug, Clone, PartialEq)]
pub struct Saw {
    /// None where an order's update names no price.
    pub price: Option<f64>,
    pub words: String,
    /// The words hold a broker's own: the chat has read text from outside
    /// from then on.
    pub outside: bool,
}

/// A watch is met: it ends, and its bot comes back to the chat now, both or
/// neither. The chat; none when it ended, was paused or ran out before.
pub fn fire(conn: &Connection, id: i64, saw: &Saw, now: DateTime<Utc>) -> Result<Option<i64>> {
    let tx = write_transaction(conn)?;
    let fired = tx.execute(
        "UPDATE ag_watch SET status = 'fired', fired_price = ?2,
            last_price = COALESCE(?2, last_price), checked_at = ?3, ended_at = ?3
         WHERE id = ?1 AND status = 'watching' AND expires_at > ?3",
        params![id, saw.price, stamp(now)],
    )?;
    if fired == 0 {
        return Ok(None);
    }
    let row = tx.query_row(watches!("id = ?1"), [id], Watch::from_row)?;
    let back = check_backs::NewCheckBack {
        user: &row.user,
        bot: row.bot,
        conversation: row.conversation,
        note: &row.note,
        due_at: now,
        set_with: &row.set_with,
        outside: saw.outside,
    };
    check_backs::add_of_watch(&tx, &back, row.id, &saw.words, now)?;
    tx.commit()?;
    Ok(Some(row.conversation))
}

/// Forget the watches of a chat that is deleted.
pub fn forget_chat(tx: &Connection, chat: i64) -> Result<()> {
    tx.execute("DELETE FROM ag_watch WHERE conversation_id = ?1", [chat])?;
    Ok(())
}

/// Forget the watches of a bot that is deleted.
pub fn forget_bot(tx: &Connection, bot: i64, user: &str) -> Result<()> {
    tx.execute(
        "DELETE FROM ag_watch WHERE bot_id = ?1 AND user_id = ?2",
        params![bot, user],
    )?;
    Ok(())
}

/// How many watch a price, and how many an order, for the question at quit.
pub fn watching(conn: &Connection) -> Result<(i64, i64)> {
    Ok(conn.query_row(
        "SELECT COALESCE(SUM(orderid IS NULL), 0), COUNT(orderid)
         FROM ag_watch WHERE status = 'watching'",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?)
}
