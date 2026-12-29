//! The monitor's writes to a leg's row: its exit attempt and its trailed
//! stop. Each is written on the blocking pool, after the monitor's lock is
//! released and never awaited by the tick that called for it (PROD-REL-02):
//! a busy database (another writer, no free pooled connection) holds
//! neither the ticks nor another leg's breach. A leg's writes of one kind
//! take turns under that leg's writer lock (`LegWriters`), so the row ends
//! as memory has it. A trailing move is never left unwritten: one inside
//! the time between two writes is written when that is over (`save_owed`),
//! and what is left when the monitor stops is written then (`save_trails`).

use super::{
    slkey, update_payload, ExitAttempt, ExitChild, Gen, LegExit, RiskMonitor, PERSIST_THROTTLE_MS,
    SL_UPDATE_EVENT,
};
use crate::scalping::store::{ExitLeg, SlState, Store};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

/// What trailing moves on a stop: its level and the best prices seen.
pub(super) type Trail = (Option<f64>, Option<f64>, Option<f64>);

pub(super) fn trail(sl: &SlState) -> Trail {
    (sl.current_sl, sl.highest_price, sl.lowest_price)
}

/// Longest wait for the last trailing moves to be written when the monitor
/// stops: a sign-out waits for it.
const LAST_SAVES: Duration = Duration::from_secs(5);

/// The locks that order one leg's writes, a kind apart from the other so
/// a trail save never delays an exit's.
#[derive(Default)]
pub(super) struct LegWriters {
    pub(super) attempt: tokio::sync::Mutex<()>,
    /// Held by the write itself until it has ended: one whose task was
    /// aborted still writes, and a later one must not go before it.
    trail: Arc<tokio::sync::Mutex<()>>,
}

/// Whether an exit attempt reached the leg's row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Saved {
    Yes,
    /// The stop it was for was removed meanwhile.
    StopGone,
    Failed,
}

/// A trail save in flight, counted until it ends, aborted or not
/// (`RiskMonitor::wait_idle`).
pub(super) struct TrailSave(Arc<RiskMonitor>);

impl TrailSave {
    pub(super) fn new(monitor: Arc<RiskMonitor>) -> Self {
        monitor.trail_saves.fetch_add(1, Ordering::SeqCst);
        Self(monitor)
    }

    /// Save the leg's trailed stop (`RiskMonitor::save_trail`); one that
    /// could not be written is tried again.
    pub(super) async fn run(self, key: String, gen: Gen, emit: bool) {
        if self.0.save_trail(&key, gen, emit).await {
            return;
        }
        if self.0.inner.lock().owed.insert(key.clone()) {
            let again = self.0.clone().save_owed(key, PERSIST_THROTTLE_MS);
            self.0.spawn(again);
        }
    }
}

impl Drop for TrailSave {
    fn drop(&mut self) {
        self.0.trail_saves.fetch_sub(1, Ordering::SeqCst);
        self.0.ended.notify_waiters();
    }
}

impl RiskMonitor {
    /// The locks that order one leg's writes (kept while anyone holds or
    /// awaits them; pruned with the leg).
    pub(super) fn writers(&self, key: &str) -> Arc<LegWriters> {
        self.inner
            .lock()
            .writers
            .entry(key.to_string())
            .or_default()
            .clone()
    }

    /// Change a leg's attempt in memory and write it to the leg's row, in
    /// turn with every other change of that leg's attempt, so two writers (a
    /// reconcile pass folding fills, an exit adding an order, the trader's
    /// "not placed", a restored attempt saved again) never overwrite each
    /// other's orders: the row always ends as memory has it. The turn is
    /// the leg's writer lock, never the monitor's. An attempt left without
    /// orders is over and leaves the row. `stop` names the row whose stop
    /// must still be there (an order of that stop). When an order ended is
    /// noted here for all of them (`ExitAttempt::note_change`). Answers the
    /// attempt as it now stands and whether the row was written (memory has
    /// the change either way).
    pub(super) async fn update_attempt(
        &self,
        leg: &ExitLeg,
        stop: Option<i64>,
        change: impl FnOnce(&mut Option<ExitAttempt>),
    ) -> (Option<ExitAttempt>, Saved) {
        let key = leg.key();
        let (slot, saved) = {
            let writers = self.writers(&key);
            let _turn = writers.attempt.lock().await;
            let (slot, before) = {
                let now = self.clock.now();
                let mut inner = self.inner.lock();
                let before = inner.attempts.get(&key).map(|e| e.attempt.clone());
                let mut slot = before.clone();
                change(&mut slot);
                let mut slot = slot.filter(|a| !a.children.is_empty());
                if let Some(attempt) = &mut slot {
                    if attempt.note_change(before.as_ref(), now) {
                        inner.reads.traded(&leg.symbol, &leg.exchange, now);
                    }
                    let (leg, attempt) = (leg.clone(), attempt.clone());
                    inner.attempts.insert(key.clone(), LegExit { leg, attempt });
                }
                (slot, before)
            };
            let over = before.filter(|b| slot.as_ref().is_none_or(|a| a.id != b.id));
            if let Some(over) = &over {
                self.keep_numbers(leg, over.children.clone()).await;
            }
            let saved = match (&slot, over) {
                (Some(a), _) => self.persist_attempt(leg, stop, a).await,
                (None, Some(over)) => self.end_attempt(leg, &over).await,
                (None, None) => Saved::Yes,
            };
            (slot, saved)
        };
        if slot.is_none() {
            // Nothing of a leg without a stop is kept past its orders.
            let now = self.clock.now();
            self.inner.lock().prune(now);
        }
        (slot, saved)
    }

    /// The record with these orders goes: their numbers stay, so that none of
    /// them is taken for a later order whose answer was lost
    /// (`unconfirmed::keep_ended`).
    pub(super) async fn keep_numbers(&self, leg: &ExitLeg, mut orders: Vec<ExitChild>) {
        orders.retain(|c| c.order_id.is_some());
        if !orders.is_empty() {
            let (leg, now) = (leg.clone(), self.clock.now());
            self.write_row(move |s| s.keep_ended(&leg, &orders, now))
                .await;
        }
    }

    /// The attempt `over` is over: gone from the row, then from memory in the
    /// hold that tells a sync reading the rows to read again (`install`), or
    /// it would bring the attempt back. One the row could not lose is
    /// forgotten here all the same and read back at the next start.
    async fn end_attempt(&self, leg: &ExitLeg, over: &ExitAttempt) -> Saved {
        let ended = {
            let leg = leg.clone();
            self.write_row(move |s| s.end_exit_attempt(&leg)).await
        };
        let (key, now) = (leg.key(), self.clock.now());
        let mut inner = self.inner.lock();
        inner.attempts.remove(&key);
        inner.clears += 1;
        inner.moves += 1;
        if over.took() {
            inner.note_closed(&key, now);
        }
        ended.map_or(Saved::Failed, |()| Saved::Yes)
    }

    /// Write a leg's attempt to its row; on anything but `Yes` no further
    /// exit order is sent for it.
    async fn persist_attempt(&self, leg: &ExitLeg, stop: Option<i64>, a: &ExitAttempt) -> Saved {
        let Some(text) = a.to_json() else {
            tracing::error!("Scalping exit orders for a leg could not be encoded");
            return Saved::Failed;
        };
        let leg = leg.clone();
        let written = self
            .write_row(move |s| match stop {
                Some(row) => s.set_exit_attempt(row, Some(&text)),
                None => s.keep_exit_attempt(&leg, &text).map(|()| true),
            })
            .await;
        match written {
            Some(true) => Saved::Yes,
            Some(false) => Saved::StopGone,
            None => Saved::Failed,
        }
    }

    /// A write of a leg's exit orders on the blocking pool; `None`, and
    /// logged, when it failed.
    pub(super) async fn write_row<T: Send + 'static>(
        &self,
        write: impl FnOnce(&Store) -> crate::error::Result<T> + Send + 'static,
    ) -> Option<T> {
        let store = self.store.clone();
        let written = tokio::task::spawn_blocking(move || write(&store)).await;
        match written
            .map_err(|e| e.to_string())
            .and_then(|w| w.map_err(|e| e.to_string()))
        {
            Ok(t) => Some(t),
            Err(e) => {
                tracing::error!("Scalping exit orders for a leg could not be saved: {}", e);
                None
            }
        }
    }

    /// Save a leg's trailed stop as memory has it when its turn comes, then
    /// push it to the terminal when `emit`. A later move may have overtaken
    /// the one that asked: the newest is written, never an older one over
    /// it, and nothing for a stop replaced or cleared meanwhile, in memory
    /// or in its row. False when the row could not be written.
    async fn save_trail(&self, key: &str, gen: Gen, emit: bool) -> bool {
        let turn = self.writers(key).trail.clone().lock_owned().await;
        let newest = self
            .inner
            .lock()
            .states
            .get(key)
            .filter(|l| l.gen == gen && trail(&l.sl) != l.saved)
            .map(|l| l.sl.clone());
        let Some(sl) = newest else {
            return true;
        };
        let (store, row) = (self.store.clone(), sl.clone());
        let written = tokio::task::spawn_blocking(move || {
            let _turn = turn;
            store.update_trail(&row)
        })
        .await
        .map_err(|e| e.to_string())
        .and_then(|w| w.map_err(|e| e.to_string()));
        match &written {
            Ok(true) => {
                let mut inner = self.inner.lock();
                if let Some(leg) = inner.states.get_mut(key).filter(|l| l.gen == gen) {
                    leg.saved = trail(&sl);
                }
            }
            // The trader changed or removed the stop meanwhile: the page
            // has that stop, not this one.
            Ok(false) => return true,
            Err(e) => tracing::debug!("Trailing stop for {} not saved yet: {}", sl.symbol, e),
        }
        if emit {
            self.ui.emit(SL_UPDATE_EVENT, update_payload(&sl)).await;
        }
        written.is_ok()
    }

    /// Save and push, after `wait` milliseconds, what trailing moved since
    /// the leg's last save, and again until it is written. At once when
    /// OpenAlgo closes. One such task per leg (`Inner::owed`), so it saves
    /// the stop as it is then: a version the trader saved during the wait
    /// has no task of its own.
    pub(super) async fn save_owed(self: Arc<Self>, key: String, wait: i64) {
        let mut wait = Duration::from_millis(wait.max(0).unsigned_abs());
        loop {
            let closing = tokio::select! {
                _ = self.closing.cancelled() => true,
                _ = tokio::time::sleep(wait) => false,
            };
            let _saving = TrailSave::new(self.clone());
            let gen = {
                let now = self.clock.now();
                let mut inner = self.inner.lock();
                // From here on a move owes a save of its own.
                inner.owed.remove(&key);
                let Some(gen) = inner.states.get(&key).map(|l| l.gen) else {
                    return;
                };
                inner.last_persist.insert(key.clone(), now);
                inner.last_emit.insert(key.clone(), now);
                gen
            };
            if self.save_trail(&key, gen, true).await || closing {
                return;
            }
            if !self.inner.lock().owed.insert(key.clone()) {
                return;
            }
            wait = Duration::from_millis(PERSIST_THROTTLE_MS.unsigned_abs());
        }
    }

    /// Write every trailing move not written yet (the monitor stops). What
    /// cannot be written in time is lost with the leg: the next start has
    /// the level saved before.
    pub(super) async fn save_trails(&self) {
        let unsaved: Vec<(String, Gen)> = {
            let inner = self.inner.lock();
            let moved = inner.states.iter().filter(|(_, l)| trail(&l.sl) != l.saved);
            moved.map(|(k, l)| (k.clone(), l.gen)).collect()
        };
        let saves = async {
            for (key, gen) in &unsaved {
                if !self.save_trail(key, *gen, false).await {
                    tracing::warn!("The last trailing move of a scalping stop was not saved");
                }
            }
        };
        if tokio::time::timeout(LAST_SAVES, saves).await.is_err() {
            tracing::warn!("The last trailing moves of the scalping stops were not all saved");
        }
    }

    /// This leg's stop with a trailing move its row may not have yet, so a
    /// change of the stop is made on the level enforced now. Asked once the
    /// change holds the database (`Store::upsert_trailed_sl`): it may have
    /// waited for it while the price moved the stop on.
    pub fn trailed(
        &self,
        mode: &str,
        symbol: &str,
        exchange: &str,
        product: &str,
    ) -> Option<SlState> {
        let inner = self.inner.lock();
        let leg = inner.states.get(&slkey(mode, symbol, exchange, product))?;
        (trail(&leg.sl) != leg.saved).then(|| leg.sl.clone())
    }
}
