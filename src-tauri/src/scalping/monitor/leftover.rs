//! A stop left from a position that is closed, met by a new entry in the
//! same contract: it exited the new position right after its entry when the
//! price was already beyond it. (A Close, or an exit, that closes the
//! position takes the stop with it: `reconcile`. This is for a position
//! closed elsewhere.)
//!
//! Before an entry, `make_way` looks at the stop already on the leg. One the
//! price is beyond, on a position the book shows closed, is removed first;
//! where the book does not show whether the old position is closed, the
//! entry is refused and the trader told what to do. An order on the other
//! side of the stop is no entry: it is how the trader gets out, and always
//! goes.
//!
//! A position that is on the other side than the stop is treated like a closed
//! one, wherever the price is: the next order may turn it back, and what was
//! set for the position before would count for the new one
//! (`turned_stop_goes`). That it is there is shown by the position book, or by
//! the leg's own orders while the book can be behind them. Without either the
//! stop stays.
//!
//! While orders that close the position are under way and the price is
//! beyond the stop, an entry is refused too: that stop would sell it at once.
//!
//! No stop is removed under an entry: it is in the leg's record from before
//! it is sent until the book had time to show it, and `RiskMonitor::clear`
//! leaves the stop alone meanwhile. A removal that has begun ends first.
//!
//! It does not judge a stop of another account by this session's book
//! (LOG-07).

use super::exits::{protected_side, protects_short, Cleared};
use super::guard::{subject_of, Guard};
use super::placing::{not_sent, NewOrder, NotSent, BEFORE_ORDER};
use super::telling::notice;
use super::{
    leg_position, leg_risk, ExitAttempt, Gen, Inner, LegPosition, RiskMonitor, BOOK_LAG_GRACE_MS,
};
use crate::risk::{evaluate_position, BreachReason};
use crate::scalping::store::{ExitLeg, SlState, MODE_LIVE};
use crate::services::live_owner::LiveOwner;
use chrono::{DateTime, Utc};

/// A price older than this is asked for again.
const PRICE_FRESH_MS: i64 = 10_000;

/// A stop an entry has to look at.
struct OldStop {
    gen: Gen,
    sl: SlState,
    /// The last price of its contract.
    price: Option<f64>,
    /// Orders that close its position are under way, or the position book
    /// may not show them yet.
    closing: bool,
}

/// A stop for the other side than its position is on.
struct Turned {
    gen: Gen,
    sl: SlState,
    /// The record of the orders that turned it, while the position book can be
    /// behind them.
    by_orders: Option<ExitAttempt>,
}

impl Turned {
    /// The position on the other side than the stop is for, when that is proven.
    /// `shown`: what the position book says of the leg. One from before some of
    /// the orders does not speak against them. A part that is certain on the
    /// other side is proof too; one on the stop's own side keeps the stop, as
    /// nobody can say which of the orders are in it.
    fn position(&self, shown: Option<LegPosition>) -> Option<LegPosition> {
        let orders = self.by_orders.as_ref();
        let left = orders.and_then(ExitAttempt::expected);
        let left = left.map(LegPosition::Net);
        let turned = |n: i64| n * protected_side(&self.sl) < 0;
        match shown {
            Some(LegPosition::Net(n) | LegPosition::AtLeast(n)) if turned(n) => shown,
            Some(LegPosition::Net(n)) => left.filter(|_| orders.is_some_and(|a| a.passed(n))),
            Some(LegPosition::AtLeast(_)) => None,
            Some(LegPosition::Missing | LegPosition::Unreadable) | None => left,
        }
    }
}

/// Whether something happened so short a time before `now` that the position
/// book may not show it yet.
fn lately(now: DateTime<Utc>) -> impl Fn(DateTime<Utc>) -> bool {
    move |at| (now - at).num_milliseconds() < BOOK_LAG_GRACE_MS
}

impl Inner {
    /// The exit orders of the stop `gen` closed its position: the record
    /// proves that before the position book shows it.
    fn closed_by_exit(&self, key: &str, gen: Gen) -> bool {
        let sent = self.attempts.get(key);
        sent.is_some_and(|e| e.attempt.closed_for(gen))
    }

    /// The old stop an entry on `key` has to look at: one whose position
    /// orders of the record closed, or are closing, or one saved a while ago
    /// with no order since that may have opened a position. That the monitor
    /// is asking for the position because the stop is hit is no reason to
    /// look away.
    fn old_stop(&self, key: &str, now: DateTime<Utc>) -> Option<OldStop> {
        let leg = self.states.get(key)?;
        let side = protected_side(&leg.sl);
        let sent = self.attempts.get(key).map(|e| &e.attempt);
        let closed = self.closed_by_exit(key, leg.gen);
        let takes = |a: &ExitAttempt| a.takes(side) && !(a.ended() && a.had_time(now));
        let closing = !closed && sent.is_some_and(takes);
        let entered = sent.is_some_and(|a| !a.ended() || a.unseen(side, now));
        if !closed && !closing && (lately(now)(leg.since) || entered) {
            return None;
        }
        let price = leg
            .priced
            .filter(|(at, _)| (now - *at).num_milliseconds() < PRICE_FRESH_MS)
            .map(|(_, ltp)| ltp);
        Some(OldStop {
            gen: leg.gen,
            sl: leg.sl.clone(),
            price,
            closing,
        })
    }

    /// The stop on `leg` when its position is on the other side, by what is
    /// known here. None when an order that is under way, or ended a moment ago,
    /// opens a position on the stop's own side, nor for a stop saved so lately
    /// that the position book may be from before the position it is for.
    fn turned_stop(&self, leg: &ExitLeg, now: DateTime<Utc>) -> Option<Turned> {
        let key = leg.key();
        let stop = self.states.get(&key)?;
        let side = protected_side(&stop.sl);
        let own = |a: &&ExitAttempt| a.counts() && !a.of_another(&leg.owner);
        let sent = self.attempts.get(&key).map(|e| &e.attempt).filter(own);
        if sent.is_some_and(|a| a.taking(-side).next().is_some() || a.unseen(side, now)) {
            return None;
        }
        let by_orders = sent.filter(|a| a.turned(stop.gen, side, now).is_some());
        let by_book = match self.reads.says(leg, now) {
            Some(LegPosition::Net(n) | LegPosition::AtLeast(n)) => Some(n),
            Some(LegPosition::Missing | LegPosition::Unreadable) | None => None,
        };
        let by_record = sent.and_then(ExitAttempt::expected);
        let net = if sent.is_some_and(|a| !a.had_time(now)) {
            by_record.or(by_book)
        } else {
            by_book.or(by_record)
        };
        let old = || !lately(now)(stop.since) || self.reads.traded_since(leg, stop.since);
        let turned = net.is_some_and(|n| n * side < 0) && (by_orders.is_some() || old());
        turned.then(|| Turned {
            gen: stop.gen,
            sl: stop.sl.clone(),
            by_orders: by_orders.cloned(),
        })
    }
}

impl RiskMonitor {
    /// A Live stop set on another broker or account than the one connected
    /// now: this session's book says nothing about its position.
    fn elsewhere(&self, sl: &SlState) -> bool {
        let active = LiveOwner::active(self.gateway.as_ref());
        sl.mode == MODE_LIVE && sl.owner.refusal(active.as_ref()).is_some()
    }

    /// Before an order of the page goes out on `leg`: an entry the stop there
    /// would exit at once goes only once that stop is removed. An order on
    /// the other side of the stop has nothing to look after.
    pub(super) async fn make_way(&self, leg: &ExitLeg, order: &NewOrder) -> Result<(), NotSent> {
        let key = leg.key();
        let short = order.action.eq_ignore_ascii_case("SELL");
        let old = {
            let inner = self.inner.lock();
            let stop = inner.states.get(&key);
            if stop.is_none_or(|l| protects_short(&l.sl) != short) {
                return Ok(());
            }
            inner.old_stop(&key, self.clock.now())
        };
        match old {
            Some(old) => self.old_stop_makes_way(leg, order, old).await,
            None => Ok(()),
        }
    }

    /// Removes the old stop of a position that is closed, when the price is
    /// already beyond it and it would exit the new position at once. An open
    /// position keeps its stop, and so does a stop the price has not reached
    /// (one set before its entry).
    async fn old_stop_makes_way(
        &self,
        leg: &ExitLeg,
        order: &NewOrder,
        old: OldStop,
    ) -> Result<(), NotSent> {
        let OldStop { gen, sl, .. } = &old;
        if self.elsewhere(sl) {
            return Ok(());
        }
        let key = leg.key();
        let price = match old.price {
            Some(p) => Some(p),
            None => self.price_now(leg).await,
        };
        // Without one nothing says that the stop would be hit.
        let decision = evaluate_position(&leg_risk(&key, sl), price);
        if price.is_none() || !decision.breached {
            return Ok(());
        }
        let level = match decision.reason {
            Some(BreachReason::Target) => "target",
            _ => "stop-loss",
        };
        if self.turned_stop_goes(leg, order).await? {
            return Ok(());
        }
        if old.closing {
            return not_sent(409, format!(
                "Nothing was sent. The price is beyond the {} of your position in {} {}, and orders that close that position are still under way, so it would close the new position at once. Place the order again once the position is closed.",
                level, leg.symbol, leg.product
            ));
        }
        let book = self.positions(&leg.mode).await;
        let position =
            book.map(|b| leg_position(&b.body, &leg.symbol, &leg.exchange, &leg.product));
        let closed = self.inner.lock().closed_by_exit(&key, *gen);
        match position {
            Ok(LegPosition::Missing) if !closed => not_sent(409, format!(
                "Nothing was sent. An earlier {} is still active for {} {}, and the price is already beyond it, so it would close the new position at once. Your broker's position book does not show whether the earlier position is closed. If it is, remove that {} first: with this contract and {} selected, press Edit SL (Edit Call SL or Edit Put SL for an option), then Clear SL. Then place the order again.",
                level, leg.symbol, leg.product, level, leg.product
            )),
            Ok(LegPosition::Net(0) | LegPosition::Missing) => self.remove_old(leg, *gen, level).await,
            // Before the next arm: the book is behind the fill that closed it,
            // and the side it shows is the one before.
            Ok(LegPosition::Net(_) | LegPosition::AtLeast(_)) if closed => not_sent(409, format!(
                "Nothing was sent. The exit of your earlier position in {} {} has just filled, and the position book does not show that yet. The {} of that position is still active and would close the new one at once. Please try again in a few seconds.",
                leg.symbol, leg.product, level
            )),
            Ok(held @ (LegPosition::Net(n) | LegPosition::AtLeast(n))) => {
                if n * protected_side(sl) < 0 {
                    self.remove_turned(leg, order, (*gen, sl), held).await?;
                }
                Ok(())
            }
            Err(_) | Ok(LegPosition::Unreadable) => not_sent(409, format!(
                "Nothing was sent. An earlier {} is still active for {} {}, and the price is already beyond it. The position book could not be read just now, so OpenAlgo cannot tell whether that {} would close the new position at once. Please try again in a moment.",
                level, leg.symbol, leg.product, level
            )),
        }
    }

    /// Before an order of the page goes out on `leg`: what was set for the
    /// position before the one that is held goes, when that is on the other side
    /// and the order may turn it back. Answers whether nothing of it is left
    /// that would count for what the order opens.
    pub(super) async fn turned_stop_goes(
        &self,
        leg: &ExitLeg,
        order: &NewOrder,
    ) -> Result<bool, NotSent> {
        let turned = || self.inner.lock().turned_stop(leg, self.clock.now());
        let against = |t: &Turned| protected_side(&t.sl) != order.side() || self.elsewhere(&t.sl);
        let Some(turned) = turned().filter(|t| !against(t)) else {
            return Ok(false);
        };
        // What it said, the reads know. Without an answer in time the last one
        // counts, if it still says anything.
        let _ = tokio::time::timeout(BEFORE_ORDER, self.positions(&leg.mode)).await;
        let shown = self.inner.lock().reads.says(leg, self.clock.now());
        let Some(held) = turned.position(shown) else {
            return Ok(false);
        };
        let stop = (turned.gen, &turned.sl);
        self.remove_turned(leg, order, stop, held).await?;
        Ok(true)
    }

    /// Remove the stop `gen`, whose position was turned: `held` is on the
    /// other side. Not when the leg's orders say otherwise since. While it
    /// cannot be removed, no order goes out that opens a position on its side,
    /// or may: one larger than what is held for certain.
    async fn remove_turned(
        &self,
        leg: &ExitLeg,
        order: &NewOrder,
        (gen, sl): (Gen, &SlState),
        held: LegPosition,
    ) -> Result<(), NotSent> {
        let key = leg.key();
        let net = held.shown().unwrap_or_default();
        let goes = |inner: &Inner, now| {
            let turned = inner.turned_stop(leg, now).filter(|t| t.gen == gen);
            turned.map(|_| inner.attempts.contains_key(&key))
        };
        let (was, is) = if net < 0 {
            ("long", "short")
        } else {
            ("short", "long")
        };
        let guard = Guard::of(sl);
        let tell = |_| {
            // Nobody misses a row with neither level.
            let text = guard.map(|_| format!(
                "{}: it was set for a {} position, and the position is now {} {}. OpenAlgo removed it before your order, so that it does not close a new {} position.",
                subject_of(&key, sl), was, held.amount(), is, was
            ));
            self.tell(notice(&key, text.unwrap_or_default(), false));
        };
        match (self.take_off((&key, gen), leg, goes, tell).await, guard) {
            (Cleared::Failed, Some(guard)) if order.quantity > net.abs() => not_sent(503, format!(
                "Nothing was sent. The {} on {} {} was set for a {} position and could not be removed just now, and it would count for the new {} position. Try again. If it keeps happening, check that the disk has free space and restart OpenAlgo.",
                guard.noun(), leg.symbol, leg.product, was, was
            )),
            _ => Ok(()),
        }
    }

    /// Remove a stop whose position is closed. Only when it is gone from the
    /// database too may an entry go out. One changed meanwhile is the
    /// trader's new one, and stays. `level`: what of it the price is beyond.
    async fn remove_old(&self, leg: &ExitLeg, gen: Gen, level: &str) -> Result<(), NotSent> {
        match self.clear(&leg.key(), gen, leg).await {
            Cleared::Yes => {
                tracing::info!(
                    "The scalping stop for {} was removed before a new entry: its position was closed",
                    leg.symbol
                );
                Ok(())
            }
            Cleared::No => Ok(()),
            Cleared::Failed => not_sent(503, format!(
                "Nothing was sent. An earlier {} is still active for {} {} and could not be removed just now, and the price is already beyond it, so it would close the new position at once. Try again. If it keeps happening, check that the disk has free space and restart OpenAlgo.",
                level, leg.symbol, leg.product
            )),
        }
    }
}
