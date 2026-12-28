//! What the book tells its readers: the Strategy P&L node, an OpenScript
//! run's page and the Positions page. Every read names a mode.

use super::super::dispatch::RunMode;
use super::super::store;
use super::figures::{exchange_day, Today};
use super::rows::{self, Leg, Tag};
use super::StrategyBook;
use crate::error::Result;
use chrono::NaiveDateTime;
use serde::{Serialize, Serializer};
use std::collections::HashMap;

/// One strategy's position in one contract, as the book holds it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StrategyLeg {
    pub strategy: String,
    pub symbol: String,
    pub exchange: String,
    pub product: String,
    /// Signed: positive long, negative short.
    pub quantity: f64,
    pub average_price: f64,
    pub realized_pnl: f64,
    pub today_realized_pnl: f64,
    /// When the book took in the last fill, as stored; ISO 8601 when sent.
    #[serde(serialize_with = "as_iso")]
    pub updated_at: String,
}

fn as_iso<S: Serializer>(stored: &str, out: S) -> std::result::Result<S::Ok, S::Error> {
    store::iso(Some(stored)).serialize(out)
}

/// An order a strategy placed that the book has not seen a fill for.
#[derive(Debug, Clone, PartialEq)]
pub struct UnfilledOrder {
    pub orderid: String,
    pub strategy: String,
    pub symbol: String,
    pub exchange: String,
    pub product: String,
    /// When it was placed, as stored: it orders with a leg's `updated_at`.
    pub placed_at: String,
    /// Whether that was on the current exchange day.
    pub placed_today: bool,
    pub closes_position: bool,
    pub booked_quantity: f64,
    pub booked_notional: f64,
    /// What a close still has to end, by strategy and product: 0 where that
    /// is not known.
    pub to_end: HashMap<(String, String), f64>,
}

/// What the strategies hold in one mode, for a page to show.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OpenBook {
    /// The trades known to be of this mode, a flat leg only if it traded in
    /// this session. A delivery leg is there with what it traded this
    /// exchange day, as in the position book, and with an average price of 0
    /// when its own mixes in shares from before.
    pub legs: Vec<StrategyLeg>,
    /// The delivery legs whose part in the position is not known.
    pub unknown_legs: Vec<StrategyLeg>,
    /// The orders placed with a strategy that the book saw no fill for,
    /// within the tag retention.
    ///
    /// The book knows only that no fill arrived: the order may be open,
    /// rejected or cancelled, or it may have filled without the broker
    /// reporting it, so a caller settles each against the order book. A
    /// part-filled order is not listed, because a tag does not carry the
    /// quantity ordered, unless it is a close that has more to end. Nor is
    /// an intraday order of an earlier day, whose position ended with that
    /// day whether it filled or not.
    pub unfilled_orders: Vec<UnfilledOrder>,
    /// The undecided legs, as they were left, for the trader to be asked
    /// about; the P&L figures of both modes include them. One that is closed
    /// and made a profit or a loss is there too: the web settles it with a
    /// command, and the desktop has only the question.
    pub undecided_legs: Vec<StrategyLeg>,
}

/// A leg with its whole quantity.
fn whole(leg: &Leg, today: &Today) -> StrategyLeg {
    let (quantity, average_price) = leg.figures.held(&leg.contract, today);
    StrategyLeg {
        strategy: leg.contract.strategy.clone(),
        symbol: leg.contract.symbol.clone(),
        exchange: leg.contract.exchange.clone(),
        product: leg.contract.product.clone(),
        quantity,
        average_price,
        realized_pnl: leg.figures.realized_pnl,
        today_realized_pnl: leg.figures.realized_today(today),
        updated_at: leg.updated_at.clone(),
    }
}

/// A leg as the position book has it, or `None` when that is not known.
fn position_part(leg: &Leg, today: &Today) -> Option<StrategyLeg> {
    let part = leg.figures.in_position(&leg.contract, today)?;
    let mut shown = whole(leg, today);
    if part != shown.quantity {
        shown.average_price = 0.0;
    }
    shown.quantity = part;
    Some(shown)
}

/// What a close has to end, by holder. One has a second leg where one names
/// no owner.
fn by_holder(tag: &Tag, legs: &[Leg]) -> HashMap<(String, String), f64> {
    let mut totals = HashMap::new();
    for (id, part) in &tag.legs_at_close {
        let Some(leg) = legs.iter().find(|leg| leg.id == *id) else {
            continue;
        };
        let holder = (leg.contract.strategy.clone(), leg.contract.product.clone());
        *totals.entry(holder).or_insert(0.0) += part.unwrap_or(0.0);
    }
    totals
}

/// The exchange day a stored time falls in.
fn day_of(stored: &str) -> Option<String> {
    let at = NaiveDateTime::parse_from_str(stored, "%Y-%m-%d %H:%M:%S%.f").ok()?;
    Some(exchange_day(at.and_utc()).to_string())
}

fn unfilled(tag: Tag, own_legs: &[Leg], today: &Today) -> Option<UnfilledOrder> {
    let placed_today = day_of(&tag.created_at).as_deref() == Some(today.exchange.as_str());
    if !placed_today && tag.contract.ends_with_its_day() {
        return None;
    }
    if tag.legs_at_close.is_empty() && tag.applied_quantity != 0.0 {
        return None;
    }
    Some(UnfilledOrder {
        to_end: by_holder(&tag, own_legs),
        orderid: tag.orderid,
        strategy: tag.contract.strategy,
        symbol: tag.contract.symbol,
        exchange: tag.contract.exchange,
        product: tag.contract.product,
        placed_at: tag.created_at,
        placed_today,
        closes_position: tag.closes_position,
        booked_quantity: tag.applied_quantity,
        booked_notional: tag.applied_notional,
    })
}

impl StrategyBook {
    /// The legs one mode's figures are made of, optionally of one strategy,
    /// and how many of them are undecided.
    pub fn counted_legs(
        &self,
        mode: RunMode,
        strategy: Option<&str>,
    ) -> Result<(Vec<StrategyLeg>, usize)> {
        let conn = self.db.conn()?;
        let counted = rows::counted_legs(&conn, mode, strategy)?;
        let today = self.today();
        let undecided = counted.iter().filter(|leg| leg.undecided()).count();
        Ok((
            counted.iter().map(|l| whole(l, &today)).collect(),
            undecided,
        ))
    }

    /// What the strategies hold in one mode, and what is still unexplained.
    pub fn open_book(&self, mode: RunMode) -> Result<OpenBook> {
        let (legs, tags) = {
            // A fill booked between the two reads would be in neither, or in
            // both.
            let _g = self.lock.lock();
            let conn = self.db.conn()?;
            (
                rows::legs_as_left(&conn, mode)?,
                rows::unfilled_tags(&conn, mode)?,
            )
        };
        let today = self.today();
        let mut book = OpenBook::default();
        let (undecided, own): (Vec<Leg>, Vec<Leg>) =
            legs.into_iter().partition(|leg| leg.undecided());
        for leg in &own {
            let part = leg.figures.in_position(&leg.contract, &today);
            let this_session = leg.figures.trade_date.as_deref() == Some(today.session.as_str());
            if part == Some(0.0) && !this_session {
                continue;
            }
            match position_part(leg, &today) {
                Some(shown) => book.legs.push(shown),
                None => book.unknown_legs.push(whole(leg, &today)),
            }
        }
        book.unfilled_orders = tags
            .into_iter()
            .filter_map(|tag| unfilled(tag, &own, &today))
            .collect();
        book.undecided_legs = undecided
            .iter()
            .map(|leg| whole(leg, &today))
            .filter(|leg| leg.quantity != 0.0 || leg.realized_pnl != 0.0)
            .collect();
        Ok(book)
    }
}

#[cfg(test)]
impl StrategyBook {
    /// The legs known to be of one mode, without the undecided ones (web
    /// `get_strategy_legs`).
    pub(crate) fn own_legs(&self, mode: RunMode) -> Vec<StrategyLeg> {
        let conn = self.db.conn().unwrap();
        let legs = rows::legs(&conn, mode, None).unwrap();
        let own = legs.iter().filter(|leg| !leg.undecided());
        own.map(|leg| whole(leg, &self.today())).collect()
    }
}
