//! The exit attempts in memory: read back from the legs' rows, kept as long
//! as they say something about a position (also without a stop), and the
//! page's entries noted in them.

use super::{
    session_start, ChildState, ExitAttempt, ExitChild, Inner, RiskMonitor, SentBy, SYNC_READS,
};
use crate::scalping::store::{ExitLeg, SlState};
use chrono::{DateTime, Utc};
use std::sync::Arc;

/// A leg's exit attempt and the leg itself: the stop may be gone.
pub(super) struct LegExit {
    pub leg: ExitLeg,
    pub attempt: ExitAttempt,
}

/// What reading the rows back found: legs whose exit orders could not be
/// read, with whether they have a stop, and legs whose orders were ended and
/// are to be saved again.
#[derive(Default)]
pub(super) struct Restored {
    unreadable: Vec<(ExitLeg, bool)>,
    ended: Vec<ExitLeg>,
}

/// An order the page placed and the broker accepted.
pub struct Entry<'a> {
    pub order_id: &'a str,
    pub action: &'a str,
    pub quantity: i64,
    pub sent_at: DateTime<Utc>,
}

/// Asks the order reconciler for a pass now.
pub type PassRequest = Arc<dyn Fn() + Send + Sync>;

impl RiskMonitor {
    /// How the monitor asks for the order book to be read soon (set once,
    /// by the app).
    pub fn set_pass_request(&self, ask: PassRequest) {
        let _ = self.pass_request.set(ask);
    }

    pub(super) fn ask_for_a_pass(&self) {
        if let Some(ask) = self.pass_request.get() {
            ask();
        }
    }

    /// The exit orders that say something about the position `leg` names:
    /// those of its own broker session (LOG-07). `Err`, in the trader's
    /// words, while orders of another session may still fill: they cannot be
    /// followed through this one, and one row holds one attempt.
    pub(super) fn record_of(&self, leg: &ExitLeg) -> Result<Option<ExitAttempt>, String> {
        let inner = self.inner.lock();
        let Some(held) = inner.attempts.get(&leg.key()) else {
            return Ok(None);
        };
        match held.leg.owner.refusal(Some(&leg.owner)) {
            None => Ok(Some(held.attempt.clone())),
            Some(_) if !held.attempt.working() => Ok(None),
            Some(_) => Err(format!(
                "Exit orders for {} sent through {} may still be open there, so nothing was sent. Check them at that broker.",
                leg.symbol,
                held.leg.owner.describe()
            )),
        }
    }

    /// Reads the exit attempts back from the rows this monitor does not hold
    /// one for: the one in memory is newer while it runs.
    pub(super) fn restore_attempts(&self, inner: &mut Inner, rows: &[SlState]) -> Restored {
        let mut found = Restored::default();
        for sl in rows {
            let leg = ExitLeg::of(sl);
            let key = leg.key();
            if inner.attempts.contains_key(&key) {
                continue;
            }
            let stored = sl.exit_attempt.as_deref().filter(|t| !t.trim().is_empty());
            match stored.map(serde_json::from_str::<ExitAttempt>).transpose() {
                Ok(attempt) => {
                    inner.broken.remove(&key);
                    let Some(attempt) = attempt.filter(|a| !a.children.is_empty()) else {
                        continue;
                    };
                    let (attempt, ended) = self.end_old_orders(attempt, &leg.symbol);
                    let leg = ExitLeg {
                        owner: attempt.owner.clone().unwrap_or(leg.owner),
                        ..leg
                    };
                    if ended {
                        found.ended.push(leg.clone());
                    }
                    inner.attempts.insert(key, LegExit { leg, attempt });
                }
                Err(e) => {
                    // Exit orders were sent and cannot be read back: never
                    // assume none (fail closed).
                    tracing::error!(
                        "Stored scalping exit orders for {} could not be read: {}",
                        leg.symbol,
                        e
                    );
                    if !sl.is_active || inner.broken.insert(key) {
                        found.unreadable.push((leg, sl.is_active));
                    }
                }
            }
        }
        inner.loaded = true;
        found
    }

    /// A day order from an earlier session cannot still be working (review
    /// P1-5); whether there was one.
    fn end_old_orders(&self, mut a: ExitAttempt, symbol: &str) -> (ExitAttempt, bool) {
        let now = self.clock.now();
        let before = a.clone();
        let since = session_start(now);
        let mut ended = false;
        for c in a.children.iter_mut().filter(|c| !c.terminal()) {
            if c.placed_at < since {
                c.state = ChildState::Dead;
                ended = true;
            }
        }
        if ended {
            tracing::warn!(
                "Scalping exit orders for {} from an earlier session were ended",
                symbol
            );
            a.note_change(Some(&before), now);
        }
        (a, ended)
    }

    /// What `restore_attempts` found and is not done under the lock: ended
    /// orders are saved, and the trader is told of unreadable ones.
    pub(super) async fn after_restore(&self, found: Restored) {
        for leg in found.ended {
            self.update_attempt(&leg, None, |_| {}).await;
        }
        for (leg, stop) in found.unreadable {
            let key = leg.key();
            let (what, next) = if stop {
                (
                    "Scalping stop for",
                    "No further exit is sent for it automatically. Check the position and the order book at the broker, then remove and set the stop again.",
                )
            } else {
                // No stop holds them, and none is there to remove.
                let ended = leg.clone();
                self.write_row(move |s| s.end_exit_attempt(&ended)).await;
                (
                    "Scalping position in",
                    "Check the position and the order book at the broker before you close it.",
                )
            };
            self.alert_once(
                &key,
                "unreadable",
                format!(
                    "{} {}: the exit orders sent for it earlier could not be read back. {}",
                    what, leg.symbol, next
                ),
            );
        }
    }

    /// The exit attempts are known: read back now unless a sync did. While
    /// no broker session runs the monitor, a sandbox Close still needs them.
    /// False when they could not be read.
    pub(super) async fn load_attempts(&self) -> bool {
        for _ in 0..SYNC_READS {
            if self.inner.lock().loaded {
                return true;
            }
            let Some(read) = self.read_stops().await else {
                return false;
            };
            let found = {
                let mut inner = self.inner.lock();
                if inner.clears != read.clears {
                    continue;
                }
                self.restore_attempts(&mut inner, &read.rows)
            };
            self.after_restore(found).await;
        }
        self.inner.lock().loaded
    }

    /// The page placed an order on a leg whose exit orders are still being
    /// followed: it is followed with them. One that sells what the stop
    /// protects counts at once, so the stop does not sell it too; one that
    /// adds counts once the order book shows its fill, so the stop saved for
    /// it protects it at once (web #2909 waits). An order sent before the
    /// first exit is in the position that exit was sent for, or in none we
    /// can tell.
    pub async fn entered(&self, leg: &ExitLeg, entry: Entry<'_>) {
        let held = {
            let inner = self.inner.lock();
            let known = inner.attempts.get(&leg.key());
            known
                .filter(|e| e.leg.owner.refusal(Some(&leg.owner)).is_none())
                .map(|e| e.leg.clone())
        };
        let Some(held) = held.filter(|_| !entry.order_id.is_empty()) else {
            return;
        };
        let child = ExitChild {
            order_id: Some(entry.order_id.to_string()),
            client_tag: None,
            action: entry.action.to_string(),
            qty: entry.quantity,
            filled: 0,
            state: ChildState::Working,
            placed_at: entry.sent_at,
            net_before: None,
            by: SentBy::Entry,
            change_refused: false,
        };
        self.update_attempt(&held, None, |slot| {
            let after = |a: &ExitAttempt| {
                let first = a.children.first();
                first.is_some_and(|c| c.placed_at <= entry.sent_at)
            };
            if let Some(a) = slot.as_mut().filter(|a| after(a)) {
                a.children.push(child);
            }
        })
        .await;
        self.ask_for_a_pass();
    }
}
