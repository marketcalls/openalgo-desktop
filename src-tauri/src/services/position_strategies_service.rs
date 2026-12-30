//! Which strategy holds what, for the Positions page (web
//! `services/position_strategies_service.py`).
//!
//! The broker reports one net position per contract and names no strategy.
//! The strategy book knows what each strategy bought and sold through
//! OpenAlgo, and this module turns it into an answer a page can put beside
//! the broker's positions.
//!
//! It reads only. Where the broker sends no order updates the book sees no
//! fills, so the day's orders are settled against the order book for the
//! answer alone ([`settle`]): the book itself is fed by order events and
//! nothing else, or a fill could be counted twice. [`pages`] tells what
//! OpenAlgo's own pages hold, and [`strategy_names`] what each holder is
//! called.
//!
//! [`strategy_names`]: super::strategy_names

mod pages;
mod settle;

#[cfg(test)]
mod tests;

use crate::error::Result;
use crate::services::core::{broker_handle, Reply};
use crate::services::feed_state;
use crate::services::strategy_names::{
    saved_names, Holder, Names, PositionKey, SavedNames, PAGE_NAMES,
};
use crate::state::AppState;
use crate::strategy::book::{position_contract, FilledOrder, OpenBook, StrategyLeg, UnfilledOrder};
use crate::strategy::RunMode;
use indexmap::IndexSet;
use pages::{symbols_of_pages, Pages};
use rust_decimal::prelude::ToPrimitive;
use serde::Serialize;
use serde_json::json;
use settle::{Settlement, Share, Shares};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// One strategy's part of one contract's position.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PositionLeg {
    pub symbol: String,
    pub exchange: String,
    pub product: String,
    pub strategy: String,
    pub name: String,
    /// `true` is a page of OpenAlgo's, which `name` names, and not a
    /// strategy.
    pub manual: bool,
    pub quantity: f64,
    /// What a page has when the newest orders of all pages count first,
    /// because a trader sells from one page what another bought. For a
    /// strategy it is its `quantity`.
    pub newest: f64,
    /// `None` says that OpenAlgo does not know what was paid, so no P&L can
    /// be worked out from it.
    pub average_price: Option<f64>,
    /// `None` too when it is not known which fill came first.
    pub today_realized_pnl: Option<f64>,
    /// Nobody else ever had a part of what the position carries, so the
    /// broker's figures for it are the strategy's, or the pages', which count
    /// as one.
    pub alone: bool,
    /// On a page: the book's figures for the pages are right whatever the
    /// broker's are.
    pub own_figures: bool,
    /// `false` is an order whose fill was not seen, or delivery shares that
    /// OpenAlgo cannot tell from the holdings: it may hold something or
    /// nothing.
    pub confirmed: bool,
}

/// A leg from before Live and Sandbox were counted apart.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UndecidedLeg {
    pub strategy: String,
    pub name: String,
    pub symbol: String,
    pub exchange: String,
    pub product: String,
    pub quantity: f64,
}

/// What the strategies hold in one mode.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct StrategyPositions {
    pub legs: Vec<PositionLeg>,
    pub undecided: Vec<UndecidedLeg>,
}

/// `GET /positions/strategies`.
pub async fn position_strategies(ctx: &Arc<AppState>, mode: RunMode) -> Reply {
    match strategy_positions(ctx, mode).await {
        Ok(held) => Reply::ok(json!({
            "status": "success",
            "mode": mode.as_str(),
            "legs": held.legs,
            "undecided": held.undecided,
        })),
        Err(e) => {
            tracing::error!("Could not read which strategy holds each position: {}", e);
            Reply::error(
                503,
                "OpenAlgo could not read which strategy holds each position. The positions \
                 themselves are not affected. Try again in a moment.",
            )
        }
    }
}

/// `POST /positions/strategies/undecided`.
pub async fn settle_undecided(ctx: &Arc<AppState>, strategy: &str, mode: RunMode) -> Reply {
    let strategy = strategy.to_string();
    let settled = ctx.blocking(move |ctx| ctx.strategy.book.settle_undecided(&strategy, mode));
    match settled.await {
        Ok(settled) => Reply::ok(json!({"status": "success", "settled": settled})),
        Err(e) => {
            tracing::error!("Could not settle a strategy's undecided positions: {}", e);
            Reply::error(
                503,
                "OpenAlgo could not save your answer. Nothing was changed. Try again in a moment.",
            )
        }
    }
}

/// What each strategy holds in one mode, by contract.
///
/// It adds up to the position book, so delivery shares count on the day that
/// traded them. From the next one on they are holdings.
///
/// Fails when the book cannot be read: an empty answer would say that no
/// position came from OpenAlgo.
async fn strategy_positions(ctx: &Arc<AppState>, mode: RunMode) -> Result<StrategyPositions> {
    let read = ctx.blocking(move |ctx| {
        let book = ctx.strategy.book.open_book(mode)?;
        let names = saved_names(ctx, strategies_in(&book))?;
        let symbols = symbols_of_pages(&book);
        let orders = if symbols.is_empty() {
            Vec::new()
        } else {
            let pages = PAGE_NAMES.map(|(tag, _)| tag);
            ctx.strategy.book.filled_orders(mode, &pages, &symbols)?
        };
        Ok((book, names, orders))
    });
    let (book, names, filled) = read.await?;

    let mut shares = shares_of(&book);
    let mut unconfirmed: IndexSet<Holder> = book.unknown_legs.iter().map(Holder::of_leg).collect();
    let orders = &book.unfilled_orders;
    if mode == RunMode::Live && !orders.is_empty() && !feed_is_up(ctx) {
        unconfirmed.extend(settle_by_order_book(ctx, &mut shares, orders).await);
    }
    let held = Held {
        mode,
        book: &book,
        shares,
        unconfirmed,
        filled: &filled,
    };
    Ok(held.answer(&names))
}

/// Everyone the book names.
fn strategies_in(book: &OpenBook) -> impl Iterator<Item = &str> {
    let legs = [
        &book.legs,
        &book.closed_legs,
        &book.unknown_legs,
        &book.undecided_legs,
    ];
    let holding = legs.into_iter().flatten().map(|leg| leg.strategy.as_str());
    let orders = book.unfilled_orders.iter();
    holding.chain(orders.map(|order| order.strategy.as_str()))
}

fn shares_of(book: &OpenBook) -> Shares {
    let mut shares = Shares::new();
    for leg in &book.legs {
        shares.entry(Holder::of_leg(leg)).or_default().add(leg);
    }
    shares
}

/// Whether the broker is telling the book about fills now. Where that is not
/// known, the order book is asked.
fn feed_is_up(ctx: &AppState) -> bool {
    feed_state::order_updates(ctx)["connected"] == true
}

/// Who holds what, once the orders the book saw no fill for are settled.
struct Held<'a> {
    mode: RunMode,
    book: &'a OpenBook,
    shares: Shares,
    unconfirmed: IndexSet<Holder>,
    /// The orders of the pages and the closes, newest first.
    filled: &'a [FilledOrder],
}

impl Held<'_> {
    fn answer(mut self, saved: &SavedNames) -> StrategyPositions {
        // An order without a product, which the sandbox's Close left in books
        // before it was recognised as a close, belongs to no position.
        let undecided = self.book.undecided_legs.iter();
        let undecided: Vec<&StrategyLeg> =
            undecided.filter(|leg| !leg.product.is_empty()).collect();
        let others = undecided.iter().copied().chain(&self.book.closed_legs);
        let others: Vec<Holder> = others.map(Holder::of_leg).collect();
        let holding = self.shares.keys().chain(&others);
        let names = Names::of(holding.clone().chain(&self.unconfirmed), saved, self.mode);
        let alone = held_alone(holding, &names, self.mode);
        let pages = Pages::of(
            self.book,
            &mut self.shares,
            &self.unconfirmed,
            self.filled,
            self.mode,
        );
        let leg = |holder: &Holder, share: Option<&Share>| {
            let contract = holder.contract(self.mode);
            let quantity = share.map_or(0.0, |share| share.quantity);
            let is_page = holder.is_page();
            PositionLeg {
                symbol: holder.symbol.clone(),
                exchange: holder.exchange.clone(),
                product: holder.product.clone(),
                strategy: holder.strategy.clone(),
                name: names.get(&holder.strategy),
                manual: is_page,
                quantity,
                newest: if is_page {
                    pages.newest(holder)
                } else {
                    quantity
                },
                average_price: share.and_then(Share::average_price),
                today_realized_pnl: share.map_or(Some(0.0), Share::today_realized),
                alone: alone.contains(&contract),
                own_figures: is_page && pages.have_own_figures(&contract),
                confirmed: share.is_some(),
            }
        };
        let in_a_position = self.shares.iter();
        let confirmed = in_a_position
            .filter(|(holder, _)| !holder.product.is_empty())
            .map(|(holder, share)| leg(holder, Some(share)));
        let unconfirmed = self.unconfirmed.iter().map(|holder| leg(holder, None));
        StrategyPositions {
            legs: confirmed.chain(unconfirmed).collect(),
            undecided: undecided
                .into_iter()
                .map(|leg| undecided_leg(leg, &names))
                .collect(),
        }
    }
}

/// The contracts that one strategy ever had a part of, or the pages, which
/// count as one.
fn held_alone<'a>(
    holders: impl Iterator<Item = &'a Holder>,
    names: &Names,
    mode: RunMode,
) -> HashSet<PositionKey> {
    let mut owners: HashMap<PositionKey, HashSet<Option<String>>> = HashMap::new();
    for holder in holders {
        let owner = (!holder.is_page()).then(|| names.get(&holder.strategy));
        let found = owners.entry(holder.contract(mode)).or_default();
        found.insert(owner);
    }
    owners.retain(|_, found| found.len() == 1);
    owners.into_keys().collect()
}

fn undecided_leg(leg: &StrategyLeg, names: &Names) -> UndecidedLeg {
    UndecidedLeg {
        strategy: leg.strategy.clone(),
        name: names.get(&leg.strategy),
        symbol: leg.symbol.clone(),
        exchange: leg.exchange.clone(),
        product: leg.product.clone(),
        quantity: leg.quantity,
    }
}

/// Net into `shares` what the order book says of the orders the book saw no
/// fill for, and answer the strategies whose orders are not confirmed.
async fn settle_by_order_book(
    ctx: &AppState,
    shares: &mut Shares,
    orders: &[UnfilledOrder],
) -> Vec<Holder> {
    let Ok(h) = broker_handle(ctx) else {
        return Settlement::new(orders, &[]).settle(shares, None);
    };
    let rows = if orders.iter().any(|order| order.placed_today) {
        let rows = h.broker.get_order_book_exact(&h.auth).await;
        rows.unwrap_or_else(|e| {
            tracing::warn!(
                "Strategy positions: no order book to settle by: {}",
                e.code()
            );
            Vec::new()
        })
    } else {
        Vec::new()
    };
    let settlement = Settlement::new(orders, &rows);
    if !settlement.needs_positions() {
        return settlement.settle(shares, None);
    }
    let rows = match h.broker.get_positions_exact(&h.auth).await {
        Ok(rows) => rows,
        Err(e) => {
            tracing::warn!("Strategy positions: no positions to check by: {}", e.code());
            return settlement.settle(shares, None);
        }
    };
    let mut positions: HashMap<PositionKey, f64> = HashMap::new();
    for held in &rows {
        let p = &held.row;
        let key = position_contract(&p.symbol, &p.exchange, &p.product, RunMode::Live);
        *positions.entry(key).or_insert(0.0) += held.quantity.to_f64().unwrap_or(0.0);
    }
    settlement.settle(shares, Some(&positions))
}
