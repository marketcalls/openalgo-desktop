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
//! No stop is removed under an entry: `Entering` marks one from before it is
//! sent until the book had time to show it, and `RiskMonitor::clear` leaves
//! the stop alone meanwhile. A removal that has begun ends first.
//!
//! It does not judge a stop of another account by this session's book
//! (LOG-07), nor a leg with orders that may still fill: the exits and the
//! reconciler follow those.

use super::exits::{protects_short, Cleared};
use super::{leg_position, leg_risk, Gen, Inner, LegPosition, RiskMonitor, BOOK_LAG_GRACE_MS};
use crate::risk::evaluate_position;
use crate::scalping::store::{ExitLeg, SlState, MODE_LIVE};
use crate::services::live_owner::LiveOwner;
use chrono::{DateTime, Utc};
use std::sync::Arc;
use std::time::Duration;

/// Longest wait for a price.
const PRICE_WAIT: Duration = Duration::from_secs(2);

/// A price older than this is asked for again.
const PRICE_FRESH_MS: i64 = 10_000;

/// Why an entry on a leg with an old stop is not sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InTheWay {
    /// The book does not show whether the old position is closed.
    Unproven(String),
    /// The old stop could not be removed.
    NotRemoved(String),
}

/// The entries on a leg with a stop: how many are being sent, and when the
/// last one went out.
#[derive(Default)]
pub(super) struct Entries {
    sending: usize,
    last: Option<DateTime<Utc>>,
}

/// An entry on its way, from before it is sent. Dropped, it went out: a book
/// that shows the leg flat now may not show the entry yet, and the stop
/// protects the new position.
pub struct Entering {
    monitor: Arc<RiskMonitor>,
    key: String,
    went: bool,
}

impl Entering {
    /// The entry was refused, so no position comes of it.
    pub fn refused(mut self) {
        self.went = false;
    }
}

impl Drop for Entering {
    fn drop(&mut self) {
        let now = self.monitor.clock.now();
        let mut inner = self.monitor.inner.lock();
        if let Some(e) = inner.entries.get_mut(&self.key) {
            e.sending = e.sending.saturating_sub(1);
            if self.went {
                e.last = Some(now);
            }
        }
        inner.prune(now);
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

    /// An entry on the leg of the stop `gen` is on its way, or went out so
    /// lately that the position book may not show it yet. Not one from before
    /// the exits that closed the position: they sold it too.
    pub(super) fn entry_unseen(&self, key: &str, gen: Gen, now: DateTime<Utc>) -> bool {
        self.entries.get(key).is_some_and(|e| {
            e.sending > 0 || (e.last.is_some_and(lately(now)) && !self.closed_by_exit(key, gen))
        })
    }

    /// Forgets the entries on legs without a stop, unless still being sent.
    pub(super) fn prune_entries(&mut self) {
        let states = &self.states;
        self.entries.retain(|k, e| {
            let marked = e.sending > 0 || e.last.is_some();
            marked && (e.sending > 0 || states.contains_key(k))
        });
    }

    /// The old stop an entry on `key` has to look at, with the last price: one
    /// whose exits closed its position, or one saved a while ago, with no
    /// entry since that the book may not show yet, and no order that may
    /// still fill. That the monitor is asking for the position because the
    /// stop is hit is no reason to look away.
    fn old_stop(&self, key: &str, now: DateTime<Utc>) -> Option<(Gen, SlState, Option<f64>)> {
        let leg = self.states.get(key)?;
        let new = lately(now)(leg.since) && !self.closed_by_exit(key, leg.gen);
        let sent = self.attempts.get(key);
        let open = sent.is_some_and(|e| !e.attempt.ended());
        if new || open || self.entry_unseen(key, leg.gen, now) {
            return None;
        }
        let price = leg
            .priced
            .filter(|(at, _)| (now - *at).num_milliseconds() < PRICE_FRESH_MS)
            .map(|(_, ltp)| ltp);
        Some((leg.gen, leg.sl.clone(), price))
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
    /// would exit at once goes only once that stop is removed. The answer is
    /// to be held while the entry is sent; `None`: the leg has no stop on the
    /// order's side, so nothing is to be looked after.
    pub async fn make_way(
        self: &Arc<Self>,
        leg: &ExitLeg,
        action: &str,
    ) -> Result<Option<Entering>, InTheWay> {
        let key = leg.key();
        let short = action.eq_ignore_ascii_case("SELL");
        let opens = |inner: &Inner| {
            let stop = inner.states.get(&key);
            stop.is_some_and(|l| protects_short(&l.sl) == short)
        };
        let old = {
            let inner = self.inner.lock();
            if !opens(&inner) {
                return Ok(None);
            }
            inner.old_stop(&key, self.clock.now())
        };
        if let Some((gen, sl, price)) = old {
            self.old_stop_makes_way(leg, gen, &sl, price).await?;
        }
        // In turn with a removal of the stop: one that has begun ends before
        // the entry goes, and none begins after.
        let writers = self.writers(&key);
        let _turn = writers.attempt.lock().await;
        let mut inner = self.inner.lock();
        inner.entries.entry(key.clone()).or_default().sending += 1;
        Ok(Some(Entering {
            monitor: self.clone(),
            key,
            went: true,
        }))
    }

    /// Removes the old stop `sl` of a position that is closed, when the price
    /// is already beyond it and it would exit the new position at once. An
    /// open position keeps its stop, and so does a stop the price has not
    /// reached (one set before its entry).
    async fn old_stop_makes_way(
        &self,
        leg: &ExitLeg,
        gen: Gen,
        sl: &SlState,
        price: Option<f64>,
    ) -> Result<(), InTheWay> {
        if self.elsewhere(sl) {
            return Ok(());
        }
        let key = leg.key();
        let price = match price {
            Some(p) => p,
            None => {
                let asked = self.gateway.ltp(&leg.symbol, &leg.exchange);
                match tokio::time::timeout(PRICE_WAIT, asked).await {
                    Ok(Ok(p)) => p,
                    // Nothing says that the stop would be hit.
                    _ => return Ok(()),
                }
            }
        };
        if !evaluate_position(&leg_risk(&key, sl), Some(price)).breached {
            return Ok(());
        }
        let book = self.positions(&leg.mode).await;
        let position =
            book.map(|b| leg_position(&b.body, &leg.symbol, &leg.exchange, &leg.product));
        let closed = self.inner.lock().closed_by_exit(&key, gen);
        match position {
            Ok(LegPosition::Missing) if !closed => Err(InTheWay::Unproven(format!(
                "Nothing was sent. An earlier stop-loss is still active for {} {}, and the price is already beyond it, so it would close the new position at once. Your broker's position book does not show whether the earlier position is closed. If it is, remove that stop first: with this contract and {} selected, press Edit SL (Edit Call SL or Edit Put SL for an option), then Clear SL. Then place the order again.",
                leg.symbol, leg.product, leg.product
            ))),
            Ok(LegPosition::Net(0) | LegPosition::Missing) => self.remove_old(leg, gen).await,
            Ok(LegPosition::Net(_)) if closed => Err(InTheWay::Unproven(format!(
                "Nothing was sent. The exit of your earlier position in {} {} has just filled, and the position book does not show that yet. The stop-loss of that position is still active and would close the new one at once. Please try again in a few seconds.",
                leg.symbol, leg.product
            ))),
            Ok(LegPosition::Net(_)) => Ok(()),
            Err(_) | Ok(LegPosition::Unreadable) => Err(InTheWay::Unproven(format!(
                "Nothing was sent. An earlier stop-loss is still active for {} {}, and the price is already beyond it. The position book could not be read just now, so OpenAlgo cannot tell whether that stop would close the new position at once. Please try again in a moment.",
                leg.symbol, leg.product
            ))),
        }
    }

    /// Remove a stop whose position is closed. Only when it is gone from the
    /// database too may an entry go out. One changed meanwhile is the
    /// trader's new one, and stays.
    async fn remove_old(&self, leg: &ExitLeg, gen: Gen) -> Result<(), InTheWay> {
        match self.clear(&leg.key(), gen, leg).await {
            Cleared::Yes => {
                tracing::info!(
                    "The scalping stop for {} was removed before a new entry: its position was closed",
                    leg.symbol
                );
                Ok(())
            }
            Cleared::No => Ok(()),
            Cleared::Failed => Err(InTheWay::NotRemoved(format!(
                "Nothing was sent. An earlier stop-loss is still active for {} {} and could not be removed just now, and the price is already beyond it, so it would close the new position at once. Try again. If it keeps happening, check that the disk has free space and restart OpenAlgo.",
                leg.symbol, leg.product
            ))),
        }
    }
}
