//! The monitor's writes to a leg's row: its exit attempt and its trailed
//! stop. Each is written on the blocking pool, after the monitor's lock is
//! released and never awaited by the tick that called for it (PROD-REL-02):
//! a busy database (another writer, no free pooled connection) holds
//! neither the ticks nor another leg's breach. A leg's writes of one kind
//! take turns under that leg's writer lock (`LegWriters`), so the row ends
//! as memory has it.

use super::{update_payload, ExitAttempt, Gen, LegExit, RiskMonitor, SL_UPDATE_EVENT};
use crate::scalping::store::{ExitLeg, Store};
use std::sync::atomic::Ordering;
use std::sync::Arc;

/// The locks that order one leg's writes, a kind apart from the other so
/// a trail save never delays an exit's.
#[derive(Default)]
pub(super) struct LegWriters {
    pub(super) attempt: tokio::sync::Mutex<()>,
    trail: tokio::sync::Mutex<()>,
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

    /// Save the leg's trailed stop (`RiskMonitor::save_trail`).
    pub(super) async fn run(self, key: String, gen: Gen, emit: bool) {
        self.0.save_trail(&key, gen, emit).await;
    }
}

impl Drop for TrailSave {
    fn drop(&mut self) {
        self.0.trail_saves.fetch_sub(1, Ordering::SeqCst);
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
    /// must still be there (an order of that stop). Answers the attempt as
    /// it now stands and whether the row was written (memory has the change
    /// either way).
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
            let (slot, had) = {
                let mut inner = self.inner.lock();
                let mut slot = inner.attempts.get(&key).map(|e| e.attempt.clone());
                let had = slot.is_some();
                change(&mut slot);
                let slot = slot.filter(|a| !a.children.is_empty());
                if let Some(attempt) = slot.clone() {
                    let leg = leg.clone();
                    inner.attempts.insert(key.clone(), LegExit { leg, attempt });
                }
                (slot, had)
            };
            let saved = match (&slot, had) {
                (Some(a), _) => self.persist_attempt(leg, stop, a).await,
                (None, true) => self.end_attempt(&key, leg).await,
                (None, false) => Saved::Yes,
            };
            (slot, saved)
        };
        if slot.is_none() {
            // Nothing of a leg without a stop is kept past its orders.
            self.inner.lock().prune();
        }
        (slot, saved)
    }

    /// An attempt is over: gone from the row, then from memory in the hold
    /// that tells a sync reading the rows to read again (`install`), or it
    /// would bring the attempt back. One the row could not lose is forgotten
    /// here all the same and read back at the next start.
    async fn end_attempt(&self, key: &str, leg: &ExitLeg) -> Saved {
        let ended = {
            let leg = leg.clone();
            self.write_row(move |s| s.end_exit_attempt(&leg)).await
        };
        let mut inner = self.inner.lock();
        inner.attempts.remove(key);
        inner.clears += 1;
        inner.moves += 1;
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
    /// it, and nothing for a stop replaced or cleared meanwhile.
    async fn save_trail(&self, key: &str, gen: Gen, emit: bool) {
        let writers = self.writers(key);
        let _turn = writers.trail.lock().await;
        let newest = self
            .inner
            .lock()
            .states
            .get(key)
            .filter(|l| l.gen == gen)
            .map(|l| l.sl.clone());
        let Some(sl) = newest else {
            return;
        };
        let (store, row) = (self.store.clone(), sl.clone());
        match tokio::task::spawn_blocking(move || store.update_trail(&row)).await {
            Ok(Ok(())) => {}
            Ok(Err(e)) => tracing::debug!("Trailing stop for {} not saved: {}", sl.symbol, e),
            Err(e) => tracing::debug!("Trailing stop for {} not saved: {}", sl.symbol, e),
        }
        if emit {
            self.ui.emit(SL_UPDATE_EVENT, update_payload(&sl)).await;
        }
    }
}
