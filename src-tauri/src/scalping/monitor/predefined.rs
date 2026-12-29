//! The predefined stop-loss and target of an order from the page. The page
//! sends the levels with the order and has no more to do with them: they stay
//! on the order in the leg's record, also across a restart, until it is
//! decided what becomes of them, by one rule ([`verdict`]).
//!
//! A stop is set only for a side that is proven to be held: from a flat
//! position as soon as the order is accepted, else once the order book shows
//! the order filled or the position book shows the position on its side. An
//! order that only takes from the position, or that filled nothing, sets
//! nothing and removes nothing. Until then the stop that is there stays. When
//! nothing proves it in time the trader is told, once.
//!
//! What is set already stays beside an order's levels only when the order adds
//! to the position it is for. From flat, or from the other side, the row is
//! written new: a level of an earlier position never counts for the next one.
//!
//! The latest order on the side that is held has its stop in force. While any
//! order of the record is open the position can still turn, and back again, so
//! the levels of all of them are kept until the last one has ended.

use super::exits::{protected_side, Cleared};
use super::guard::{Guard, NO_STOP_ABOVE};
use super::rest::Rest;
use super::telling::{notice, order_words, subject, Alert};
use super::{
    update_payload, writes, ChildState, ExitAttempt, ExitChild, Gen, Inner, LegExit, LegPosition,
    RiskMonitor, SentBy, SL_UPDATE_EVENT,
};
use crate::scalping::store::{ExitLeg, SlState, SlUpsert, MODE_LIVE};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// How long the proof may take before the trader is told.
const PROOF_MS: i64 = 10_000;
/// Longest wait for a price.
const PRICE_WAIT: Duration = Duration::from_secs(1);

/// A distance from the price, in points or in percent of it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Distance {
    pub value: f64,
    #[serde(default)]
    pub percent: bool,
}

impl Distance {
    fn points(self, price: f64) -> f64 {
        if self.percent {
            price * self.value / 100.0
        } else {
            self.value
        }
    }

    /// Why a `level` this far below `price` on `exchange` is no price; none when
    /// it is one.
    fn too_far(self, level: &str, price: f64, exchange: &str) -> Option<String> {
        let most = if self.percent { 100.0 } else { price };
        if self.value < most {
            return None;
        }
        let unit = if self.percent {
            "%"
        } else if self.value == 1.0 {
            " point"
        } else {
            " points"
        };
        Some(format!(
            "a {} {}{} below the price of {} is not above 0",
            level,
            self.value,
            unit,
            on_the_row(price, exchange)
        ))
    }
}

/// A price as the row of its position shows it: with four decimals on a currency
/// contract, else with two.
fn on_the_row(price: f64, exchange: &str) -> String {
    let (decimals, halves) = match exchange {
        "CDS" | "BCD" => (4, 32.0),
        _ => (2, 8.0),
    };
    // The page rounds a half up, Rust to the even digit. Only an eighth, or a
    // 32nd at four decimals, is exactly a half.
    let is_half = price * halves % 2.0 == 1.0;
    let price = if is_half { price.next_up() } else { price };
    format!("{:.*}", decimals, price)
}

/// The predefined levels an order came with.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Levels {
    pub sl: Option<Distance>,
    pub target: Option<Distance>,
    /// The price they are measured from; none until the server has one.
    pub price: Option<f64>,
    /// The stop the leg had when the order was written: one the trader has
    /// saved since is newer than these levels.
    #[serde(default)]
    pub(super) seen: Option<(i64, i64)>,
    /// Decided once: they were set, or those of a later order were. They have
    /// a say again only when the position turns back to this order's side.
    #[serde(default)]
    pub(super) decided: bool,
}

impl Levels {
    pub fn new(sl: Option<Distance>, target: Option<Distance>, price: Option<f64>) -> Self {
        Self {
            sl,
            target,
            price,
            seen: None,
            decided: false,
        }
    }

    /// What they are, with the verb, and the word for them in the next
    /// sentence.
    pub(super) fn words(&self) -> (&'static str, &'static str) {
        match Guard::with(self.sl.is_some(), self.target.is_some()) {
            Some(Guard::Target) => ("predefined target is", "it"),
            Some(Guard::Both) => ("predefined stop-loss and target are", "them"),
            Some(Guard::Stop) | None => ("predefined stop-loss is", "it"),
        }
    }
}

/// What becomes of the levels of one order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    /// The position is on the order's side: its stop is set.
    Set,
    /// It opened nothing of its own.
    Nothing,
    /// Not known yet.
    Wait,
}

/// The rule: what the record `a`, and the position book when it was read
/// (`pos`), prove about the order at `i` at `now`.
fn verdict(a: &ExitAttempt, i: usize, pos: Option<LegPosition>, now: DateTime<Utc>) -> Verdict {
    let Some(order) = a.children.get(i) else {
        return Verdict::Nothing;
    };
    if order.state == ChildState::Dead && order.filled == 0 {
        return Verdict::Nothing;
    }
    if order.state == ChildState::Unconfirmed {
        return Verdict::Wait;
    }
    let side = order.signed(1);
    let held = pos.and_then(LegPosition::shown);
    let shown = held.is_some_and(|n| n * side > 0);
    let filled = order.filled > 0;
    let before = a.before(i);
    let earlier_ended = a.children[..i].iter().all(|c| c.terminal());
    let none_since = a.children[i + 1..].iter().all(|c| c.filled == 0);
    let others_ended = || {
        let mut others = a.children.iter().enumerate().filter(|(n, _)| *n != i);
        others.all(|(_, c)| c.terminal())
    };
    let proven = match before {
        // Nothing was held: whatever fills is on its side.
        Some(0) if earlier_ended && none_since => true,
        Some(_) => {
            let by_record = filled && a.expected().is_some_and(|n| n * side > 0);
            by_record || (others_ended() && a.only_by(i, held.unwrap_or_default()))
        }
        // The position before the first order is not known.
        None => filled && shown && !a.takes(side),
    };
    if proven {
        return Verdict::Set;
    }
    // Once every order has ended the position book says it, when it had its
    // time or shows what the orders left.
    match held {
        Some(n) if a.ended() && (a.agrees_with(pos) || a.had_time(now)) => {
            if n * side > 0 {
                Verdict::Set
            } else {
                Verdict::Nothing
            }
        }
        _ => Verdict::Wait,
    }
}

/// The levels of an order as prices.
struct Prices {
    stop: Option<f64>,
    target: Option<f64>,
    /// Why there is no such price for the target it came with.
    no_target: Option<String>,
}

/// The stop and target of an order on `side` (1 buys), or why nothing of it can
/// be set. Below the price a level can be too far away: the stop of a long,
/// without which its target is not set either, and the target of a short, whose
/// stop is set all the same. A target of 0 would mean none, and nobody would be
/// told.
fn prices(l: &Levels, price: f64, side: i64, exchange: &str) -> Result<Prices, String> {
    let too_far = |level, d: Option<Distance>| d.and_then(|d| d.too_far(level, price, exchange));
    let no_target = if side > 0 {
        if let Some(why) = too_far("stop-loss", l.sl) {
            return Err(why);
        }
        None
    } else {
        too_far("target", l.target)
    };
    let away = side as f64;
    let stop = l.sl.map(|d| price - away * d.points(price));
    match no_target {
        Some(why) if stop.is_none() => Err(why),
        no_target => Ok(Prices {
            stop,
            target: l
                .target
                .filter(|_| no_target.is_none())
                .map(|d| price + away * d.points(price)),
            no_target,
        }),
    }
}

/// The whole row of a position that `order` holds, from `price` on.
fn whole_row(leg: &ExitLeg, order: &ExitChild, price: f64, levels: &Prices) -> SlUpsert {
    let (side, no_stop) = if order.signed(1) > 0 {
        ("BUY", 0.0)
    } else {
        ("SELL", NO_STOP_ABOVE)
    };
    let stop = levels.stop.unwrap_or(no_stop);
    SlUpsert {
        symbol: leg.symbol.clone(),
        exchange: leg.exchange.clone(),
        product: leg.product.clone(),
        mode: leg.mode.clone(),
        side: Some(side.into()),
        entry_price: Some(price),
        quantity: Some(order.qty),
        initial_sl: Some(stop),
        trailing_enabled: Some(false),
        trailing_step: Some(0.0),
        highest_price: Some(price),
        lowest_price: Some(price),
        current_sl: Some(stop),
        target: Some(levels.target.unwrap_or(0.0)),
        is_active: Some(true),
        owner: (leg.mode == MODE_LIVE).then(|| leg.owner.clone()),
    }
}

/// The levels to decide about: which order's stop is to be set now, and which
/// orders have no say any more.
struct Decided {
    set: Option<usize>,
    over: Vec<usize>,
}

fn undecided(c: &ExitChild) -> bool {
    c.levels.is_some_and(|l| !l.decided)
}

impl ExitAttempt {
    /// Some order of the page still has levels to be decided.
    pub(super) fn has_levels(&self) -> bool {
        self.children.iter().any(|c| c.levels.is_some())
    }

    /// What becomes of some of them is not decided yet.
    pub(super) fn has_undecided(&self) -> bool {
        self.children.iter().any(undecided)
    }

    /// Something is to be decided: about an order that was answered, which the
    /// position book can do, or because the position has turned.
    fn levels_wait(&self, now: DateTime<Utc>) -> bool {
        let answered = |c: &ExitChild| c.state != ChildState::Unconfirmed;
        let mut each = self.children.iter();
        each.any(|c| undecided(c) && answered(c)) || self.decided(None, now).set.is_some()
    }

    fn decided(&self, pos: Option<LegPosition>, now: DateTime<Utc>) -> Decided {
        let (mut holds, mut waits, mut over) = (None, false, Vec::new());
        let with_levels = |i: &usize| self.children[*i].levels.is_some();
        for i in (0..self.children.len()).rev().filter(with_levels) {
            match verdict(self, i, pos, now) {
                // The latest one proven to hold has the say over earlier ones.
                Verdict::Set => {
                    holds = Some(i);
                    break;
                }
                Verdict::Nothing => over.push(i),
                Verdict::Wait => waits = true,
            }
        }
        if self.ended() && !waits {
            over = (0..self.children.len()).filter(with_levels).collect();
        }
        Decided {
            set: holds.filter(|_| holds != self.set_by),
            over,
        }
    }

    /// The order whose proof is late: accepted `PROOF_MS` ago, and what is
    /// known does not say that it only takes from the position. One without
    /// an answer is told of as such.
    fn unproven(&self, now: DateTime<Utc>) -> Option<usize> {
        self.children.iter().position(|c| {
            let side = c.signed(1);
            let adds = |o: &&ExitChild| o.signed(side) > 0;
            let coming: i64 = self
                .children
                .iter()
                .filter(adds)
                .map(|o| o.open_qty())
                .sum();
            let reaches = self.expected().is_none_or(|n| n * side + coming > 0);
            let answered = c.state != ChildState::Unconfirmed;
            undecided(c) && answered && !recent(c, now) && reaches
        })
    }
}

impl ExitAttempt {
    /// The order at `i` adds to a position on its side: to the one before it, or
    /// to what the order whose levels are in force still opens. Also when nobody
    /// knows what was held: no level goes on a doubt.
    fn adds(&self, i: usize) -> bool {
        let side = self.children.get(i).map_or(0, |c| c.signed(1));
        let in_force = self.set_by.filter(|by| *by < i);
        let opening = in_force.and_then(|by| self.children.get(by));
        opening.is_some_and(|c| !c.terminal() && c.signed(side) > 0)
            || self.before(i).is_none_or(|n| n * side > 0)
    }

    /// The stop on the leg stays beside a target of the order at `i`: it adds to
    /// the position, or only a position book without a row for the leg says that
    /// nothing was held before it.
    fn leaves_the_stop(&self, i: usize) -> bool {
        self.adds(i) || (self.net0_absent && self.before(i) == Some(0))
    }

    /// The first of the orders that may still close all of a position on the
    /// side of the order at `i`, so that no stop for it sends anything.
    /// `shown`: the position book's last word on the leg.
    fn holds_a_stop_up(&self, i: usize, shown: Option<i64>) -> Option<&ExitChild> {
        let side = self.children.get(i)?.signed(1);
        self.taking(side)
            .next()
            .filter(|_| self.covers(side, shown))
    }
}

fn recent(c: &ExitChild, now: DateTime<Utc>) -> bool {
    (now - c.placed_at).num_milliseconds() < PROOF_MS
}

impl RiskMonitor {
    /// Sets the stop of the latest order of the page that is proven to hold
    /// a position, and forgets the levels that have no say any more. `pos`:
    /// where the leg stands in the position book, none when it was not read.
    pub(super) async fn decide_levels(&self, leg: &ExitLeg, pos: Option<LegPosition>) {
        let key = leg.key();
        let Some(a) = self.attempt_with_levels(&key) else {
            return;
        };
        let Decided { set, over } = a.decided(pos, self.clock.now());
        let mut gen = None;
        if let Some(i) = set {
            match self.set_predefined(leg, &a, i).await {
                Set::Done { row, no_target } => {
                    gen = Some((row.id, row.version));
                    self.tell_set(&key, (&a, i), &row, no_target);
                }
                Set::Kept | Set::Unusable => {}
                Set::Failed => return,
            }
        }
        if set.is_none() && over.is_empty() {
            return;
        }
        self.update_attempt(leg, None, |slot| {
            let Some(c) = slot.as_mut().filter(|c| c.id == a.id) else {
                return;
            };
            if let Some(i) = set {
                c.set_by = Some(i);
                let up_to_it = c.children.iter_mut().take(i + 1);
                for levels in up_to_it.filter_map(|o| o.levels.as_mut()) {
                    levels.decided = true;
                }
            }
            for &i in &over {
                if let Some(order) = c.children.get_mut(i) {
                    order.levels = None;
                }
            }
            if gen.is_some() {
                (c.stop, c.set) = (gen, gen);
            }
        })
        .await;
        let nothing = set.is_none() && over.iter().any(|&i| undecided(&a.children[i]));
        if nothing && !self.levels_undecided(&key) {
            let how = "it opened no position of its own, so nothing was set for it";
            self.tell_levels_over(&key, how);
        }
    }

    /// Whether levels of the leg wait for what the position book shows.
    pub(super) fn levels_wait(&self, key: &str) -> bool {
        let a = self.attempt_with_levels(key);
        a.is_some_and(|a| a.levels_wait(self.clock.now()))
    }

    fn levels_undecided(&self, key: &str) -> bool {
        let inner = self.inner.lock();
        let sent = inner.attempts.get(key);
        sent.is_some_and(|e| e.attempt.has_undecided())
    }

    fn attempt_with_levels(&self, key: &str) -> Option<ExitAttempt> {
        let inner = self.inner.lock();
        let sent = inner.attempts.get(key);
        sent.map(|e| &e.attempt).filter(|a| a.has_levels()).cloned()
    }

    /// The price of the leg's contract now.
    pub(super) async fn price_now(&self, leg: &ExitLeg) -> Option<f64> {
        let asked = self.gateway.ltp(&leg.symbol, &leg.exchange);
        let price = tokio::time::timeout(PRICE_WAIT, asked).await.ok()?.ok()?;
        (price.is_finite() && price > 0.0).then_some(price)
    }

    /// Writes the stop of order `i` over the one that is there, as the
    /// trader's own save does, unless the trader has changed that one since
    /// the order was sent and it is on the position's side. What an order that
    /// adds to a position did not bring, or what of it is no price, stays as it
    /// is there. Any other order begins a new row.
    async fn set_predefined(&self, leg: &ExitLeg, a: &ExitAttempt, i: usize) -> Set {
        let key = leg.key();
        let order = &a.children[i];
        let (Some(levels), side) = (order.levels, order.signed(1)) else {
            return Set::Kept;
        };
        let price = match levels.price {
            Some(p) => Some(p),
            None => self.price_now(leg).await,
        };
        let Some(price) = price else {
            let why = "there is no current price for this contract. OpenAlgo keeps asking for one";
            self.tell_not_set(&key, i, Missed::Yet("price"), why);
            return Set::Failed;
        };
        let ours: [Option<Gen>; 2] = [levels.seen, a.set];
        let prices = match prices(&levels, price, side, &leg.exchange) {
            Ok(p) => p,
            Err(why) => {
                if !a.leaves_the_stop(i) && !self.old_row_goes(leg, ours, side).await {
                    self.tell_not_saved(&key, i);
                    return Set::Failed;
                }
                self.tell_not_set(&key, i, Missed::NoPrice, &why);
                return Set::Unusable;
            }
        };
        let whole = whole_row(leg, order, price, &prices);
        let target_alone = levels.sl.is_none() && a.leaves_the_stop(i);
        let keeps_target = prices.target.is_none() && a.adds(i);
        let change = move |there: Option<&SlState>| {
            let side = whole.side.as_deref().unwrap_or_default();
            let there = there.filter(|s| s.side.eq_ignore_ascii_case(side));
            match there.map(|s| Some((s.id, s.version))) {
                None => Some(whole),
                Some(gen) if !ours.contains(&gen) => None,
                Some(_) if target_alone => Some(SlUpsert {
                    symbol: whole.symbol,
                    exchange: whole.exchange,
                    product: whole.product,
                    mode: whole.mode,
                    target: whole.target,
                    ..SlUpsert::default()
                }),
                // Nothing written is what is there.
                Some(_) if keeps_target => Some(SlUpsert {
                    target: None,
                    ..whole
                }),
                Some(_) => Some(whole),
            }
        };
        let at = leg.clone();
        let written = self.write_row(move |s| s.change_sl(&at, change)).await;
        match written {
            Some(Some(row)) => {
                self.enforce(&key, &row);
                self.ui.emit(SL_UPDATE_EVENT, update_payload(&row)).await;
                Set::Done {
                    row: Box::new(row),
                    no_target: prices.no_target,
                }
            }
            Some(None) => Set::Kept,
            None => {
                self.tell_not_saved(&key, i);
                Set::Failed
            }
        }
    }

    /// What was set for an earlier position on `side` goes, as an order began a
    /// new one and brought nothing that could take its place. Not when it is none
    /// of `ours`: the trader has set that since. False when it could not be
    /// removed.
    async fn old_row_goes(&self, leg: &ExitLeg, ours: [Option<Gen>; 2], side: i64) -> bool {
        let key = leg.key();
        let old = |inner: &Inner| {
            let stop = inner.states.get(&key)?;
            let is_old = protected_side(&stop.sl) == side && ours.contains(&Some(stop.gen));
            is_old.then_some(stop.gen)
        };
        let found = old(&self.inner.lock());
        let Some(gen) = found else {
            return true;
        };
        let goes = |inner: &Inner, _| (old(inner) == Some(gen)).then_some(true);
        let tell = |_| self.tell(notice(&key, String::new(), false));
        self.take_off((&key, gen), leg, goes, tell).await != Cleared::Failed
    }

    /// The stop written as `row` holds from here on: in place of the one held
    /// for the leg, with what that one trailed when only its target is new,
    /// and for a leg without one from the next sync on.
    fn enforce(&self, key: &str, row: &SlState) {
        {
            let mut inner = self.inner.lock();
            if let Some(held) = inner.states.get_mut(key) {
                let same = |l: &SlState| {
                    (l.side.as_str(), l.initial_sl) == (row.side.as_str(), row.initial_sl)
                };
                let trailed = same(&held.sl).then(|| writes::trail(&held.sl));
                held.gen = (row.id, row.version);
                held.saved = writes::trail(row);
                held.since = self.clock.now();
                held.sl = row.clone();
                if let Some((stop, highest, lowest)) = trailed.filter(|_| row.trailing_enabled) {
                    held.sl.current_sl = stop;
                    held.sl.highest_price = highest;
                    held.sl.lowest_price = lowest;
                }
            }
        }
        self.request_sync();
    }

    /// Looked at every second: the order book is asked for again while the
    /// proof of an order just placed is missing, and the trader is told when
    /// it is late.
    pub(super) fn look_for_proof(&self) {
        let now = self.clock.now();
        let (mut fresh, mut late) = (false, Vec::new());
        {
            let inner = self.inner.lock();
            for (key, e) in &inner.attempts {
                if !e.attempt.has_undecided() {
                    continue;
                }
                let mut open = e.attempt.children.iter().filter(|c| undecided(c));
                fresh |= open.any(|c| recent(c, now));
                if let Some(i) = e.attempt.unproven(now) {
                    late.push((key.clone(), i, e.attempt.children[i].clone()));
                }
            }
        }
        for (key, i, order) in late {
            let what = format!(
                "OpenAlgo has not seen yet that your order to {} {} opened a position",
                order.action.to_lowercase(),
                order.qty
            );
            self.tell_not_set(&key, i, Missed::Yet("proof"), &what);
        }
        if fresh {
            self.ask_for_a_pass();
        }
    }

    /// The levels of the order at `i` of `a` are set, as `row`: that is said when
    /// the trader was told before that they are not. After it, that its target
    /// is not, for `no_target`.
    fn tell_set(
        &self,
        key: &str,
        (a, i): (&ExitAttempt, usize),
        row: &SlState,
        no_target: Option<String>,
    ) {
        let levels = a.children.get(i).and_then(|c| c.levels);
        let stop = row
            .current_sl
            .filter(|_| levels.is_some_and(|l| l.sl.is_some()))
            .map(|level| on_the_row(level, &row.exchange));
        let has_target = no_target.is_none() && levels.is_some_and(|l| l.target.is_some());
        let how = match stop {
            Some(ref level) if has_target => format!(
                "its predefined stop-loss is set at {}, and its target too",
                level
            ),
            Some(ref level) => format!("its predefined stop-loss is set at {}", level),
            None => "its predefined target is set".to_string(),
        };
        self.tell_levels_over(key, &how);
        if let (Some(why), Some(stop)) = (no_target, stop) {
            let there = row.target.is_some_and(|t| t > 0.0);
            let stop = stop.as_str();
            self.tell_not_set(key, i, Missed::Target { stop, there }, &why);
        }
    }

    /// The predefined levels of the order at `i` could not be saved.
    fn tell_not_saved(&self, key: &str, i: usize) {
        let why = "OpenAlgo could not write to its data folder. It keeps trying. Check that the disk has free space";
        self.tell_not_set(key, i, Missed::Yet("saved"), why);
    }

    /// The predefined levels of the order at `i` are not set, for `why`: said
    /// once per order and kind.
    fn tell_not_set(&self, key: &str, i: usize, missed: Missed<'_>, why: &str) {
        let now = self.clock.now();
        let (what, next, record, leaves) = {
            let inner = self.inner.lock();
            let sent = inner.attempts.get(key);
            let order = sent.and_then(|e| e.attempt.children.get(i));
            let side = order.map_or(0, |c| c.signed(1));
            let holder = |e: &LegExit| {
                let shown = inner.reads.shown(&e.leg);
                let by = e.attempt.holds_a_stop_up(i, shown)?;
                Some((side, order_words(by)))
            };
            // This order itself may close the position of the stop that is
            // there, and this message takes the place of the one that says so.
            let there = || {
                let stop = inner.with_a_level(key)?;
                Some((protected_side(&stop.sl), inner.waits_for(key, now)?))
            };
            let waits_for = sent.and_then(holder).or_else(there);
            let levels = order.and_then(|c| c.levels);
            let (what, them) = match (missed, levels) {
                (Missed::Target { .. }, _) => ("predefined target is", "it"),
                (_, Some(l)) => l.words(),
                (_, None) => ("predefined levels are", "them"),
            };
            let held_up = waits_for.as_ref().map(|(side, _)| *side);
            let leaves = held_up.map(|side| (side, Rest::nothing(side)));
            let next = match waits_for {
                // No stop does anything then, neither the one that is there
                // nor one the trader sets.
                Some((_, order)) => format!(
                    "{}No stop and no target on this contract sends anything while {} may still close the position. Check the order book and the position book at your broker, and watch the position yourself until then.",
                    missed.set_beside(), order
                ),
                None => missed.next(inner.guard(key), inner.guard_for(key, side), them),
            };
            let record = sent.map(|e| e.attempt.id.clone());
            (what, next, record.unwrap_or_default(), leaves)
        };
        let message = format!(
            "{}: its {} not set, because {}. {}",
            subject(key, SentBy::Entry),
            what,
            why,
            next
        );
        let reason = format!("predefined {} {}#{}", missed.kind(), record, i);
        let mut alert = Alert::new(key, reason, message);
        alert.leaves = leaves;
        self.raise([alert]);
    }
}

impl RiskMonitor {
    /// The trader was told that predefined levels are not set, and that is over:
    /// `how`.
    fn tell_levels_over(&self, key: &str, how: &str) {
        let told = {
            let mut inner = self.inner.lock();
            let told = inner.forget_told(key, &["predefined"]);
            told && inner.troubled.remove(key)
        };
        if told {
            let text = format!("{}: {}.", subject(key, SentBy::Entry), how);
            self.tell(notice(key, text, false));
        }
    }

    /// OpenAlgo was closed before it saw what became of an order of an earlier
    /// trading day, which no book shows any more.
    pub(super) fn tell_levels_lost(&self, key: &str) {
        let message = format!(
            "{}: OpenAlgo was closed before it saw whether the order opened a position, so what it came with, a predefined stop-loss or target, may not be set. Check the position book at your broker. If you hold the position and its row does not show what you predefined, set it there yourself.",
            subject(key, SentBy::Entry)
        );
        self.alert_once(key, "predefined lost", message);
    }
}

/// What of an order's predefined levels is not set.
#[derive(Debug, Clone, Copy)]
enum Missed<'a> {
    /// None of them yet: OpenAlgo goes on trying. Which wait it is.
    Yet(&'static str),
    /// None of them: they make no price.
    NoPrice,
    /// Its target, which makes none, beside its stop-loss at `stop`, as the row
    /// shows it. `there`: the position has a target already.
    Target { stop: &'a str, there: bool },
}

impl Missed<'_> {
    fn kind(self) -> &'static str {
        match self {
            Self::Yet(kind) => kind,
            Self::NoPrice => "levels",
            Self::Target { .. } => "target",
        }
    }

    /// What of the order is set, in a sentence that ends with a space.
    fn set_beside(self) -> String {
        match self {
            Self::Target { stop, .. } => format!("Its stop-loss is set at {}. ", stop),
            Self::Yet(_) | Self::NoPrice => String::new(),
        }
    }

    /// What stays, and what the trader does about `them`. `there`: what is set
    /// on the contract; `held`: what is set for the order's own side.
    fn next(self, there: Option<Guard>, held: Option<Guard>, them: &str) -> String {
        match (self, held) {
            (Self::Yet(_), _) => format!(
                "{}Check the order book and the position book at your broker. If you hold the position and its row does not show {} in a minute, set {} there yourself.",
                there.map_or("", Guard::stays), them, them
            ),
            (Self::Target { stop, there: true }, _) => format!(
                "Its stop-loss is set at {}, and the target that is there stays as it is. To change it, press Edit on the row of the position.",
                stop
            ),
            (Self::Target { .. }, _) => format!(
                "{}If you want a target, set it on the row of the position yourself.",
                self.set_beside()
            ),
            (Self::NoPrice, Some(guard)) => format!(
                "{}To change that, press Edit on the row of the position.",
                guard.stays()
            ),
            (Self::NoPrice, None) => format!(
                "If you hold the position, set {} on its row yourself.",
                them
            ),
        }
    }
}

/// What setting a predefined stop came to.
enum Set {
    /// It is written as `row`. `no_target`: why the order's target is not.
    Done {
        row: Box<SlState>,
        no_target: Option<String>,
    },
    /// The trader's newer stop stays.
    Kept,
    /// The levels make no price: told, and over.
    Unusable,
    /// Tried again at the next pass.
    Failed,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::live_owner::LiveOwner;
    use chrono::{Duration as Span, TimeZone};

    fn at(secs: i64) -> DateTime<Utc> {
        let start = Utc.with_ymd_and_hms(2026, 10, 5, 5, 0, 0).unwrap();
        start + Span::seconds(secs)
    }

    /// An order of the page of `quantity` (sells negative), `filled` of it.
    fn order(quantity: i64, filled: i64, state: ChildState) -> ExitChild {
        ExitChild {
            order_id: Some("E1".into()),
            client_tag: None,
            action: if quantity > 0 { "BUY" } else { "SELL" }.into(),
            qty: quantity.abs(),
            filled,
            state,
            placed_at: at(0),
            net_before: None,
            by: SentBy::Entry,
            change_refused: false,
            closes: false,
            levels: Some(Levels::new(None, None, Some(100.0))),
        }
    }

    /// What an order at 8 with these levels gets: its stop, its target and what
    /// is said of the target; or why nothing is set.
    fn at_8(sl: Option<f64>, target: Option<(f64, bool)>, side: i64) -> Result<Prices, String> {
        let distance = |(value, percent)| Distance { value, percent };
        let levels = Levels::new(sl.map(|v| distance((v, false))), target.map(distance), None);
        prices(&levels, 8.0, side, "NFO")
    }

    /// Below the price a level can be too far away. It is never written as 0,
    /// which means none.
    #[test]
    fn a_level_that_is_no_price_is_said_and_never_none() {
        for (target, says) in [
            ((1.0, false), None),
            ((7.95, false), None),
            ((99.0, true), None),
            ((8.0, false), Some("8 points")),
            ((8.5, false), Some("8.5 points")),
            ((100.0, true), Some("100%")),
        ] {
            let why = says.map(|d| format!("a target {d} below the price of 8.00 is not above 0"));
            let beside = at_8(Some(5.0), Some(target), -1).unwrap();
            assert_eq!((beside.stop, &beside.no_target), (Some(13.0), &why));
            assert_eq!(beside.target.is_none(), why.is_some(), "{target:?}");
            assert!(beside.target.is_none_or(|t| t > 0.0), "{target:?}");
            let alone = at_8(None, Some(target), -1);
            assert_eq!(alone.err(), why, "{target:?} alone");
            // A long's is above the price, however far.
            let long = at_8(None, Some(target), 1).unwrap();
            assert!(long.target > Some(8.0) && long.no_target.is_none());
        }
        let long = at_8(Some(9.0), Some((1.0, false)), 1).err();
        let why = "a stop-loss 9 points below the price of 8.00 is not above 0";
        assert_eq!(long.as_deref(), Some(why));
        let short = at_8(Some(9.0), None, -1).unwrap();
        assert_eq!((short.stop, short.target), (Some(17.0), None));
    }

    /// The rule, for the last of the orders, on a book read a second after
    /// they ended.
    #[test]
    fn a_stop_is_set_only_for_a_side_that_is_proven() {
        use ChildState::{Dead, Filled, Unconfirmed, Working};
        use Verdict::{Nothing, Set, Wait};
        let working = |q: i64| order(q, 0, Working);
        let filled = |q: i64| order(q, q.abs(), Filled);
        let dead = |q: i64| order(q, 0, Dead);
        let net = |n| Some(LegPosition::Net(n));
        let unread = None;
        let cases = [
            // From flat it is set at once, whatever the book says.
            ("flat", Some(0), vec![working(65)], unread, Set),
            (
                "flat, not answered",
                Some(0),
                vec![order(65, 0, Unconfirmed)],
                net(65),
                Wait,
            ),
            ("flat, rejected", Some(0), vec![dead(65)], net(0), Nothing),
            (
                "flat, one more open",
                Some(0),
                vec![working(65), working(65)],
                net(0),
                Wait,
            ),
            // Beside a position its own fill says it, before the book does.
            ("more, open", Some(65), vec![working(65)], net(65), Wait),
            ("more, filled", Some(65), vec![filled(65)], net(65), Set),
            ("out, open", Some(65), vec![working(-65)], net(65), Wait),
            (
                "out, filled, book late",
                Some(65),
                vec![filled(-65)],
                net(65),
                Wait,
            ),
            ("out, filled", Some(65), vec![filled(-65)], net(0), Nothing),
            ("turned, open", Some(65), vec![working(-130)], net(65), Wait),
            ("turned, filled", Some(65), vec![filled(-130)], net(65), Set),
            (
                "turned, seen in the book alone",
                Some(65),
                vec![working(-130)],
                net(-65),
                Set,
            ),
            (
                "turned in part",
                Some(65),
                vec![order(-130, 65, Dead)],
                net(0),
                Nothing,
            ),
            // Nor is a book that may be from before them all a proof.
            (
                "turned, and a Buy that is still open",
                Some(65),
                vec![filled(-130), working(65)],
                net(65),
                Wait,
            ),
            (
                "short, turned, and a Sell that is still open",
                Some(0),
                vec![filled(-65), filled(130), working(-130)],
                net(-65),
                Wait,
            ),
            // Another order may be what the book shows.
            (
                "two open",
                Some(65),
                vec![working(-65), working(-65)],
                net(-65),
                Wait,
            ),
            (
                "out and in",
                Some(65),
                vec![filled(-65), filled(65)],
                net(0),
                Set,
            ),
            // The position before is not known: the fill and the book say it.
            ("unknown, open", None, vec![working(65)], net(65), Wait),
            (
                "unknown, filled, book unread",
                None,
                vec![filled(65)],
                unread,
                Wait,
            ),
            (
                "unknown, filled and shown",
                None,
                vec![filled(65)],
                net(65),
                Set,
            ),
            (
                "unknown, filled, other side shown",
                None,
                vec![filled(-65)],
                net(65),
                Wait,
            ),
        ];
        for (name, held, children, pos, want) in cases {
            let owner = LiveOwner::default();
            let held = held.map_or(LegPosition::Unreadable, LegPosition::Net);
            let mut a = ExitAttempt::on(held, owner);
            a.children = children;
            a.settled_at = a.ended().then(|| at(1));
            let last = a.children.len() - 1;
            assert_eq!(verdict(&a, last, pos, at(2)), want, "{name}");
        }
    }

    /// A Buy of 130 that is still open, and a Sell that filled: the short has
    /// its stop, and the Buy keeps its levels, as it turns the position when it
    /// fills. Those of the last order on the held side are in force, and are
    /// not written again.
    #[test]
    fn an_open_order_keeps_its_levels_until_every_order_has_ended() {
        use ChildState::{Filled, Working};
        let mut a = ExitAttempt::on(LegPosition::Net(65), LiveOwner::default());
        a.children = vec![order(130, 0, Working), order(-130, 130, Filled)];
        let decided = |a: &ExitAttempt| {
            let d = a.decided(None, at(2));
            (d.set, d.over)
        };
        assert_eq!(decided(&a), (Some(1), vec![]), "65 short");
        a.set_by = Some(1);
        assert_eq!(decided(&a), (None, vec![]));
        a.children[0] = order(130, 130, Filled);
        assert_eq!(decided(&a), (Some(0), vec![]), "65 long");
        a.set_by = Some(0);
        let shown = a.decided(Some(LegPosition::Net(65)), at(2));
        assert_eq!((shown.set, shown.over), (None, vec![0, 1]));
    }

    /// What the book shows counts once it had its time.
    #[test]
    fn a_book_that_had_its_time_decides() {
        let mut a = ExitAttempt::on(LegPosition::Unreadable, LiveOwner::default());
        a.children = vec![order(-65, 65, ChildState::Filled)];
        a.settled_at = Some(at(1));
        let after = |secs| verdict(&a, 0, Some(LegPosition::Net(65)), at(secs));
        assert_eq!([after(10), after(60)], [Verdict::Wait, Verdict::Nothing]);
    }
}
