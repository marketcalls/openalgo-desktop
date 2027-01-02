//! Which resting SL orders had their trigger touched (web
//! `sandbox/stop_triggers.py`, marketcalls/openalgo#2908).
//!
//! A stop-limit order whose trigger was touched is a limit order from then
//! on. Its status cannot say so: earlier versions wrote `open` on stops too,
//! and then let their trigger move. So each touch has a row of its own, with
//! the trigger that was touched, and counts only while the order still has
//! that trigger (`OrderRow::COLUMNS`).
//!
//! Every call runs in the caller's transaction: a touch is recorded with the
//! change that opens the order, and forgotten with the one that ends it or
//! moves its trigger.

use super::db::OrderRow;
use super::types::PriceType;
use rusqlite::{params, Connection};

/// Schema 3. An SL order an earlier version left `open` gets no row: it waits
/// for its trigger once more, since nothing says it was touched.
pub(super) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS sandbox_stop_triggers (
  orderid TEXT PRIMARY KEY,
  trigger_price TEXT NOT NULL,
  touched_at TEXT NOT NULL
);";

/// Record that an SL order's trigger was touched. The trigger is copied inside
/// the database, so it equals the order's own to the last digit.
pub(super) fn record(conn: &Connection, order: &OrderRow, now: &str) -> rusqlite::Result<()> {
    if order.price_type != PriceType::Sl {
        return Ok(());
    }
    conn.execute(
        "INSERT OR REPLACE INTO sandbox_stop_triggers (orderid, trigger_price, touched_at)
         SELECT orderid, trigger_price, ?1 FROM sandbox_orders
         WHERE id = ?2 AND trigger_price IS NOT NULL",
        params![now, order.id],
    )?;
    Ok(())
}

/// Drop an SL order's record: it ended, or its trigger moves.
pub(super) fn forget(conn: &Connection, order: &OrderRow) -> rusqlite::Result<()> {
    if order.price_type == PriceType::Sl {
        conn.execute(
            "DELETE FROM sandbox_stop_triggers WHERE orderid = ?1",
            params![order.orderid],
        )?;
    }
    Ok(())
}

/// Drop the records of orders that no longer rest: a reset ended them at
/// once, or an earlier version that knows no records did.
pub(super) fn drop_ended(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute(
        "DELETE FROM sandbox_stop_triggers WHERE orderid NOT IN
           (SELECT orderid FROM sandbox_orders WHERE order_status IN ('open','trigger pending'))",
        [],
    )?;
    Ok(())
}
