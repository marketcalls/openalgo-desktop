//! Stops that outlive their position. A position closed from the page (or
//! from anywhere else) left its stop behind, and that stop exited the next
//! position in the same contract, right after its entry when the price was
//! already beyond it.
//!
//! * After an accepted Close, `follow_close` reads the position book until
//!   it has shown the leg flat for `BOOK_LAG_GRACE_MS`, and clears the stop
//!   as an exit of its own would. A row that is missing or cannot be read
//!   proves nothing: the stop stays.
//! * Before an entry, `make_way` looks at the stop already on the leg. One
//!   the price is beyond, on a position the book shows closed, is removed
//!   first; where the book does not show whether the old position is
//!   closed, the entry is refused and the trader told what to do.
//!
//! Neither judges a stop of another account by this session's book (LOG-07),
//! nor a leg whose own exit orders still work: the exits and the reconciler
//! follow those.

use super::{
    leg_position, leg_risk, run_mode, slkey, ExitAttempt, Gen, Inner, LegPosition, RiskMonitor,
    BOOK_LAG_GRACE_MS,
};
use crate::risk::evaluate_position;
use crate::scalping::store::{SlState, MODE_LIVE};
use crate::services::live_owner::LiveOwner;
use crate::strategy::dispatch::Book;
use chrono::{DateTime, Utc};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

/// How often a closed leg's position book is read, and for how long at
/// most: a broker that drops closed rows never shows it flat.
const FOLLOW_EVERY: Duration = Duration::from_secs(10);
const FOLLOW_FOR_MS: i64 = 180_000;

/// Longest wait for the position book, and for a price.
const BOOK_WAIT: Duration = Duration::from_secs(5);
const PRICE_WAIT: Duration = Duration::from_secs(2);

/// A price older than this is asked for again.
const PRICE_FRESH_MS: i64 = 10_000;

/// Legs closed and entered from the page, bounded by the managed legs.
#[derive(Default)]
pub(super) struct Closes {
    followed: HashMap<String, Followed>,
    /// The follower runs.
    following: bool,
    /// When an entry last went out on a leg that has a stop.
    entered: HashMap<String, DateTime<Utc>>,
}

/// A leg whose Close was accepted, for the stop it had then.
struct Followed {
    gen: Gen,
    until: DateTime<Utc>,
    /// When the book first showed no quantity, without a break since.
    flat_since: Option<DateTime<Utc>>,
}

impl Closes {
    pub(super) fn prune(&mut self, managed: impl Fn(&String) -> bool) {
        self.followed.retain(|k, _| managed(k));
        self.entered.retain(|k, _| managed(k));
    }

    pub(super) fn len(&self) -> usize {
        self.followed.len() + self.entered.len()
    }

    /// The monitor stopped and its follower with it.
    pub(super) fn end(&mut self) {
        *self = Self::default();
    }
}

/// Why an entry on a leg with an old stop is not sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InTheWay {
    /// The book does not show whether the old position is closed.
    Unproven(String),
    /// The old stop could not be removed.
    NotRemoved(String),
}

impl Inner {
    /// Fold one read of `mode`'s position book into the legs followed in
    /// it; those now flat for long enough.
    fn fold_closed(
        &mut self,
        mode: &str,
        book: Option<&Value>,
        now: DateTime<Utc>,
    ) -> Vec<(String, Gen, SlState)> {
        let mut flat = Vec::new();
        let (states, attempts, inflight) = (&self.states, &self.attempts, &self.inflight);
        self.closes.followed.retain(|key, f| {
            let Some(leg) = states.get(key).filter(|l| l.gen == f.gen) else {
                return false;
            };
            if leg.sl.mode != mode {
                return true;
            }
            let sl = &leg.sl;
            let zero = book.is_some_and(|b| {
                leg_position(b, &sl.symbol, &sl.exchange, &sl.product) == LegPosition::Net(0)
            });
            let exiting =
                inflight.contains(key) || attempts.get(key).is_some_and(ExitAttempt::working);
            if !zero || exiting {
                f.flat_since = None;
                return now < f.until;
            }
            let since = *f.flat_since.get_or_insert(now);
            if (now - since).num_milliseconds() < BOOK_LAG_GRACE_MS {
                return true;
            }
            flat.push((key.clone(), f.gen, sl.clone()));
            false
        });
        flat
    }

    /// The old stop an entry on `key` has to look at: one installed for a
    /// while, with no entry since that the book may not show yet, and no
    /// exit under way.
    fn old_stop(&self, key: &str, now: DateTime<Utc>) -> Option<(Gen, SlState, Option<f64>)> {
        let settled = |t: DateTime<Utc>| (now - t).num_milliseconds() >= BOOK_LAG_GRACE_MS;
        let leg = self.states.get(key)?;
        let entered = self.closes.entered.get(key).copied();
        let exiting =
            self.inflight.contains(key) || self.attempts.get(key).is_some_and(ExitAttempt::working);
        if exiting || !settled(leg.since) || !entered.is_none_or(settled) {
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
    /// The page's Close of these contracts was accepted: follow their legs
    /// in `mode` until the position book shows them flat.
    pub fn follow_close(self: &Arc<Self>, mode: &str, closed: impl Fn(&SlState) -> bool) {
        if !self.is_running() {
            return;
        }
        let until = self.clock.now() + chrono::Duration::milliseconds(FOLLOW_FOR_MS);
        let start = {
            let mut guard = self.inner.lock();
            let inner = &mut *guard;
            for (key, leg) in &inner.states {
                if leg.sl.mode == mode && closed(&leg.sl) {
                    let followed = Followed {
                        gen: leg.gen,
                        until,
                        flat_since: None,
                    };
                    inner.closes.followed.insert(key.clone(), followed);
                }
            }
            let start = !inner.closes.followed.is_empty() && !inner.closes.following;
            inner.closes.following |= start;
            start
        };
        if start {
            self.spawn(self.clone().follow());
        }
    }

    /// An entry goes out on this leg: a book that shows it flat now may not
    /// show the entry yet, and its stop protects the new position.
    pub fn note_entry(&self, mode: &str, symbol: &str, exchange: &str, product: &str) {
        let key = slkey(mode, symbol, exchange, product);
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        inner.closes.followed.remove(&key);
        if inner.states.contains_key(&key) {
            inner.closes.entered.insert(key, now);
        }
    }

    /// The follower: one owned task, until no closed leg is left or
    /// OpenAlgo closes (a quit waits for the monitor's tasks).
    async fn follow(self: Arc<Self>) {
        loop {
            tokio::select! {
                _ = self.closing.cancelled() => return,
                _ = tokio::time::sleep(FOLLOW_EVERY) => {}
            }
            let modes: Vec<String> = {
                let mut inner = self.inner.lock();
                let mut modes: Vec<String> = inner
                    .closes
                    .followed
                    .keys()
                    .filter_map(|k| inner.states.get(k).map(|l| l.sl.mode.clone()))
                    .collect();
                modes.sort();
                modes.dedup();
                if modes.is_empty() {
                    inner.closes.followed.clear();
                    inner.closes.following = false;
                    return;
                }
                modes
            };
            for mode in modes {
                let owner = LiveOwner::active(self.gateway.as_ref());
                let book = self.positions(&mode).await;
                let same = owner == LiveOwner::active(self.gateway.as_ref());
                let flat = {
                    let now = self.clock.now();
                    let book = book.as_ref().filter(|_| same);
                    self.inner.lock().fold_closed(&mode, book, now)
                };
                for (key, gen, sl) in flat {
                    if self.elsewhere(&sl) {
                        continue;
                    }
                    if self.clear(&key, gen, &sl).await {
                        tracing::info!(
                            "The scalping stop for {} was removed: its position was closed",
                            sl.symbol
                        );
                    }
                }
            }
        }
    }

    /// `mode`'s position book, `None` when it could not be read in time.
    async fn positions(&self, mode: &str) -> Option<Value> {
        let read = self.gateway.book(run_mode(mode), Book::Positions);
        match tokio::time::timeout(BOOK_WAIT, read).await {
            Ok(Ok(book)) => Some(book),
            _ => None,
        }
    }

    /// A Live stop set on another broker or account than the one connected
    /// now: this session's book says nothing about its position.
    fn elsewhere(&self, sl: &SlState) -> bool {
        let active = LiveOwner::active(self.gateway.as_ref());
        sl.mode == MODE_LIVE && sl.owner.refusal(active.as_ref()).is_some()
    }

    /// Before an entry on this leg: remove a stop left from a position that
    /// is closed, when the price is already beyond it and it would exit the
    /// new position at once. An open position keeps its stop, and so does a
    /// stop the price has not reached (one set before its entry).
    pub async fn make_way(
        &self,
        mode: &str,
        symbol: &str,
        exchange: &str,
        product: &str,
    ) -> Result<(), InTheWay> {
        let key = slkey(mode, symbol, exchange, product);
        let old = self.inner.lock().old_stop(&key, self.clock.now());
        let Some((gen, sl, price)) = old else {
            return Ok(());
        };
        if self.elsewhere(&sl) {
            return Ok(());
        }
        let price = match price {
            Some(p) => p,
            None => {
                let asked = self.gateway.ltp(symbol, exchange);
                match tokio::time::timeout(PRICE_WAIT, asked).await {
                    Ok(Ok(p)) => p,
                    // Nothing says that the stop would be hit.
                    _ => return Ok(()),
                }
            }
        };
        if !evaluate_position(&leg_risk(&key, &sl), Some(price)).breached {
            return Ok(());
        }
        let book = self.positions(mode).await;
        match book.map(|b| leg_position(&b, symbol, exchange, product)) {
            Some(LegPosition::Net(0)) => self.remove_old(&key, gen, &sl).await,
            Some(LegPosition::Net(_)) => Ok(()),
            _ => Err(InTheWay::Unproven(format!(
                "Nothing was sent. An earlier stop-loss is still active for {} {}, and the price is already beyond it, so it would close the new position at once. Your broker's position book does not show whether the earlier position is closed. If it is, remove that stop first: with this contract and {} selected, press Edit SL (Edit Call SL or Edit Put SL for an option), then Clear SL. Then place the order again.",
                symbol, product, product
            ))),
        }
    }

    /// Remove a stop whose position the book shows closed: its row first,
    /// then the leg, by reading the stops again. Only when both are done may
    /// an entry go out.
    async fn remove_old(&self, key: &str, gen: Gen, sl: &SlState) -> Result<(), InTheWay> {
        let store = self.store.clone();
        let deleted = tokio::task::spawn_blocking(move || store.delete_sl_exact(gen.0, gen.1))
            .await
            .map_err(|e| crate::error::AppError::Internal(e.to_string()))
            .and_then(|d| d);
        let removed = match &deleted {
            Ok(_) => self.reread().await,
            Err(e) => {
                tracing::error!("Scalping stop for {} not removed: {}", sl.symbol, e);
                false
            }
        };
        let still = self.inner.lock().states.get(key).map(|l| l.gen) == Some(gen);
        if !removed || still {
            return Err(InTheWay::NotRemoved(format!(
                "Nothing was sent. An earlier stop-loss is still active for {} {} and could not be removed just now, and the price is already beyond it, so it would close the new position at once. Try again. If it keeps happening, check that the disk has free space and restart OpenAlgo.",
                sl.symbol, sl.product
            )));
        }
        tracing::info!(
            "The scalping stop for {} was removed before a new entry: its position was closed",
            sl.symbol
        );
        self.watch_wanted.notify_one();
        self.emit_cleared(sl).await;
        Ok(())
    }

    /// Tell the terminal that a stop is gone.
    async fn emit_cleared(&self, sl: &SlState) {
        let payload = serde_json::json!({
            "symbol": sl.symbol,
            "exchange": sl.exchange,
            "product": sl.product,
            "cleared": true,
        });
        self.ui.emit(super::SL_UPDATE_EVENT, payload).await;
    }
}
