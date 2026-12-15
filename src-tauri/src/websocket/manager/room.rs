//! The broker's plan as a limit on what the manager carries (web
//! `fyers_plan_limits.py`, openalgo#2735): Fyers streams at most 100
//! symbols per user on Standard and 5,000 on Prime, and past that took a
//! subscribe and streamed nothing. The broker session sets its rule
//! (`set_room`, `Broker::feed_room`); the manager asks it for each
//! instrument the broker does not carry yet, with the registry locked, so
//! two consumers subscribing at once never pass the plan between them.
//! What the broker still counts after an unsubscribe is counted too
//! (`Registry::occupancy`). The rule answers before the pool's own room,
//! so a trader reads the plan's words, not the pool's.

use super::registry::Registry;
use super::WebSocketManager;
use crate::brokers::common::streaming::{FeedRoom, FeedSubscription};
use std::collections::HashSet;

impl WebSocketManager {
    /// The broker session's plan, or none (the default; a disconnect
    /// clears it).
    pub fn set_room(&self, room: Option<FeedRoom>) {
        *self.room.lock() = room;
    }

    /// The plan's rule, read once for a run of placements.
    pub(super) fn room_rule(&self) -> Option<FeedRoom> {
        self.room.lock().clone()
    }

    /// Whether the plan takes `s` now, counted as the registry stands; a
    /// broker that will be asked to carry `s` on its deeper-book socket
    /// asks first, to serve it another way (`feed::bridge`).
    pub fn room_for(&self, s: &FeedSubscription) -> Result<(), String> {
        let rule = self.room_rule();
        let reg = self.registry.lock();
        refused_by_plan(rule.as_ref(), &reg, s).map_or(Ok(()), Err)
    }
}

/// Why the plan has no room for `s` as the registry stands: `None` for an
/// instrument the broker carries already, held or still counted.
pub(super) fn refused_by_plan(
    rule: Option<&FeedRoom>,
    reg: &Registry,
    s: &FeedSubscription,
) -> Option<String> {
    let rule = rule?;
    if !reg.is_new(&s.instrument_key()) {
        return None;
    }
    rule(s, reg.occupancy())
}

/// Why the plan has no room for all of `subs` together (an all-or-none
/// subscribe), counting each new instrument as placed in turn; an
/// instrument the broker still counts comes back without growing the
/// count.
pub(super) fn refused_by_plan_all(
    rule: Option<&FeedRoom>,
    reg: &Registry,
    subs: &[FeedSubscription],
) -> Option<String> {
    let rule = rule?;
    let mut count = reg.occupancy();
    let mut seen = HashSet::new();
    for s in subs {
        let key = s.instrument_key();
        if reg.entries.contains_key(&key) || !seen.insert(key.clone()) {
            continue;
        }
        if !reg.is_new(&key) {
            count.held += 1;
            count.lingering = count.lingering.saturating_sub(1);
            continue;
        }
        if let Some(why) = rule(s, count) {
            return Some(why);
        }
        count.held += 1;
    }
    None
}

/// The plan's refusals of one call, logged once (web `drain_refused`: one
/// summary per burst rather than a line per symbol).
#[derive(Default)]
pub(super) struct Refusals {
    names: Vec<String>,
    first: Option<String>,
    /// Instruments held once the call placed what it could.
    pub(super) held: usize,
}

impl Refusals {
    pub(super) fn note(&mut self, s: &FeedSubscription, why: &str) {
        self.names.push(format!("{}:{}", s.exchange, s.symbol));
        self.first.get_or_insert_with(|| why.to_string());
    }

    pub(super) fn log(self) {
        let Some(first) = self.first else {
            return;
        };
        tracing::warn!(
            "Market data plan limit: kept {} instruments, refused {}: {}. {}",
            self.held,
            self.names.len(),
            self.names.join(", "),
            first
        );
    }
}

#[cfg(test)]
mod tests;
