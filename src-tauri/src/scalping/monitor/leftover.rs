//! A stop left from a position that is closed, met by a new entry in the
//! same contract: it exited the new position right after its entry when the
//! price was already beyond it. (A Close, or an exit, that closes the
//! position takes the stop with it: `reconcile`. This is for a position
//! closed elsewhere.)
//!
//! Before an entry, `make_way` looks at the stop already on the leg. One the
//! price is beyond, on a position the book shows closed, is removed first;
//! where the book does not show whether the old position is closed, the
//! entry is refused and the trader told what to do.
//!
//! It does not judge a stop of another account by this session's book
//! (LOG-07), nor a leg whose own exit orders still work: the exits and the
//! reconciler follow those.

use super::{
    leg_position, leg_risk, slkey, Gen, Inner, LegPosition, RiskMonitor, BOOK_LAG_GRACE_MS,
};
use crate::risk::evaluate_position;
use crate::scalping::store::{SlState, MODE_LIVE};
use crate::services::live_owner::LiveOwner;
use chrono::{DateTime, Utc};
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

impl Inner {
    /// Someone sends for the leg, or an exit order of it may still fill.
    fn exiting(&self, key: &str) -> bool {
        self.inflight.contains_key(key)
            || self.attempts.get(key).is_some_and(|e| e.attempt.working())
    }

    /// The old stop an entry on `key` has to look at: one installed for a
    /// while, with no entry since that the book may not show yet, and no
    /// exit under way.
    fn old_stop(&self, key: &str, now: DateTime<Utc>) -> Option<(Gen, SlState, Option<f64>)> {
        let settled = |t: DateTime<Utc>| (now - t).num_milliseconds() >= BOOK_LAG_GRACE_MS;
        let leg = self.states.get(key)?;
        let entered = self.entered.get(key).copied();
        if self.exiting(key) || !settled(leg.since) || !entered.is_none_or(settled) {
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
    /// An entry goes out on this leg: a book that shows it flat now may not
    /// show the entry yet, and its stop protects the new position.
    pub fn note_entry(&self, mode: &str, symbol: &str, exchange: &str, product: &str) {
        let key = slkey(mode, symbol, exchange, product);
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        if inner.states.contains_key(&key) {
            inner.entered.insert(key, now);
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
        match book.map(|b| leg_position(&b.body, symbol, exchange, product)) {
            Ok(LegPosition::Net(0)) => self.remove_old(&key, gen, &sl).await,
            Ok(LegPosition::Net(_)) => Ok(()),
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
