//! How much of its underlying one contract is, which scales a position's
//! margin and profit (web `sandbox/contract_size.py`,
//! marketcalls/openalgo#2908).
//!
//! An Indian contract is 1. A crypto one is often a small part of a coin, and
//! a broker lists only the contracts that still trade, so its size is kept
//! with the position for the day it expires, and with each trade for the cost
//! report. A size that is known nowhere is never guessed: at a size of 1 a
//! position would book its profit a thousand times too large.

use super::config::SandboxConfig;
use super::core::Core;
use super::db::{OrderRow, PositionRow, TradeRow};
use super::positions;
use super::types::{dec_to_db, CRYPTO};
use super::Sandbox;
use crate::quantity::Quantity;
use rusqlite::{params, Connection, Transaction};
use rust_decimal::Decimal;

/// Schema 4. The columns start empty: a row from before gets its size from
/// the broker's list ([`Sandbox::keep_contract_sizes`]).
pub(super) fn add_columns(tx: &Transaction) -> rusqlite::Result<()> {
    for (table, add) in [
        (
            "sandbox_positions",
            "ALTER TABLE sandbox_positions ADD COLUMN contract_value TEXT",
        ),
        (
            "sandbox_trades",
            "ALTER TABLE sandbox_trades ADD COLUMN contract_value TEXT",
        ),
    ] {
        let has: i64 = tx.query_row(
            "SELECT COUNT(*) FROM pragma_table_info(?1) WHERE name = 'contract_value'",
            [table],
            |r| r.get(0),
        )?;
        if has == 0 {
            tx.execute_batch(add)?;
        }
    }
    Ok(())
}

/// What the trader reads when a contract's size is not known.
pub(crate) const SIZE_UNKNOWN: &str = "The size of this contract is not known: the broker no longer lists it, and the position was opened before sizes were kept. Its profit cannot be worked out, so it stays open and keeps its margin until the broker lists the contract again. A sandbox reset closes it and frees the margin";

/// The size in the broker's list, or `None` for a crypto contract that is not
/// in it.
fn listed_size(core: &Core, symbol: &str, exchange: &str) -> Option<Decimal> {
    if exchange == CRYPTO {
        core.symbol(symbol, exchange)?;
    }
    Some(core.contract_value(symbol, exchange))
}

/// The size a trade was made at, or `None` for a crypto trade that kept none.
pub(crate) fn traded_size(trade: &TradeRow) -> Option<Decimal> {
    if trade.exchange == CRYPTO {
        trade.contract_value
    } else {
        Some(Decimal::ONE)
    }
}

/// The size kept with a position, else the listed one, else `None`.
pub(crate) fn contract_size(core: &Core, position: &PositionRow) -> Option<Decimal> {
    position
        .contract_value
        .filter(|size| position.exchange == CRYPTO && *size > Decimal::ZERO)
        .or_else(|| listed_size(core, &position.symbol, &position.exchange))
}

/// The contract sizes a fill is booked at.
#[derive(Debug, Clone, Copy)]
pub(crate) struct FillSizes {
    crypto: bool,
    listed: Option<Decimal>,
    held: Option<Decimal>,
}

impl FillSizes {
    /// The sizes for a fill of `order` against `position`. Refused when the
    /// fill closes a position whose size is not known.
    pub fn of(
        core: &Core,
        order: &OrderRow,
        position: Option<&PositionRow>,
    ) -> Result<Self, &'static str> {
        let open = position.filter(|p| p.quantity != 0);
        let held = open.and_then(|p| contract_size(core, p));
        let closes = open.is_some_and(|p| p.quantity.signum() != order.action.sign());
        if closes && held.is_none() {
            return Err(SIZE_UNKNOWN);
        }
        Ok(Self {
            crypto: order.exchange == CRYPTO,
            listed: listed_size(core, &order.symbol, &order.exchange),
            held,
        })
    }

    /// The size the closed part of a position is worth.
    pub fn closed(&self) -> Decimal {
        self.held.unwrap_or(Decimal::ONE)
    }

    /// The size this fill trades at.
    pub fn traded(&self) -> Decimal {
        self.listed.or(self.held).unwrap_or(Decimal::ONE)
    }

    /// What a new position and the trade keep: nothing on an Indian exchange.
    pub fn kept(&self) -> Option<Decimal> {
        self.listed.filter(|_| self.crypto)
    }

    /// The size `position` is marked at once this fill is booked.
    pub fn mark(&self, position: &PositionRow) -> Option<Decimal> {
        position.contract_value.or(self.listed)
    }

    /// The margin the opened part needs; what the order reserved when the
    /// broker does not list the contract and nothing better is known.
    pub fn margin_needed(
        &self,
        cfg: &SandboxConfig,
        order: &OrderRow,
        position_qty: Quantity,
    ) -> Decimal {
        let needed = positions::margin_needed_at_fill(cfg, order, position_qty, self.traded());
        if self.listed.is_none() && needed > Decimal::ZERO {
            order.margin_blocked
        } else {
            needed
        }
    }
}

impl Sandbox {
    /// Give each open crypto position and each crypto trade without a size the
    /// listed one, for rows from before sizes were kept. Run whenever a
    /// contract list is loaded: at every start, analyzer mode on or off, and
    /// after every download. It never fails its caller.
    pub fn keep_contract_sizes(&self) {
        let core = self.core();
        let kept = core.db.with_tx(|tx| -> rusqlite::Result<_> {
            let unknown = fill_sizes(tx, core, &OPEN_POSITIONS)?;
            fill_sizes(tx, core, &TRADES)?;
            Ok(unknown)
        });
        match kept {
            Ok(unknown) => {
                for (symbol, exchange) in unknown {
                    tracing::warn!("Position in {symbol} on {exchange}: {SIZE_UNKNOWN}");
                }
            }
            Err(e) => tracing::error!("Could not keep the contract sizes of the sandbox: {e}"),
        }
    }
}

/// The rows of a table that have no size: how to find their contracts and how
/// to write a size into them.
struct Unsized {
    contracts: &'static str,
    keep: &'static str,
}

/// A position keeps its own time, which says whether it is from an earlier
/// session.
const OPEN_POSITIONS: Unsized = Unsized {
    contracts: "SELECT DISTINCT symbol, exchange FROM sandbox_positions
                 WHERE exchange = ?1 AND contract_value IS NULL AND quantity != 0",
    keep: "UPDATE sandbox_positions SET contract_value = ?1
            WHERE symbol = ?2 AND exchange = ?3 AND contract_value IS NULL AND quantity != 0",
};

const TRADES: Unsized = Unsized {
    contracts: "SELECT DISTINCT symbol, exchange FROM sandbox_trades
                 WHERE exchange = ?1 AND contract_value IS NULL",
    keep: "UPDATE sandbox_trades SET contract_value = ?1
            WHERE symbol = ?2 AND exchange = ?3 AND contract_value IS NULL",
};

/// Fill the empty sizes of `rows` from the broker's list and answer the
/// contracts that are not in it.
fn fill_sizes(
    conn: &Connection,
    core: &Core,
    rows: &Unsized,
) -> rusqlite::Result<Vec<(String, String)>> {
    let contracts: Vec<(String, String)> = {
        let mut stmt = conn.prepare(rows.contracts)?;
        let found = stmt.query_map([CRYPTO], |r| Ok((r.get(0)?, r.get(1)?)))?;
        found.collect::<rusqlite::Result<_>>()?
    };
    let mut unknown = Vec::new();
    for (symbol, exchange) in contracts {
        let Some(size) = listed_size(core, &symbol, &exchange) else {
            unknown.push((symbol, exchange));
            continue;
        };
        conn.execute(rows.keep, params![dec_to_db(size), symbol, exchange])?;
    }
    Ok(unknown)
}
