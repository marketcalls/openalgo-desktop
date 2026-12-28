//! Persistence for the scalping terminal (web `database/scalping_db.py`), in
//! the main SQLite database with the web's table and column names:
//!
//! * `scalping_sl_state`: one row per leg whose stop loss, target or trailing
//!   stop is managed, unique on `(symbol, exchange, product, mode)`. The row
//!   also holds the leg's exit orders and outlives the stop while there are
//!   any: a leg without a stop then has an inactive row (`is_active = 0`)
//!   with no prices, which no list of stops shows;
//! * `scalping_tracked_symbol`: the instruments the terminal has traded (its
//!   "scalping list"), unique on the same key, which scopes Close All.
//!
//! `mode` is `analyze` (sandbox) or `live`; the same leg can hold one row in
//! each without either overwriting the other.

use crate::db::sqlite::SqliteDb;
use crate::error::Result;
use crate::scalping::monitor::ExitChild;
use crate::services::live_owner::LiveOwner;
use chrono::{DateTime, NaiveDateTime, Utc};
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde_json::{json, Value};
use std::sync::Arc;

pub const MODE_ANALYZE: &str = "analyze";
pub const MODE_LIVE: &str = "live";

/// Migration `075_scalping`: both tables, created only when missing.
pub fn migrate(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS scalping_sl_state (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            symbol VARCHAR(60) NOT NULL,
            exchange VARCHAR(10) NOT NULL,
            product VARCHAR(10) NOT NULL,
            side VARCHAR(4) NOT NULL DEFAULT 'BUY',
            mode VARCHAR(10) NOT NULL DEFAULT 'analyze',
            entry_price FLOAT NOT NULL DEFAULT 0.0,
            quantity INTEGER NOT NULL DEFAULT 0,
            initial_sl FLOAT,
            trailing_enabled BOOLEAN NOT NULL DEFAULT 0,
            trailing_step FLOAT,
            highest_price FLOAT,
            lowest_price FLOAT,
            current_sl FLOAT,
            target FLOAT,
            is_active BOOLEAN NOT NULL DEFAULT 1,
            created_at TEXT NOT NULL DEFAULT (datetime('now')),
            updated_at TEXT NOT NULL DEFAULT (datetime('now')),
            CONSTRAINT uq_scalping_sl_leg UNIQUE (symbol, exchange, product, mode)
        );
        CREATE TABLE IF NOT EXISTS scalping_tracked_symbol (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            symbol VARCHAR(60) NOT NULL,
            exchange VARCHAR(10) NOT NULL,
            product VARCHAR(10) NOT NULL,
            mode VARCHAR(10) NOT NULL DEFAULT 'analyze',
            created_at TEXT NOT NULL DEFAULT (datetime('now')),
            updated_at TEXT NOT NULL DEFAULT (datetime('now')),
            CONSTRAINT uq_scalping_tracked UNIQUE (symbol, exchange, product, mode)
        );",
    )?;
    Ok(())
}

/// Migration `078_scalping_exit_attempts` (LOG-05, LOG-06): the exit attempt
/// a leg has in flight (its child orders), and a version that changes on
/// every edit of the stop, so a decision made on an older stop, or a clear
/// of it, never touches its replacement. Checks before altering; existing
/// rows start at version 0 with no attempt.
pub fn migrate_exit_attempts(conn: &Connection) -> Result<()> {
    let has = |col: &str| -> Result<bool> {
        let n: i64 = conn.query_row(
            "SELECT COUNT(*) FROM pragma_table_info('scalping_sl_state') WHERE name = ?1",
            [col],
            |r| r.get(0),
        )?;
        Ok(n > 0)
    };
    if !has("version")? {
        conn.execute(
            "ALTER TABLE scalping_sl_state ADD COLUMN version INTEGER NOT NULL DEFAULT 0",
            [],
        )?;
    }
    if !has("exit_attempt")? {
        conn.execute(
            "ALTER TABLE scalping_sl_state ADD COLUMN exit_attempt TEXT",
            [],
        )?;
    }
    Ok(())
}

/// Migration `091_scalping_stop_owner` (LOG-07): the broker and account a
/// Live stop was set on, so its exit goes nowhere else. Checks before
/// altering; stops set before it have none and are not compared.
pub fn migrate_stop_owner(conn: &Connection) -> Result<()> {
    for column in ["broker", "broker_account"] {
        if !crate::db::sqlite::migrations::column_exists(conn, "scalping_sl_state", column)? {
            conn.execute_batch(&format!(
                "ALTER TABLE scalping_sl_state ADD COLUMN {} TEXT NOT NULL DEFAULT ''",
                column
            ))?;
        }
    }
    Ok(())
}

/// One managed leg (the web's `_to_dict`).
#[derive(Debug, Clone, PartialEq)]
pub struct SlState {
    pub symbol: String,
    pub exchange: String,
    pub product: String,
    pub mode: String,
    pub side: String,
    pub entry_price: f64,
    pub quantity: i64,
    pub initial_sl: Option<f64>,
    pub trailing_enabled: bool,
    pub trailing_step: Option<f64>,
    pub highest_price: Option<f64>,
    pub lowest_price: Option<f64>,
    pub current_sl: Option<f64>,
    pub target: Option<f64>,
    pub is_active: bool,
    /// Row identity (never sent to the terminal).
    pub id: i64,
    /// Changes on every edit of the stop.
    pub version: i64,
    /// The exit attempt in flight, as stored (JSON).
    pub exit_attempt: Option<String>,
    /// The broker session a Live stop was set on (LOG-07).
    pub owner: LiveOwner,
    /// When the row was last written: saved by the trader, or trailed.
    pub saved_at: Option<DateTime<Utc>>,
}

/// The leg an exit order belongs to, whether or not a stop is set on it.
#[derive(Debug, Clone, PartialEq)]
pub struct ExitLeg {
    pub symbol: String,
    pub exchange: String,
    pub product: String,
    pub mode: String,
    /// The broker session a Live leg's exit goes through (LOG-07).
    pub owner: LiveOwner,
}

impl ExitLeg {
    /// The leg `sl` protects.
    pub fn of(sl: &SlState) -> Self {
        Self {
            symbol: sl.symbol.clone(),
            exchange: sl.exchange.clone(),
            product: sl.product.clone(),
            mode: sl.mode.clone(),
            owner: sl.owner.clone(),
        }
    }

    pub fn key(&self) -> String {
        super::monitor::slkey(&self.mode, &self.symbol, &self.exchange, &self.product)
    }
}

impl SlState {
    pub fn to_dict(&self) -> Value {
        json!({
            "symbol": self.symbol,
            "exchange": self.exchange,
            "product": self.product,
            "mode": self.mode,
            "side": self.side,
            "entry_price": self.entry_price,
            "quantity": self.quantity,
            "initial_sl": self.initial_sl,
            "trailing_enabled": self.trailing_enabled,
            "trailing_step": self.trailing_step,
            "highest_price": self.highest_price,
            "lowest_price": self.lowest_price,
            "current_sl": self.current_sl,
            "target": self.target,
            "is_active": self.is_active,
        })
    }

    fn from_row(r: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            symbol: r.get("symbol")?,
            exchange: r.get("exchange")?,
            product: r.get("product")?,
            mode: r.get("mode")?,
            side: r.get("side")?,
            entry_price: r.get::<_, Option<f64>>("entry_price")?.unwrap_or(0.0),
            quantity: r.get::<_, Option<i64>>("quantity")?.unwrap_or(0),
            initial_sl: r.get("initial_sl")?,
            trailing_enabled: r
                .get::<_, Option<bool>>("trailing_enabled")?
                .unwrap_or(false),
            trailing_step: r.get("trailing_step")?,
            highest_price: r.get("highest_price")?,
            lowest_price: r.get("lowest_price")?,
            current_sl: r.get("current_sl")?,
            target: r.get("target")?,
            is_active: r.get::<_, Option<bool>>("is_active")?.unwrap_or(true),
            id: r.get("id")?,
            version: r.get::<_, Option<i64>>("version")?.unwrap_or(0),
            exit_attempt: r.get("exit_attempt")?,
            owner: LiveOwner::new(
                r.get::<_, String>("broker")?,
                r.get::<_, String>("broker_account")?,
            ),
            saved_at: r
                .get::<_, Option<String>>("updated_at")?
                .and_then(|at| NaiveDateTime::parse_from_str(&at, "%Y-%m-%d %H:%M:%S").ok())
                .map(|at| at.and_utc()),
        })
    }
}

/// A create-or-update request: the key plus every field to set. A `None`
/// field is left as it is (the web's "present and not None" rule).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SlUpsert {
    pub symbol: String,
    pub exchange: String,
    pub product: String,
    pub mode: String,
    pub side: Option<String>,
    pub entry_price: Option<f64>,
    pub quantity: Option<i64>,
    pub initial_sl: Option<f64>,
    pub trailing_enabled: Option<bool>,
    pub trailing_step: Option<f64>,
    pub highest_price: Option<f64>,
    pub lowest_price: Option<f64>,
    pub current_sl: Option<f64>,
    pub target: Option<f64>,
    pub is_active: Option<bool>,
    /// The broker session a Live stop is set on (left as it is when `None`).
    pub owner: Option<LiveOwner>,
}

/// One instrument on the scalping list.
#[derive(Debug, Clone, PartialEq)]
pub struct Tracked {
    pub symbol: String,
    pub exchange: String,
    pub product: String,
    pub mode: String,
}

impl Tracked {
    pub fn to_dict(&self) -> Value {
        json!({
            "symbol": self.symbol,
            "exchange": self.exchange,
            "product": self.product,
            "mode": self.mode,
        })
    }
}

const SL_COLUMNS: &str = "symbol, exchange, product, mode, side, entry_price, quantity, \
     initial_sl, trailing_enabled, trailing_step, highest_price, lowest_price, current_sl, \
     target, is_active, id, version, exit_attempt, broker, broker_account, updated_at";

/// Write `s`'s trail to exactly the row and version it was read from. A
/// late write never brings back a leg cleared meanwhile, and never puts an
/// old level over the one the trader has just saved.
fn write_trail(conn: &Connection, s: &SlState) -> Result<bool> {
    let n = conn.execute(
        "UPDATE scalping_sl_state
         SET current_sl = ?3, highest_price = ?4, lowest_price = ?5, updated_at = datetime('now')
         WHERE id = ?1 AND version = ?2",
        params![
            s.id,
            s.version,
            s.current_sl,
            s.highest_price,
            s.lowest_price
        ],
    )?;
    Ok(n > 0)
}

/// Create or update the stop on one leg's row, and read it back.
fn write_sl(tx: &Connection, u: &SlUpsert) -> Result<SlState> {
    let id: Option<i64> = tx
        .query_row(
            "SELECT id FROM scalping_sl_state
             WHERE symbol = ?1 AND exchange = ?2 AND product = ?3 AND mode = ?4",
            params![u.symbol, u.exchange, u.product, u.mode],
            |r| r.get(0),
        )
        .optional()?;
    let id = match id {
        Some(id) => id,
        None => {
            tx.execute(
                "INSERT INTO scalping_sl_state (symbol, exchange, product, mode)
                 VALUES (?1, ?2, ?3, ?4)",
                params![u.symbol, u.exchange, u.product, u.mode],
            )?;
            tx.last_insert_rowid()
        }
    };
    tx.execute(
        "UPDATE scalping_sl_state SET
            side = COALESCE(?2, side),
            entry_price = COALESCE(?3, entry_price),
            quantity = COALESCE(?4, quantity),
            initial_sl = COALESCE(?5, initial_sl),
            trailing_enabled = COALESCE(?6, trailing_enabled),
            trailing_step = COALESCE(?7, trailing_step),
            highest_price = COALESCE(?8, highest_price),
            lowest_price = COALESCE(?9, lowest_price),
            current_sl = COALESCE(?10, current_sl),
            target = COALESCE(?11, target),
            is_active = COALESCE(?12, CASE WHEN exit_attempt IS NULL THEN is_active ELSE 1 END),
            broker = COALESCE(?13, broker),
            broker_account = COALESCE(?14, broker_account),
            version = version + 1,
            updated_at = datetime('now')
         WHERE id = ?1",
        params![
            id,
            u.side,
            u.entry_price,
            u.quantity,
            u.initial_sl,
            u.trailing_enabled,
            u.trailing_step,
            u.highest_price,
            u.lowest_price,
            u.current_sl,
            u.target,
            u.is_active,
            u.owner.as_ref().map(|o| o.broker.as_str()),
            u.owner.as_ref().map(|o| o.account.as_str()),
        ],
    )?;
    let row = tx.query_row(
        &format!("SELECT {} FROM scalping_sl_state WHERE id = ?1", SL_COLUMNS),
        [id],
        SlState::from_row,
    )?;
    Ok(row)
}

/// Takes the stop off a row at one version and leaves the exit orders on it.
const ORDERS_ALONE: &str = "UPDATE scalping_sl_state SET
        side = 'BUY', entry_price = 0, quantity = 0, initial_sl = NULL,
        trailing_enabled = 0, trailing_step = NULL, highest_price = NULL,
        lowest_price = NULL, current_sl = NULL, target = NULL, is_active = 0,
        version = version + 1, updated_at = datetime('now')
     WHERE id = ?1 AND version = ?2";

#[derive(Clone)]
pub struct Store {
    db: Arc<SqliteDb>,
}

impl Store {
    pub fn new(db: Arc<SqliteDb>) -> Self {
        Self { db }
    }

    /// Create or update one leg's row and return it as stored. A row kept
    /// for exit orders alone becomes a stop again.
    pub fn upsert_sl(&self, u: &SlUpsert) -> Result<SlState> {
        self.upsert_trailed_sl(u, || None)
    }

    /// `upsert_sl` on a stop the monitor may have trailed further than its
    /// row says (`trailed`, read once this write has its turn): that move is
    /// written first, in one transaction, so what the request leaves unset
    /// keeps the level enforced now.
    pub fn upsert_trailed_sl(
        &self,
        u: &SlUpsert,
        trailed: impl FnOnce() -> Option<SlState>,
    ) -> Result<SlState> {
        let conn = self.db.conn()?;
        let tx = crate::db::sqlite::write_transaction(&conn)?;
        if let Some(s) = trailed() {
            write_trail(&tx, &s)?;
        }
        let row = write_sl(&tx, u)?;
        tx.commit()?;
        Ok(row)
    }

    /// Changes the stop of `leg` as `change` says, given the one that is
    /// there, in one transaction; `None` when it changes nothing.
    pub(super) fn change_sl(
        &self,
        leg: &ExitLeg,
        change: impl FnOnce(Option<&SlState>) -> Option<SlUpsert>,
    ) -> Result<Option<SlState>> {
        let conn = self.db.conn()?;
        let tx = crate::db::sqlite::write_transaction(&conn)?;
        let there = tx
            .query_row(
                &format!(
                    "SELECT {} FROM scalping_sl_state WHERE is_active = 1
                        AND symbol = ?1 AND exchange = ?2 AND product = ?3 AND mode = ?4",
                    SL_COLUMNS
                ),
                params![leg.symbol, leg.exchange, leg.product, leg.mode],
                SlState::from_row,
            )
            .optional()?;
        let Some(u) = change(there.as_ref()) else {
            return Ok(None);
        };
        let row = write_sl(&tx, &u)?;
        tx.commit()?;
        Ok(Some(row))
    }

    /// Active legs, optionally of one mode only.
    pub fn active_sl(&self, mode: Option<&str>) -> Result<Vec<SlState>> {
        let conn = self.db.conn()?;
        let mut stmt = conn.prepare(&format!(
            "SELECT {} FROM scalping_sl_state
             WHERE is_active = 1 AND (?1 IS NULL OR mode = ?1) ORDER BY id",
            SL_COLUMNS
        ))?;
        let rows = stmt
            .query_map([mode], SlState::from_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Every leg with a stop or with exit orders on its row, optionally of
    /// one mode only.
    pub fn legs(&self, mode: Option<&str>) -> Result<Vec<SlState>> {
        let conn = self.db.conn()?;
        let mut stmt = conn.prepare(&format!(
            "SELECT {} FROM scalping_sl_state
             WHERE (is_active = 1 OR exit_attempt IS NOT NULL) AND (?1 IS NULL OR mode = ?1)
             ORDER BY id",
            SL_COLUMNS
        ))?;
        let rows = stmt
            .query_map([mode], SlState::from_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Remove one leg's stop (scoped to `mode` when given). True when a stop
    /// went. Exit orders already sent outlive it: the row stays without its
    /// stop, so a stop saved again, a Close or a restart still knows them.
    /// Orders that cannot be read back go with the stop: removing it and
    /// setting it again is the trader's way out of them.
    pub fn delete_sl(
        &self,
        symbol: &str,
        exchange: &str,
        product: &str,
        mode: Option<&str>,
    ) -> Result<bool> {
        let conn = self.db.conn()?;
        let tx = crate::db::sqlite::write_transaction(&conn)?;
        let rows: Vec<(i64, i64, bool, Option<String>)> = tx
            .prepare(
                "SELECT id, version, is_active, exit_attempt FROM scalping_sl_state
                 WHERE symbol = ?1 AND exchange = ?2 AND product = ?3 AND (?4 IS NULL OR mode = ?4)",
            )?
            .query_map(params![symbol, exchange, product, mode], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let mut removed = false;
        for (id, version, active, attempt) in rows {
            let sent = attempt.is_some_and(|t| super::monitor::ExitAttempt::sent_orders(&t));
            if !sent {
                tx.execute("DELETE FROM scalping_sl_state WHERE id = ?1", [id])?;
            } else if active {
                tx.execute(ORDERS_ALONE, [id, version])?;
            } else {
                continue;
            }
            removed = true;
        }
        tx.commit()?;
        Ok(removed)
    }

    /// Remove exactly the stop on this row at this version: one edited or
    /// replaced meanwhile is never deleted by a clear of the old one
    /// (LOG-06). The row stays for its exit orders when `keep_orders`.
    pub fn delete_sl_exact(&self, (id, version): (i64, i64), keep_orders: bool) -> Result<bool> {
        let remove = if keep_orders {
            ORDERS_ALONE
        } else {
            "DELETE FROM scalping_sl_state WHERE id = ?1 AND version = ?2"
        };
        let n = self.db.conn()?.execute(remove, [id, version])?;
        Ok(n > 0)
    }

    /// Record the exit attempt of the stop on row `id`; false when that stop
    /// was removed.
    pub fn set_exit_attempt(&self, id: i64, attempt: Option<&str>) -> Result<bool> {
        let conn = self.db.conn()?;
        let n = conn.execute(
            "UPDATE scalping_sl_state SET exit_attempt = ?2 WHERE id = ?1 AND is_active = 1",
            params![id, attempt],
        )?;
        Ok(n > 0)
    }

    /// Record a leg's exit attempt whether or not it has a stop: the orders
    /// are real either way.
    pub fn keep_exit_attempt(&self, leg: &ExitLeg, attempt: &str) -> Result<()> {
        let conn = self.db.conn()?;
        conn.execute(
            "INSERT INTO scalping_sl_state
                (symbol, exchange, product, mode, is_active, exit_attempt, broker, broker_account)
             VALUES (?1, ?2, ?3, ?4, 0, ?5, ?6, ?7)
             ON CONFLICT (symbol, exchange, product, mode)
             DO UPDATE SET exit_attempt = excluded.exit_attempt",
            params![
                leg.symbol,
                leg.exchange,
                leg.product,
                leg.mode,
                attempt,
                leg.owner.broker,
                leg.owner.account
            ],
        )?;
        Ok(())
    }

    /// A leg's exit attempt is over: its stop stays, and a row kept for the
    /// attempt alone goes.
    pub fn end_exit_attempt(&self, leg: &ExitLeg) -> Result<()> {
        let conn = self.db.conn()?;
        let tx = crate::db::sqlite::write_transaction(&conn)?;
        let key = params![leg.symbol, leg.exchange, leg.product, leg.mode];
        tx.execute(
            "UPDATE scalping_sl_state SET exit_attempt = NULL
             WHERE symbol = ?1 AND exchange = ?2 AND product = ?3 AND mode = ?4",
            key,
        )?;
        tx.execute(
            "DELETE FROM scalping_sl_state
             WHERE symbol = ?1 AND exchange = ?2 AND product = ?3 AND mode = ?4
                AND is_active = 0 AND initial_sl IS NULL AND current_sl IS NULL AND target IS NULL",
            key,
        )?;
        tx.commit()?;
        Ok(())
    }

    /// The record of a leg with these orders goes; their numbers stay.
    pub(super) fn keep_ended(
        &self,
        leg: &ExitLeg,
        orders: &[ExitChild],
        now: DateTime<Utc>,
    ) -> Result<()> {
        super::unconfirmed::keep_ended(&self.db, leg, orders, now)
    }

    /// Whether an order of the page on this leg, on the side `action`, has no
    /// definite answer yet.
    pub(super) fn order_in_doubt(&self, leg: &ExitLeg, action: &str) -> Result<bool> {
        super::unconfirmed::open_for(&self.db, leg, Some(action))
    }

    /// Write a trailed stop back; false when its row is gone or changed.
    pub fn update_trail(&self, s: &SlState) -> Result<bool> {
        write_trail(&*self.db.conn()?, s)
    }

    /// Put an instrument on the scalping list (idempotent).
    pub fn track(&self, symbol: &str, exchange: &str, product: &str, mode: &str) -> Result<()> {
        let conn = self.db.conn()?;
        conn.execute(
            "INSERT OR IGNORE INTO scalping_tracked_symbol (symbol, exchange, product, mode)
             VALUES (?1, ?2, ?3, ?4)",
            params![symbol, exchange, product, mode],
        )?;
        Ok(())
    }

    pub fn tracked(&self, mode: Option<&str>) -> Result<Vec<Tracked>> {
        let conn = self.db.conn()?;
        let mut stmt = conn.prepare(
            "SELECT symbol, exchange, product, mode FROM scalping_tracked_symbol
             WHERE (?1 IS NULL OR mode = ?1) ORDER BY id",
        )?;
        let rows = stmt
            .query_map([mode], |r| {
                Ok(Tracked {
                    symbol: r.get(0)?,
                    exchange: r.get(1)?,
                    product: r.get(2)?,
                    mode: r.get(3)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn clear_tracked(&self, mode: Option<&str>) -> Result<()> {
        let conn = self.db.conn()?;
        conn.execute(
            "DELETE FROM scalping_tracked_symbol WHERE (?1 IS NULL OR mode = ?1)",
            [mode],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// Another connection holds `openalgo.db`'s write lock for `hold`;
    /// returns once it has the lock, and the thread that releases it.
    fn hold_write_lock(path: &std::path::Path, hold: Duration) -> std::thread::JoinHandle<()> {
        let path = path.to_path_buf();
        let (locked, wait) = std::sync::mpsc::channel();
        let holder = std::thread::spawn(move || {
            let c = Connection::open(path).unwrap();
            c.execute_batch("BEGIN IMMEDIATE").unwrap();
            locked.send(()).unwrap();
            std::thread::sleep(hold);
            c.execute_batch("COMMIT").unwrap();
        });
        wait.recv().unwrap();
        holder
    }

    /// A stop saved while another writer holds the database waits for it
    /// and is saved. Opened deferred, the save read first and then asked
    /// to write, and SQLite refused that upgrade at once ("database is
    /// locked") without the busy handler's wait.
    #[test]
    fn a_stop_saved_while_another_write_holds_the_database_waits_and_is_saved() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("openalgo.db");
        let store = Store::new(Arc::new(SqliteDb::new(&path).unwrap()));
        let leg = SlUpsert {
            symbol: "SBIN".into(),
            exchange: "NSE".into(),
            product: "MIS".into(),
            mode: MODE_LIVE.into(),
            side: Some("BUY".into()),
            entry_price: Some(800.0),
            quantity: Some(10),
            initial_sl: Some(790.0),
            is_active: Some(true),
            ..Default::default()
        };
        let hold = Duration::from_millis(300);
        let holder = hold_write_lock(&path, hold);
        let t = Instant::now();
        let saved = store.upsert_sl(&leg);
        holder.join().unwrap();
        let row = saved.expect("the stop is saved once the other write ends");
        assert_eq!(row.initial_sl, Some(790.0));
        assert!(t.elapsed() >= hold / 2, "it waited for the other writer");
        assert_eq!(store.active_sl(None).unwrap().len(), 1);
    }

    /// C-V1: a trailing save that waited behind the trader's own save of the
    /// stop wrote the old trail over the new one.
    #[test]
    fn a_trail_read_from_an_earlier_version_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(Arc::new(
            SqliteDb::new(&dir.path().join("openalgo.db")).unwrap(),
        ));
        let stop = |current_sl: f64| SlUpsert {
            symbol: "NIFTY06OCT2622000CE".into(),
            exchange: "NFO".into(),
            product: "MIS".into(),
            mode: MODE_LIVE.into(),
            current_sl: Some(current_sl),
            is_active: Some(true),
            ..Default::default()
        };
        let mut old = store.upsert_sl(&stop(100.0)).unwrap();
        let new = store.upsert_sl(&stop(122.0)).unwrap();
        old.current_sl = Some(105.0);
        store.update_trail(&old).unwrap();
        assert_eq!(store.active_sl(None).unwrap(), std::slice::from_ref(&new));
        let mut moved = new;
        moved.current_sl = Some(124.0);
        store.update_trail(&moved).unwrap();
        assert_eq!(store.active_sl(None).unwrap()[0].current_sl, Some(124.0));
    }
}
