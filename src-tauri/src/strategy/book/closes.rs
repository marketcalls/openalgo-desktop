//! An order that closes a whole position: Close and Close All on the
//! Positions page, Flow's Close Positions node, the sandbox's square-off.
//! It has no leg of its own. Its fill ends the legs the strategies hold in
//! its contract (web `database/strategy_book_db.py`, `_end_legs`).

use super::super::dispatch::RunMode;
use super::figures::{nearer_to_zero, new_part, position_contract, total, without_speck, Today};
use super::rows::{self, Leg, LegsAtClose, Tag};
use crate::events::ClosingOrder;
use rusqlite::{params, Connection};
use std::collections::BTreeSet;

/// A close order's fill, as an order update reports it.
#[derive(Debug, Clone, Copy)]
pub(super) struct CloseFill {
    /// Everything it has filled so far.
    pub filled: f64,
    /// The average price of that, 0 when it is not known.
    pub price: f64,
    pub buys: bool,
    /// Whether nothing of the order is open any more.
    pub completes: bool,
}

/// One leg that ends: what of it, and the average price it was held at.
struct Ending {
    leg: Leg,
    ended: f64,
    average: f64,
}

/// The legs in the contract of a close order.
///
/// An undecided leg ends in this mode only: the other mode's position, if it
/// was that one, is still open.
fn legs_closed_in(
    conn: &Connection,
    contract: &(String, String, String),
    mode: RunMode,
    now: &str,
) -> rusqlite::Result<Vec<Leg>> {
    let legs = rows::legs_in(conn, contract, mode)?;
    rows::follow_undecided(conn, &legs, mode, now)?;
    Ok(legs)
}

/// What a position holds of each leg now, for a close that is recorded.
pub(super) fn held_in(
    conn: &Connection,
    contract: &(String, String, String),
    mode: RunMode,
    today: &Today,
    now: &str,
) -> rusqlite::Result<LegsAtClose> {
    Ok(legs_closed_in(conn, contract, mode, now)?
        .iter()
        .map(|leg| (leg.id, leg.figures.in_position(&leg.contract, today)))
        .filter(|(_, part)| *part != Some(0.0))
        .collect())
}

/// What each order of a close ends of what the position held.
///
/// Whose shares an order of several sold is not known, so each takes from
/// every leg in proportion to its size: when all have filled, every leg has
/// ended at the average price of the whole, and one that is refused leaves
/// its own share open, as the position does.
pub(super) fn shares(held: &LegsAtClose, orders: &[ClosingOrder]) -> Vec<LegsAtClose> {
    let whole = total(orders.iter().map(|order| order.quantity.abs()));
    let mut left = held.clone();
    let mut shares = Vec::with_capacity(orders.len());
    for (place, order) in orders.iter().enumerate() {
        let last = place + 1 == orders.len();
        let fraction = if whole > 0.0 {
            order.quantity.abs() / whole
        } else {
            1.0 / orders.len() as f64
        };
        let share = held.iter().zip(&mut left).map(|((id, part), (_, rest))| {
            let ends = if last {
                *rest
            } else {
                part.map(|p| p * fraction)
            };
            *rest = rest.zip(ends).map(|(r, e)| without_speck(r - e));
            (*id, ends)
        });
        shares.push(share.collect());
    }
    shares
}

/// What a part of a close order took: known only if one strategy had the
/// position.
///
/// One that has it under two products gives up the first leg first. An
/// undecided leg beside another may not have been in this position.
fn taken_from_one(held: &LegsAtClose, legs: &[Leg], mut sold: f64) -> LegsAtClose {
    let owners: Vec<&str> = legs
        .iter()
        .filter(|leg| !leg.undecided() && held.iter().any(|(id, _)| *id == leg.id))
        .map(|leg| leg.contract.strategy.as_str())
        .collect();
    let one_owner = owners.len() == held.len()
        && owners
            .first()
            .is_some_and(|first| owners.iter().all(|o| o == first))
        && held.iter().all(|(_, part)| part.is_some());
    if held.len() != 1 && !one_owner {
        return Vec::new();
    }
    let mut taken = Vec::new();
    for (id, part) in held {
        let Some(part) = part.filter(|part| part * sold > 0.0) else {
            continue;
        };
        let ended = nearer_to_zero(part, sold);
        taken.push((*id, Some(ended)));
        sold = without_speck(sold - ended);
    }
    taken
}

fn part_of(parts: &LegsAtClose, leg_id: i64) -> f64 {
    let found = parts.iter().find(|(id, _)| *id == leg_id);
    found.and_then(|(_, part)| *part).unwrap_or(0.0)
}

/// End what the position held of every leg, once a close order filled
/// completely.
///
/// That is what it held when the close was recorded. A close can rest at the
/// broker, or be reported late, and what was booked in the meantime was not
/// part of the position closed. Neither are delivery shares that are
/// holdings. Where it is not known how many are, the leg is left alone.
///
/// A part of the order that filled is booked as it is reported if one
/// strategy had the position. With several, whose it was is not known, so
/// nothing is booked before the whole has filled.
///
/// What is taken never exceeds what the leg holds now, or what it sold out
/// of its holdings and has not bought back: an exit that filled before the
/// close may be reported after it. Where the order filled less than it ends,
/// the rest had been closed before at a price that is not known, so P&L is
/// booked for the share it filled.
///
/// What is left to end is stored on the close in the same transaction, so a
/// close reported again cannot end the next position.
pub(super) fn end_legs(
    conn: &Connection,
    close: &Tag,
    fill: CloseFill,
    mode: RunMode,
    today: &Today,
    now: &str,
) -> rusqlite::Result<()> {
    let held = &close.legs_at_close;
    let (filled, price) = new_part(
        close.applied_quantity,
        close.applied_notional,
        fill.filled,
        fill.price,
    );
    let c = &close.contract;
    let contract = position_contract(&c.symbol, &c.exchange, &c.product, mode);
    let legs = legs_closed_in(conn, &contract, mode, now)?;
    let sold = if fill.buys { -filled } else { filled };
    let taken = if fill.completes {
        held.clone()
    } else {
        taken_from_one(held, &legs, sold)
    };
    if !fill.completes && taken.is_empty() {
        return Ok(());
    }
    let mut ending = Vec::new();
    for mut leg in legs {
        let closed = part_of(&taken, leg.id);
        let (quantity, average) = leg.figures.held(&leg.contract, today);
        let part = leg.figures.in_position(&leg.contract, today).unwrap_or(0.0);
        let most = if closed > 0.0 {
            quantity.max(part)
        } else {
            quantity.min(part)
        };
        if closed * most <= 0.0 {
            continue;
        }
        if price == 0.0 && quantity == 0.0 {
            // Shares bought back at an unknown price would read as all
            // profit.
            if leg.figures.session_start_quantity.take().is_some() {
                leg.save(conn, mode, now)?;
            }
            continue;
        }
        ending.push(Ending {
            ended: nearer_to_zero(closed, most),
            average,
            leg,
        });
    }
    let net = total(ending.iter().map(|e| e.ended)).abs();
    // An undecided leg may be the other mode's, and then was not in this
    // position.
    let undecided = ending.iter().any(|e| e.leg.undecided());
    let known = if net != 0.0 && !undecided {
        (filled / net).min(1.0)
    } else {
        1.0
    };
    for e in &mut ending {
        // Without a price the P&L is not known, so none is booked: a fill at
        // zero would read as the loss of the whole position.
        let at = if price != 0.0 { price } else { e.average };
        let leg = &mut e.leg;
        leg.figures.book(&leg.contract, today, -e.ended, at, known);
        leg.save(conn, mode, now)?;
    }
    let left: LegsAtClose = held
        .iter()
        .filter_map(|(id, part)| {
            let left = without_speck(part.unwrap_or(0.0) - part_of(&taken, *id));
            (part.is_some_and(|p| p != 0.0) && left != 0.0).then_some((*id, Some(left)))
        })
        .collect();
    conn.execute(
        "UPDATE strategy_order_tags SET legs_at_close = ?2, applied_quantity = ?3, \
         applied_notional = ?4 WHERE id = ?1",
        params![
            close.id,
            rows::legs_at_close_json(&left),
            fill.filled,
            fill.filled * fill.price
        ],
    )?;
    said(close, &ending, price);
    Ok(())
}

fn said(close: &Tag, ending: &[Ending], price: f64) {
    let names: BTreeSet<&str> = ending
        .iter()
        .map(|e| e.leg.contract.strategy.as_str())
        .collect();
    if names.is_empty() {
        return;
    }
    let at = if price != 0.0 {
        price.to_string()
    } else {
        "an unknown price".to_string()
    };
    tracing::info!(
        "Strategy book: {} {} closed at {}, which ends what {} held in the position",
        close.contract.symbol,
        close.contract.product,
        at,
        names.into_iter().collect::<Vec<_>>().join(", ")
    );
}
