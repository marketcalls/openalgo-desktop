//! The legs a strategy held before the book kept Live and Sandbox apart (web
//! `database/strategy_book_undecided.py`).
//!
//! `super::sorting` decides what it can. The rest are undecided: they count
//! in both modes, as every leg did before, so that an update by itself
//! changes no figure, until the trader says which one they were. The leg
//! stays as it was; a row of `strategy_carried_legs` holds what it has come
//! to in each mode with that mode's fills since.

use super::super::dispatch::RunMode;
use super::figures::Contract;
use super::rows::{self, Leg};
use super::StrategyBook;
use crate::error::Result;
use rusqlite::{params, Connection};

impl StrategyBook {
    /// Give a strategy's undecided legs to the mode the trader says they
    /// belong to, and answer how many they were.
    ///
    /// That mode's figures stay what they were. The other mode keeps only
    /// the trades known to be its own.
    pub fn settle_undecided(&self, strategy: &str, mode: RunMode) -> Result<usize> {
        self.write(|tx| {
            let mut legs = rows::counted_legs(tx, mode, Some(strategy))?;
            legs.retain(Leg::undecided);
            for leg in &legs {
                settle_tags(tx, &leg.contract, mode)?;
                settle_leg(tx, leg, mode, &self.stamp())?;
            }
            Ok(legs.len())
        })
    }
}

/// Give an undecided leg, with its figures in `mode`, to that mode. The leg
/// the mode has of its own is part of those figures.
pub(super) fn settle_leg(
    conn: &Connection,
    leg: &Leg,
    mode: RunMode,
    now: &str,
) -> rusqlite::Result<()> {
    let c = &leg.contract;
    conn.execute(
        "DELETE FROM strategy_carried_legs WHERE leg_id = ?1",
        [leg.id],
    )?;
    conn.execute(
        "DELETE FROM strategy_positions WHERE mode = ?1 AND user_id = ?2 AND strategy = ?3 \
         AND symbol = ?4 AND exchange = ?5 AND product = ?6",
        params![
            mode.as_str(),
            c.user_id,
            c.strategy,
            c.symbol,
            c.exchange,
            c.product
        ],
    )?;
    conn.execute(
        "UPDATE strategy_positions SET mode = ?2 WHERE id = ?1",
        params![leg.id, mode.as_str()],
    )?;
    let settled = Leg {
        mode: Some(mode),
        ..leg.clone()
    };
    settled.save(conn, mode, now)
}

/// Give the orders booked into an undecided leg the mode it is settled in.
///
/// One without a fill stays undecided: its fill says which mode it was in.
/// An order the mode already has a tag for keeps that one.
pub(super) fn settle_tags(
    conn: &Connection,
    contract: &Contract,
    mode: RunMode,
) -> rusqlite::Result<()> {
    const BOOKED: &str = "applied_quantity > 0 AND mode = 'undecided' AND user_id = ?2 \
         AND strategy = ?3 AND symbol = ?4 AND exchange = ?5 AND product = ?6";
    let named = params![
        mode.as_str(),
        contract.user_id,
        contract.strategy,
        contract.symbol,
        contract.exchange,
        contract.product
    ];
    conn.execute(
        &format!(
            "DELETE FROM strategy_order_tags WHERE {BOOKED} AND orderid IN \
             (SELECT orderid FROM strategy_order_tags WHERE mode = ?1)"
        ),
        named,
    )?;
    conn.execute(
        &format!("UPDATE strategy_order_tags SET mode = ?1 WHERE {BOOKED}"),
        named,
    )?;
    Ok(())
}
