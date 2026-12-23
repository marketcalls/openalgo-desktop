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
//!
//! A broker may also cap the deeper books on each connection of its market
//! feed (`set_deep_room`, `Broker::feed_deep_room`): Upstox streams 30
//! levels for 50 instruments a connection and leaves the 51st where it was
//! without saying so (openalgo#2898). Counted in the same step.

use super::registry::Registry;
use super::WebSocketManager;
use crate::brokers::common::streaming::{DeepRoom, FeedMode, FeedRoom, FeedSubscription};
use std::collections::HashSet;

/// The broker session's limits, asked before the pool's room.
#[derive(Clone, Default)]
pub(super) struct Rooms {
    plan: Option<FeedRoom>,
    deep: Option<DeepRoom>,
}

impl WebSocketManager {
    /// The broker session's plan, or none (the default; a disconnect
    /// clears it).
    pub fn set_room(&self, room: Option<FeedRoom>) {
        self.rooms.lock().plan = room;
    }

    /// How many deeper books each connection carries, or no limit (the
    /// default; a disconnect clears it).
    pub fn set_deep_room(&self, room: Option<DeepRoom>) {
        self.rooms.lock().deep = room;
    }

    /// The session's limits, read once for a run of placements.
    pub(super) fn room_rule(&self) -> Rooms {
        self.rooms.lock().clone()
    }

    /// Whether the broker's limits take `s` now, counted as the registry
    /// stands; whoever would ask for `s` as a deeper book asks first, to
    /// serve it another way (`feed::bridge`).
    pub fn room_for(&self, s: &FeedSubscription) -> Result<(), String> {
        let usable = self.usable();
        let open = |c: usize| usable.get(c).copied().unwrap_or(true);
        let rooms = self.room_rule();
        let reg = self.registry.lock();
        refused_by_plan(&rooms, &reg, s, &open).map_or(Ok(()), Err)
    }
}

/// Why the broker's limits have no room for `s` as the registry stands:
/// `None` for an instrument the broker carries already, held or still
/// counted, unless `s` asks for a deeper book its connection has no room
/// for.
pub(super) fn refused_by_plan(
    rooms: &Rooms,
    reg: &Registry,
    s: &FeedSubscription,
    usable: &dyn Fn(usize) -> bool,
) -> Option<String> {
    if let Some(deep) = &rooms.deep {
        let conn = reg.place(s, usable);
        if conn.is_some_and(|c| !takes_book(deep, reg, s, c)) {
            return Some((deep.full)(s));
        }
    }
    let plan = rooms.plan.as_ref()?;
    if !reg.is_new(&s.instrument_key()) {
        return None;
    }
    plan(s, reg.occupancy())
}

/// Whether connection `conn` has room for the book `s` asks for: always for
/// one of the usual levels, or of an instrument that streams a deeper one
/// already.
fn takes_book(deep: &DeepRoom, reg: &Registry, s: &FeedSubscription, conn: usize) -> bool {
    if s.mode != FeedMode::Depth || s.depth <= deep.above {
        return true;
    }
    let books = reg.deeper_on(conn, deep.above);
    books.len() < deep.per_connection || books.contains(&s.instrument_key())
}

/// Why the plan has no room for all of `subs` together (an all-or-none
/// subscribe), counting each new instrument as placed in turn; an
/// instrument the broker still counts comes back without growing the
/// count. A deeper book its connection has no room for refuses too, each
/// judged as the registry stands.
pub(super) fn refused_by_plan_all(
    rooms: &Rooms,
    reg: &Registry,
    subs: &[FeedSubscription],
    usable: &dyn Fn(usize) -> bool,
) -> Option<String> {
    if let Some(deep) = &rooms.deep {
        let full = subs.iter().find(|s| {
            let conn = reg.place(s, usable);
            conn.is_some_and(|c| !takes_book(deep, reg, s, c))
        });
        if let Some(s) = full {
            return Some((deep.full)(s));
        }
    }
    let rule = rooms.plan.as_ref()?;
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
