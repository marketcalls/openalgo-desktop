//! The strategy book's tables in `openalgo.db`.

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
