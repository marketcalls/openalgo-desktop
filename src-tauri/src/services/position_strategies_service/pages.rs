//! What OpenAlgo's own pages hold (web
//! `services/position_strategies_service.py`). Arithmetic, without I/O.
//!
//! The pages count as one holder beside the strategies, because a trader
//! sells from one page what another bought. The book has a part for each of
//! them. This tells which pages the rest is from, and when the book's
//! figures for the pages are right.

use super::settle::{Holder, PositionKey, Shares};
use crate::strategy::book::{total, without_speck, FilledOrder, OpenBook, NO_STRATEGY};
use crate::strategy::RunMode;
use indexmap::{IndexMap, IndexSet};
use std::collections::{HashMap, HashSet};

/// The page of OpenAlgo behind each name its own pages give an order, as a
/// person reads it. Any other name is a strategy's. A page that places orders
/// under a new name adds it here. An order sent without a strategy's name is
/// OpenAlgo's.
pub const PAGE_NAMES: [(&str, &str); 9] = [
    ("calendar_arbitrage", "Calendar Arbitrage"),
    ("chart-trading", "Charts"),
    ("GTT", "GTT"),
    ("GTT Modify", "GTT"),
    ("Holdings", "Holdings"),
    ("OptionChain", "Option Chain"),
    ("Scalping", "Scalping"),
    ("UI Exit Position", "Positions"),
    (NO_STRATEGY, "OpenAlgo"),
];

/// The page an order's name stands for, or `None` for a strategy's.
pub fn page_name(strategy: &str) -> Option<&'static str> {
    let page = PAGE_NAMES.iter().find(|(tag, _)| *tag == strategy);
    page.map(|(_, name)| *name)
}

/// The contracts a page has a part of in the book, by symbol.
pub fn symbols_of_pages(book: &OpenBook) -> Vec<&str> {
    let legs = book.legs.iter();
    let symbols: HashSet<&str> = legs
        .filter(|leg| page_name(&leg.strategy).is_some())
        .map(|leg| leg.symbol.as_str())
        .collect();
    symbols.into_iter().collect()
}

/// The pages' parts, by contract.
type Parts = IndexMap<Holder, f64>;

/// What there is to know of the pages in one mode.
pub struct Pages {
    /// The contracts where the book knows what the pages paid and what they
    /// made today.
    own_figures: HashSet<PositionKey>,
    /// What each page has when the newest orders of all of them count first.
    newest: HashMap<Holder, f64>,
}

impl Pages {
    /// `orders` are the pages' and the closes, newest first.
    ///
    /// Takes the parts of pages that cancelled out before today out of
    /// `shares`, and adds a page whose own part is closed when what is held
    /// is from its orders.
    pub fn of(
        book: &OpenBook,
        shares: &mut Shares,
        unconfirmed: &IndexSet<Holder>,
        orders: &[FilledOrder],
        mode: RunMode,
    ) -> Self {
        Self {
            own_figures: known(book, shares, unconfirmed, mode),
            newest: newest(shares, orders, mode),
        }
    }

    pub fn newest(&self, holder: &Holder) -> f64 {
        self.newest.get(holder).copied().unwrap_or(0.0)
    }

    pub fn have_own_figures(&self, contract: &PositionKey) -> bool {
        self.own_figures.contains(contract)
    }
}

/// The contracts where the book knows what the pages paid and what they made
/// today.
///
/// When one page sells what another bought, the book has a part of both until
/// each has traded back, and in them the profit of that day. So it knows if
/// only one page ever had a part, or if none had one before today.
fn known(
    book: &OpenBook,
    shares: &Shares,
    unconfirmed: &IndexSet<Holder>,
    mode: RunMode,
) -> HashSet<PositionKey> {
    let booked = book.legs.iter().chain(&book.closed_legs);
    let booked: Vec<Holder> = booked.map(Holder::of_leg).collect();
    let recovered = shares.keys().filter(|holder| !booked.contains(holder));
    let mut pages: HashMap<PositionKey, Vec<&Holder>> = HashMap::new();
    for holder in booked.iter().chain(recovered) {
        if holder.is_page() {
            pages.entry(holder.contract(mode)).or_default().push(holder);
        }
    }
    let overnight: HashSet<PositionKey> = book
        .legs
        .iter()
        .filter(|leg| page_name(&leg.strategy).is_some() && !leg.flat_overnight)
        .map(|leg| Holder::of_leg(leg).contract(mode))
        .collect();
    let undecided = book.undecided_legs.iter().map(Holder::of_leg);
    let not_known: HashSet<PositionKey> = undecided
        .chain(unconfirmed.iter().cloned())
        .filter(Holder::is_page)
        .map(|holder| holder.contract(mode))
        .collect();
    let is_known = |contract: &PositionKey, holders: &[&Holder]| {
        let of_one_page = matches!(holders, [only] if only.is_carried());
        !not_known.contains(contract) && (of_one_page || !overnight.contains(contract))
    };
    pages
        .into_iter()
        .filter(|(contract, holders)| is_known(contract, holders))
        .map(|(contract, _)| contract)
        .collect()
}

/// What each page has in the book of the contracts that the pages together
/// hold something of.
///
/// The parts of pages that cancelled out before today are taken out of
/// `shares`: that position is closed, and what it made is not in today's
/// position book.
fn open_parts(shares: &mut Shares, mode: RunMode) -> IndexMap<PositionKey, Parts> {
    let mut pages: IndexMap<PositionKey, Parts> = IndexMap::new();
    for (holder, share) in shares.iter().filter(|(holder, _)| holder.is_page()) {
        let parts = pages.entry(holder.contract(mode)).or_default();
        parts.insert(holder.clone(), share.quantity);
    }
    pages.retain(|_, parts| {
        if without_speck(total(parts.values().copied())) != 0.0 {
            return true;
        }
        if !parts.keys().any(|holder| shares[holder].traded_today) {
            shares.retain(|holder, _| !parts.contains_key(holder));
        }
        false
    });
    pages
}

/// What each page has of the pages' part of a contract, by their newest
/// orders.
///
/// Where the orders do not say, a page that holds something on the side of
/// the whole has that.
fn newest(shares: &mut Shares, orders: &[FilledOrder], mode: RunMode) -> HashMap<Holder, f64> {
    let mut by_contract: HashMap<PositionKey, Vec<(Holder, &FilledOrder)>> = HashMap::new();
    for order in orders {
        let holder = Holder::of_filled(order);
        let own = by_contract.entry(holder.contract(mode)).or_default();
        own.push((holder, order));
    }
    let mut newest = HashMap::new();
    for (contract, parts) in open_parts(shares, mode) {
        // A fill that the book does not have is in none of its orders.
        let complete = !parts.keys().any(|holder| shares[holder].recovered);
        let orders = by_contract.get(&contract).map_or(&[][..], Vec::as_slice);
        let found = complete.then(|| by_newest_orders(&parts, orders)).flatten();
        let found = found.unwrap_or_else(|| {
            let net = total(parts.values().copied());
            let on_its_side = parts.into_iter().filter(|(_, part)| part * net > 0.0);
            on_its_side.collect()
        });
        for (holder, part) in found {
            shares.entry(holder.clone()).or_default();
            newest.insert(holder, part);
        }
    }
    newest
}

/// Orders of one page that opened what it holds, or that do not say which of
/// them did: from the newest of them to the oldest, by their place.
struct Run {
    first: usize,
    last: usize,
    holder: Holder,
    /// What they added to the side of the whole.
    added: f64,
}

/// Whose orders what the pages hold together is from, when the newest count
/// first.
///
/// The book does not record which way an order went, only what a page's
/// orders come to. So the orders of a page that went one way are taken one by
/// one. Of a page that both bought and sold it is only known how much it
/// bought in all, somewhere between its first order and its last.
///
/// `orders` are the pages' in the contract, newest first; a close ended all
/// before it. Answers the parts, which add up to the whole and are all on its
/// side, or `None` when the orders do not say.
pub(super) fn by_newest_orders(parts: &Parts, orders: &[(Holder, &FilledOrder)]) -> Option<Parts> {
    let net = without_speck(total(parts.values().copied()));
    let side = 1.0_f64.copysign(net);
    let mut left = net.abs();
    let mut found = Parts::new();
    for span in spans(runs(parts, orders, side)) {
        if left == 0.0 {
            break;
        }
        // Orders of several pages that overlap do not say which is newer.
        let added = total(span.values().copied());
        if span.len() > 1 && without_speck(added - left) > 0.0 {
            return None;
        }
        for (holder, added) in span {
            let taken = added.min(left);
            *found.entry(holder).or_insert(0.0) += taken * side;
            left = without_speck(left - taken);
        }
    }
    (left == 0.0).then_some(found)
}

/// The runs of orders that added to the side of the whole.
fn runs(parts: &Parts, orders: &[(Holder, &FilledOrder)], side: f64) -> Vec<Run> {
    let mut placed: IndexMap<&Holder, Vec<(usize, f64)>> =
        parts.keys().map(|holder| (holder, Vec::new())).collect();
    let since_a_close = orders
        .iter()
        .take_while(|(_, order)| !order.closes_position);
    for (place, (holder, order)) in since_a_close.enumerate() {
        placed
            .entry(holder)
            .or_default()
            .push((place, order.quantity));
    }
    let mut runs = Vec::new();
    for (holder, own) in placed {
        let part = parts.get(holder).copied().unwrap_or(0.0) * side;
        let traded = total(own.iter().map(|(_, quantity)| *quantity));
        let (added, taken) = ((traded + part) / 2.0, (traded - part) / 2.0);
        let least = own.iter().map(|(_, q)| *q).fold(f64::INFINITY, f64::min);
        let mut run = |first, last, added| {
            runs.push(Run {
                first,
                last,
                holder: holder.clone(),
                added,
            });
        };
        if without_speck(taken) == 0.0 {
            for (place, quantity) in own {
                run(place, place, quantity);
            }
            continue;
        }
        if without_speck(added) == 0.0 {
            continue;
        }
        let first = own.first().map_or(orders.len(), |(place, _)| *place);
        let last = own.last().map_or(orders.len(), |(place, _)| *place);
        if without_speck(added.min(taken).min(least) - least) != 0.0 {
            // More than is recorded went into it, so any part of the whole
            // may be its own.
            run(first, orders.len(), f64::INFINITY);
        } else {
            run(first, last, added);
        }
    }
    runs
}

/// The runs, newest first, with those that overlap taken together.
fn spans(mut runs: Vec<Run>) -> Vec<Parts> {
    runs.sort_by_key(|run| run.first);
    let mut spans: Vec<(usize, Parts)> = Vec::new();
    for run in runs {
        match spans.last_mut() {
            Some((end, together)) if run.first <= *end => {
                *end = run.last.max(*end);
                *together.entry(run.holder).or_insert(0.0) += run.added;
            }
            _ => spans.push((run.last, Parts::from([(run.holder, run.added)]))),
        }
    }
    spans.into_iter().map(|(_, together)| together).collect()
}
