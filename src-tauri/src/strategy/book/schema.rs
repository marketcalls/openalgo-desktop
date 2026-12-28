//! The strategy book's tables in `openalgo.db`: the web's, column for
//! column, so a book reads the same in both.

use crate::error::Result;
use rusqlite::Connection;

/// Migration `073_strategy_book`.
pub fn migrate(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS strategy_order_tags (
            id INTEGER PRIMARY KEY,
            orderid VARCHAR(64) NOT NULL UNIQUE,
            user_id VARCHAR(64) NOT NULL,
            strategy VARCHAR(120) NOT NULL,
            symbol VARCHAR(64) NOT NULL,
            exchange VARCHAR(20) NOT NULL,
            product VARCHAR(20) NOT NULL,
            applied_quantity FLOAT NOT NULL DEFAULT 0.0,
            applied_notional FLOAT NOT NULL DEFAULT 0.0,
            created_at DATETIME NOT NULL
        );
        CREATE INDEX IF NOT EXISTS ix_strategy_order_tags_orderid ON strategy_order_tags (orderid);
        CREATE INDEX IF NOT EXISTS ix_strategy_order_tags_user_id ON strategy_order_tags (user_id);
        CREATE INDEX IF NOT EXISTS ix_strategy_order_tags_strategy ON strategy_order_tags (strategy);
        CREATE TABLE IF NOT EXISTS strategy_pending_fills (
            id INTEGER PRIMARY KEY,
            orderid VARCHAR(64) NOT NULL,
            filled_quantity FLOAT NOT NULL,
            average_price FLOAT NOT NULL,
            action VARCHAR(10) NOT NULL,
            created_at DATETIME NOT NULL
        );
        CREATE INDEX IF NOT EXISTS ix_strategy_pending_fills_orderid ON strategy_pending_fills (orderid);
        CREATE TABLE IF NOT EXISTS strategy_positions (
            id INTEGER PRIMARY KEY,
            user_id VARCHAR(64) NOT NULL,
            strategy VARCHAR(120) NOT NULL,
            symbol VARCHAR(64) NOT NULL,
            exchange VARCHAR(20) NOT NULL,
            product VARCHAR(20) NOT NULL,
            quantity FLOAT NOT NULL DEFAULT 0.0,
            average_price FLOAT NOT NULL DEFAULT 0.0,
            realized_pnl FLOAT NOT NULL DEFAULT 0.0,
            today_realized_pnl FLOAT NOT NULL DEFAULT 0.0,
            trade_date VARCHAR(10),
            updated_at DATETIME NOT NULL,
            CONSTRAINT uq_strategy_leg UNIQUE (user_id, strategy, symbol, exchange, product)
        );
        CREATE INDEX IF NOT EXISTS ix_strategy_positions_user_id ON strategy_positions (user_id);
        CREATE INDEX IF NOT EXISTS ix_strategy_positions_strategy ON strategy_positions (strategy);
        CREATE INDEX IF NOT EXISTS ix_strategy_positions_symbol ON strategy_positions (symbol);",
    )?;
    Ok(())
}

/// The columns both kinds of leg keep a position in.
const FIGURES: &str = "quantity FLOAT NOT NULL DEFAULT 0.0,
            average_price FLOAT NOT NULL DEFAULT 0.0,
            realized_pnl FLOAT NOT NULL DEFAULT 0.0,
            today_realized_pnl FLOAT NOT NULL DEFAULT 0.0,
            trade_date VARCHAR(10),
            traded_on VARCHAR(10),
            session_start_quantity FLOAT,
            updated_at DATETIME NOT NULL";

/// Migration `111_strategy_book_modes` (web openalgo#2972): Live and Sandbox
/// are two books, an order can close a whole position, and a leg knows the
/// day it traded on.
///
/// Every row is kept with its id and its figures, as `undecided`: what mode
/// it was in is written in the logs and the sandbox, which are other files
/// (`super::sorting`). Two tables are copied, because SQLite cannot change
/// the unique key of one that exists: the order tags (30 days of them) and
/// the legs (one per strategy and contract).
pub fn migrate_modes(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE strategy_order_tags_by_mode (
            id INTEGER PRIMARY KEY,
            orderid VARCHAR(64) NOT NULL,
            mode VARCHAR(10) NOT NULL DEFAULT 'undecided',
            user_id VARCHAR(64) NOT NULL,
            strategy VARCHAR(120) NOT NULL,
            symbol VARCHAR(64) NOT NULL,
            exchange VARCHAR(20) NOT NULL,
            product VARCHAR(20) NOT NULL,
            closes_position BOOLEAN NOT NULL DEFAULT 0,
            legs_at_close JSON,
            applied_quantity FLOAT NOT NULL DEFAULT 0.0,
            applied_notional FLOAT NOT NULL DEFAULT 0.0,
            created_at DATETIME NOT NULL
        );
        INSERT INTO strategy_order_tags_by_mode (id, orderid, user_id, strategy, symbol, exchange,
            product, applied_quantity, applied_notional, created_at)
            SELECT id, orderid, user_id, strategy, symbol, exchange, product, applied_quantity,
                applied_notional, created_at FROM strategy_order_tags;
        DROP TABLE strategy_order_tags;
        ALTER TABLE strategy_order_tags_by_mode RENAME TO strategy_order_tags;
        CREATE UNIQUE INDEX uq_strategy_order_tag ON strategy_order_tags (orderid, mode);
        CREATE INDEX ix_strategy_order_tags_user_id ON strategy_order_tags (user_id);
        CREATE INDEX ix_strategy_order_tags_strategy ON strategy_order_tags (strategy);
        ALTER TABLE strategy_pending_fills
            ADD COLUMN mode VARCHAR(10) NOT NULL DEFAULT 'undecided';
        ALTER TABLE strategy_pending_fills
            ADD COLUMN completes_order BOOLEAN NOT NULL DEFAULT 0;",
    )?;
    conn.execute_batch(&format!(
        "CREATE TABLE strategy_positions_by_mode (
            id INTEGER PRIMARY KEY,
            user_id VARCHAR(64) NOT NULL,
            strategy VARCHAR(120) NOT NULL,
            symbol VARCHAR(64) NOT NULL,
            exchange VARCHAR(20) NOT NULL,
            product VARCHAR(20) NOT NULL,
            mode VARCHAR(10) NOT NULL DEFAULT 'undecided',
            {FIGURES},
            CONSTRAINT uq_strategy_leg UNIQUE (user_id, strategy, symbol, exchange, product, mode)
        );
        INSERT INTO strategy_positions_by_mode (id, user_id, strategy, symbol, exchange, product,
            quantity, average_price, realized_pnl, today_realized_pnl, trade_date, updated_at)
            SELECT id, user_id, strategy, symbol, exchange, product, quantity, average_price,
                realized_pnl, today_realized_pnl, trade_date, updated_at FROM strategy_positions;
        DROP TABLE strategy_positions;
        ALTER TABLE strategy_positions_by_mode RENAME TO strategy_positions;
        CREATE INDEX ix_strategy_positions_user_id ON strategy_positions (user_id);
        CREATE INDEX ix_strategy_positions_strategy ON strategy_positions (strategy);
        CREATE INDEX ix_strategy_positions_symbol ON strategy_positions (symbol);
        CREATE TABLE strategy_carried_legs (
            id INTEGER PRIMARY KEY,
            leg_id INTEGER NOT NULL,
            mode VARCHAR(10) NOT NULL,
            {FIGURES},
            CONSTRAINT uq_strategy_carried_leg UNIQUE (leg_id, mode)
        );"
    ))?;
    Ok(())
}
