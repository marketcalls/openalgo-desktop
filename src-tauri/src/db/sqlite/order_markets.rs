//! The markets orders were placed in, per broker, for a broker that lists
//! open orders one market at a time (CoinDCX spot): a resting order is
//! found again after a restart. Desktop only: the web remembers them for
//! the life of its process.

use crate::brokers::common::order_markets::OrderMarket;
use crate::error::Result;
use rusqlite::{params, Connection};

/// Migration 108: at most one row per broker and market.
pub fn migrate(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS broker_order_markets (
            broker_id TEXT NOT NULL,
            market TEXT NOT NULL,
            used_at_ms INTEGER NOT NULL,
            PRIMARY KEY (broker_id, market)
        );",
    )?;
    Ok(())
}

/// Every market kept for `broker`.
pub fn all(conn: &Connection, broker: &str) -> Result<Vec<OrderMarket>> {
    let mut stmt = conn.prepare(
        "SELECT market, used_at_ms FROM broker_order_markets
         WHERE broker_id = ?1 ORDER BY market",
    )?;
    let rows = stmt.query_map(params![broker], |r| {
        Ok(OrderMarket {
            market: r.get(0)?,
            used_at_ms: r.get(1)?,
        })
    })?;
    Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
}

/// Keep `m` for `broker`; a later use is never replaced by an earlier one.
pub fn save(conn: &Connection, broker: &str, m: &OrderMarket) -> Result<()> {
    conn.execute(
        "INSERT INTO broker_order_markets (broker_id, market, used_at_ms)
         VALUES (?1, ?2, ?3)
         ON CONFLICT(broker_id, market)
         DO UPDATE SET used_at_ms = MAX(used_at_ms, excluded.used_at_ms)",
        params![broker, m.market, m.used_at_ms],
    )?;
    Ok(())
}

/// Drop a market of `broker` that was not used after `used_at_ms`.
pub fn forget(conn: &Connection, broker: &str, market: &str, used_at_ms: i64) -> Result<()> {
    conn.execute(
        "DELETE FROM broker_order_markets
         WHERE broker_id = ?1 AND market = ?2 AND used_at_ms <= ?3",
        params![broker, market, used_at_ms],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn used(market: &str, used_at_ms: i64) -> OrderMarket {
        OrderMarket {
            market: market.into(),
            used_at_ms,
        }
    }

    #[test]
    fn a_market_is_kept_per_broker_until_it_is_forgotten() {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();
        migrate(&conn).unwrap();
        save(&conn, "coindcx", &used("BTCINR", 10)).unwrap();
        save(&conn, "coindcx", &used("ETHINR", 20)).unwrap();
        save(&conn, "coindcx", &used("BTCINR", 30)).unwrap();
        // A save that waited behind a later one changes nothing.
        save(&conn, "coindcx", &used("BTCINR", 5)).unwrap();
        save(&conn, "other", &used("BTCINR", 1)).unwrap();
        assert_eq!(
            all(&conn, "coindcx").unwrap(),
            [used("BTCINR", 30), used("ETHINR", 20)]
        );
        // Used again since the look that found it empty: it stays.
        forget(&conn, "coindcx", "BTCINR", 29).unwrap();
        forget(&conn, "coindcx", "ETHINR", 20).unwrap();
        assert_eq!(all(&conn, "coindcx").unwrap(), [used("BTCINR", 30)]);
        assert_eq!(all(&conn, "other").unwrap().len(), 1);
    }
}
