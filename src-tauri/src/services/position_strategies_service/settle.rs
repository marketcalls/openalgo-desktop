//! What each strategy holds when the broker reported no fills: the day's
//! orders settled against its order book, for the answer alone (web
//! `services/position_strategies_service.py`). Arithmetic, without I/O.

use super::pages::page_name;
use crate::brokers::types::{ExactRow, Order};
use crate::strategy::book::{
    is_carried, nearer_to_zero, net_fill, new_part, position_contract, total, without_speck,
    FilledOrder, StrategyLeg, UnfilledOrder,
};
use crate::strategy::RunMode;
use indexmap::{IndexMap, IndexSet};
use rust_decimal::prelude::ToPrimitive;
use std::collections::{HashMap, HashSet};

/// Symbol, exchange and product, as a mode's position book tells positions
/// apart.
pub type PositionKey = (String, String, String);

/// Who holds which contract.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Holder {
    pub strategy: String,
    pub symbol: String,
    pub exchange: String,
    pub product: String,
}

impl Holder {
    pub fn of_leg(leg: &StrategyLeg) -> Self {
        Self {
            strategy: leg.strategy.clone(),
            symbol: leg.symbol.clone(),
            exchange: leg.exchange.clone(),
            product: leg.product.clone(),
        }
    }

    fn of_order(order: &UnfilledOrder) -> Self {
        Self {
            strategy: order.strategy.clone(),
            symbol: order.symbol.clone(),
            exchange: order.exchange.clone(),
            product: order.product.clone(),
        }
    }

    pub fn of_filled(order: &FilledOrder) -> Self {
        Self {
            strategy: order.strategy.clone(),
            symbol: order.symbol.clone(),
            exchange: order.exchange.clone(),
            product: order.product.clone(),
        }
    }

    /// Whether it is a page of OpenAlgo's, and not a strategy.
    pub fn is_page(&self) -> bool {
        page_name(&self.strategy).is_some()
    }

    /// Whether the position book keeps its position from one day to the next.
    pub fn is_carried(&self) -> bool {
        is_carried(&self.exchange, &self.product)
    }

    /// The position it has a part of in a mode's position book.
    pub fn contract(&self, mode: RunMode) -> PositionKey {
        position_contract(&self.symbol, &self.exchange, &self.product, mode)
    }

    /// [`Holder::contract`] at the broker, whose books settle the orders.
    fn position(&self) -> PositionKey {
        self.contract(RunMode::Live)
    }
}

/// What one holder has of one position.
#[derive(Debug, Clone, PartialEq)]
pub struct Share {
    pub quantity: f64,
    average: Option<f64>,
    realized: f64,
    /// Whether every fill that closed a part had a price, and that part a
    /// cost.
    priced: bool,
    /// When the book took in the last fill of it that it saw.
    booked_at: String,
    in_order: bool,
    pub traded_today: bool,
    /// Whether a fill is in it that the book does not have.
    pub recovered: bool,
}

impl Default for Share {
    fn default() -> Self {
        Self {
            quantity: 0.0,
            average: Some(0.0),
            realized: 0.0,
            priced: true,
            booked_at: String::new(),
            in_order: true,
            traded_today: false,
            recovered: false,
        }
    }
}

/// The shares in the order they were found, which is the order they are
/// shown in.
pub type Shares = IndexMap<Holder, Share>;

impl Share {
    /// Take in one of the book's legs. A contract has a second where one
    /// names no owner.
    pub fn add(&mut self, leg: &StrategyLeg) {
        if leg.quantity != 0.0 {
            self.trade(leg.quantity, known_price(leg.average_price));
        }
        self.realized += leg.today_realized_pnl;
        if leg.updated_at > self.booked_at {
            self.booked_at.clone_from(&leg.updated_at);
        }
        self.traded_today |= leg.traded_today;
    }

    /// Net `signed` more in. One unknown price leaves the whole share's P&L
    /// unknown.
    fn trade(&mut self, signed: f64, price: Option<f64>) {
        let closes = self.quantity * signed < 0.0;
        let (quantity, average, realized) = net_fill(
            self.quantity,
            self.average.unwrap_or(0.0),
            signed,
            price.unwrap_or(0.0),
        );
        self.quantity = quantity;
        if price.is_none() || self.average.is_none() {
            self.average = None;
            self.priced = self.priced && !closes;
            return;
        }
        self.average = Some(average);
        self.realized += realized;
    }

    /// Net in a fill the book never saw, of an order placed at `placed_at`.
    ///
    /// It may have come before the ones booked since. That changes the
    /// average price and what was realized, unless each of them only added to
    /// the position.
    fn recover(&mut self, signed: f64, price: Option<f64>, placed_at: &str, only_added: bool) {
        let adds = only_added && self.quantity * signed >= 0.0 && self.realized == 0.0;
        if placed_at > self.booked_at.as_str() {
            self.in_order = self.known();
        } else if !adds {
            self.in_order = false;
        }
        self.traded_today = true;
        self.recovered = true;
        self.trade(signed, price);
    }

    /// Whether the figures are right. With nothing held, they are the same in
    /// any order.
    ///
    /// A flat share without an average may be the day's part of shares still
    /// held.
    fn known(&self) -> bool {
        self.in_order || (self.quantity == 0.0 && self.average.is_some())
    }

    pub fn average_price(&self) -> Option<f64> {
        self.average.filter(|_| self.known())
    }

    pub fn today_realized(&self) -> Option<f64> {
        (self.known() && self.priced).then_some(self.realized)
    }
}

/// A price, or `None` for the 0 of one that is not known.
fn known_price(price: f64) -> Option<f64> {
    (price != 0.0).then_some(price)
}

/// What an order in the order book has filled.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Fill {
    signed: f64,
    price: Option<f64>,
    complete: bool,
}

/// `None` when the book does not say.
fn fill_of(row: &ExactRow<Order>) -> Option<Fill> {
    let order = &row.row;
    let status = order.status.trim().to_ascii_lowercase();
    let complete = status == "complete";
    let reported = match row.filled {
        Some(filled) => filled.to_f64().unwrap_or(0.0),
        None => f64::from(order.filled_quantity),
    };
    let filled = if reported == 0.0 && complete {
        row.quantity.to_f64().unwrap_or(0.0)
    } else {
        reported
    }
    .abs();
    if filled != 0.0 {
        let side = match order.side.trim().to_ascii_uppercase().as_str() {
            "BUY" => 1.0,
            "SELL" => -1.0,
            _ => return None,
        };
        return Some(Fill {
            signed: side * filled,
            price: known_price(order.average_price.abs()),
            complete,
        });
    }
    // An order in one of these holds nothing beyond what it has filled.
    let holds_nothing = ["open", "trigger pending", "rejected", "cancelled"];
    holds_nothing.contains(&status.as_str()).then_some(Fill {
        signed: 0.0,
        price: None,
        complete: false,
    })
}

/// An order the strategy book saw no fill for, and what the order book says
/// it filled (`None` when it says nothing).
type Settled<'a> = (&'a UnfilledOrder, Option<Fill>);

/// The orders without a fill, with what the broker's order book says of them.
///
/// An order that rested when a Close was pressed may have filled before the
/// Close did, and been closed with the rest, or after it, and be open. The
/// order book does not say which. If the broker's position is what is left
/// when all of them were closed, they were; if not, they are not confirmed.
pub struct Settlement<'a> {
    fills: Vec<Settled<'a>>,
    /// The contracts that every order of the day only bought, or only sold.
    one_way: HashSet<PositionKey>,
    /// The contracts in which an order was placed before a Close that filled,
    /// with where in `fills` the last such Close is.
    doubtful: HashMap<PositionKey, usize>,
}

impl<'a> Settlement<'a> {
    pub fn new(orders: &'a [UnfilledOrder], rows: &[ExactRow<Order>]) -> Self {
        let by_id: HashMap<&str, &ExactRow<Order>> = rows
            .iter()
            .map(|row| (row.row.order_id.as_str(), row))
            .collect();
        let fills: Vec<Settled> = orders
            .iter()
            .map(|order| {
                let row = by_id
                    .get(order.orderid.as_str())
                    .filter(|_| order.placed_today);
                (order, row.and_then(|row| fill_of(row)))
            })
            .collect();
        Self {
            doubtful: beside_a_close(&fills),
            one_way: traded_one_way(by_id.into_values()),
            fills,
        }
    }

    /// Whether the broker's positions decide what happened to an order.
    pub fn needs_positions(&self) -> bool {
        !self.doubtful.is_empty()
    }

    /// Net the fills into `shares`.
    ///
    /// Answers who sent the orders the order book says nothing about.
    pub fn settle(
        mut self,
        shares: &mut Shares,
        positions: Option<&HashMap<PositionKey, f64>>,
    ) -> Vec<Holder> {
        if let (true, Some(positions)) = (self.needs_positions(), positions) {
            let mut all_closed = shares.clone();
            self.replay(&mut all_closed, &HashMap::new());
            let mut left: HashMap<PositionKey, f64> = HashMap::new();
            for (holder, share) in &all_closed {
                *left.entry(holder.position()).or_insert(0.0) += share.quantity;
            }
            self.doubtful.retain(|key, _| {
                let held = positions.get(key).copied().unwrap_or(0.0);
                without_speck(held - left.get(key).copied().unwrap_or(0.0)) != 0.0
            });
        }
        self.replay(shares, &self.doubtful)
    }

    /// Net the fills into `shares` in the order they were placed. What was
    /// placed before the Close that `doubtful` names is left out of them.
    fn replay(&self, shares: &mut Shares, doubtful: &HashMap<PositionKey, usize>) -> Vec<Holder> {
        let mut unconfirmed: IndexSet<Holder> = IndexSet::new();
        // What the book does not know of, earlier Closes included.
        let mut traded: HashMap<Holder, f64> = HashMap::new();
        for (place, (order, fill)) in self.fills.iter().enumerate() {
            let holder = Holder::of_order(order);
            let position = holder.position();
            if order.closes_position {
                let Some(fill) = fill else { continue };
                if fill.signed != 0.0 {
                    close(shares, order, fill, &mut traded);
                }
                if fill.complete && !doubtful.contains_key(&position) {
                    unconfirmed.retain(|other| other.position() != position);
                }
                continue;
            }
            let before_a_close = doubtful.get(&position).is_some_and(|close| place < *close);
            match fill {
                Some(fill) if fill.signed == 0.0 => {}
                Some(fill) if !before_a_close => {
                    let one_way = self.one_way.contains(&position);
                    let share = shares.entry(holder.clone()).or_default();
                    share.recover(fill.signed, fill.price, &order.placed_at, one_way);
                    *traded.entry(holder).or_insert(0.0) += fill.signed;
                }
                _ => {
                    unconfirmed.insert(holder);
                }
            }
        }
        unconfirmed.into_iter().collect()
    }
}

fn traded_one_way<'a>(rows: impl Iterator<Item = &'a ExactRow<Order>>) -> HashSet<PositionKey> {
    // 0 is an order whose side is not known.
    let mut sides: HashMap<PositionKey, HashSet<i8>> = HashMap::new();
    for row in rows {
        let side = match fill_of(row) {
            Some(fill) if fill.signed == 0.0 => continue,
            Some(fill) if fill.signed < 0.0 => -1,
            Some(_) => 1,
            None => 0,
        };
        let o = &row.row;
        let position = position_contract(&o.symbol, &o.exchange, &o.product, RunMode::Live);
        sides.entry(position).or_default().insert(side);
    }
    sides.retain(|_, found| found.len() == 1);
    sides.into_keys().collect()
}

fn beside_a_close(fills: &[Settled]) -> HashMap<PositionKey, usize> {
    let mut placed: HashSet<PositionKey> = HashSet::new();
    let mut found = HashMap::new();
    for (place, (order, fill)) in fills.iter().enumerate() {
        let position = Holder::of_order(order).position();
        let filled = fill.is_some_and(|fill| fill.signed != 0.0);
        if order.closes_position {
            if filled && placed.contains(&position) {
                found.insert(position, place);
            }
        } else if order.placed_today && (fill.is_none() || filled) {
            placed.insert(position);
        }
    }
    found
}

/// End what a Close closed: what the book held then, and what was `traded`
/// before it.
///
/// A price is taken only for as much as the Close filled. A part of one is
/// taken only from a strategy that had the position alone, as the book does.
fn close(
    shares: &mut Shares,
    order: &UnfilledOrder,
    fill: &Fill,
    traded: &mut HashMap<Holder, f64>,
) {
    let position = Holder::of_order(order).position();
    let (filled, price) = new_part(
        order.booked_quantity,
        order.booked_notional,
        fill.signed.abs(),
        fill.price.unwrap_or(0.0),
    );
    // Each holder with what the book recorded and with what it had when the
    // Close was pressed.
    let pressed: Vec<(Holder, f64, f64)> = shares
        .keys()
        .filter(|holder| holder.position() == position)
        .map(|holder| {
            let of = (holder.strategy.clone(), holder.product.clone());
            let recorded = order.to_end.get(&of).copied().unwrap_or(0.0);
            let since = traded.get(holder).copied().unwrap_or(0.0);
            (holder.clone(), recorded, without_speck(recorded + since))
        })
        .collect();
    if !fill.complete && strategies_in(&pressed, order).len() != 1 {
        return;
    }
    let mut unspent = filled;
    let mut ending = Vec::with_capacity(pressed.len());
    for (holder, recorded, part) in pressed {
        let mut ended = within(part, shares.get(&holder).map_or(0.0, |s| s.quantity));
        let known = if fill.complete {
            within(recorded, ended)
        } else {
            ended = within(-unspent.copysign(fill.signed), ended);
            unspent = without_speck(unspent - ended.abs());
            ended
        };
        *traded.entry(holder.clone()).or_insert(0.0) -= ended;
        ending.push((holder, known, without_speck(ended - known)));
    }
    let booked = total(ending.iter().map(|(_, known, _)| *known)).abs();
    let everything = total(ending.iter().map(|(_, known, rest)| known + rest)).abs();
    for (holder, known, rest) in ending {
        let Some(share) = shares.get_mut(&holder) else {
            continue;
        };
        for (ended, whole) in [(known, booked.min(everything)), (rest, everything)] {
            if ended != 0.0 {
                let covered = without_speck(whole - filled) <= 0.0;
                let price = known_price(price).filter(|_| covered);
                share.recover(-ended, price, &order.placed_at, false);
            }
        }
    }
}

/// The strategies that had a part of the position when the Close was
/// pressed.
fn strategies_in<'a>(
    pressed: &'a [(Holder, f64, f64)],
    order: &'a UnfilledOrder,
) -> HashSet<&'a str> {
    let known = pressed.iter().filter(|(_, _, part)| *part != 0.0);
    let unknown = order.to_end.iter().filter(|(_, part)| **part == 0.0);
    known
        .map(|(holder, _, _)| holder.strategy.as_str())
        .chain(unknown.map(|((strategy, _), _)| strategy.as_str()))
        .collect()
}

/// As much of `wanted` as is held on the same side.
fn within(wanted: f64, held: f64) -> f64 {
    if wanted * held > 0.0 {
        nearer_to_zero(wanted, held)
    } else {
        0.0
    }
}
