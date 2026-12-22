//! The connections of callers other than this computer that have not
//! authenticated yet: a small room of their own beside the main pool, so
//! strangers holding sockets open never use up the places of clients that
//! authenticated (pre-release review 2026-12-22, M1).
//!
//! Every new client passes through here, so a full room makes place
//! instead of refusing: the oldest connection of the address holding the
//! most leaves. A client that sends its key when it connects is out again
//! within moments, while strangers holding connections push out each
//! other. A room that refused when full would be easier to keep others out
//! of than the main pool was.

use crate::feed::registry::ClientId;
use std::collections::{BTreeMap, HashMap};
use std::net::IpAddr;
use tokio_util::sync::CancellationToken;

/// Connections one address may have waiting: several browser tabs and SDK
/// programs behind one router connecting at once, each for the moment
/// before it authenticates.
pub(super) const PER_ADDRESS: usize = 16;

struct Place {
    /// The address it counts under (`connection_key`); `None` for callers
    /// through a tunnel, who share one identity.
    holder: Option<IpAddr>,
    leave: CancellationToken,
}

/// The waiting connections, oldest first (client ids only grow).
pub(super) struct WaitingRoom {
    places: parking_lot::Mutex<BTreeMap<ClientId, Place>>,
    capacity: usize,
}

impl WaitingRoom {
    pub(super) fn new(capacity: usize) -> Self {
        Self {
            places: Default::default(),
            capacity: capacity.max(1),
        }
    }

    /// Give `id` a place, asking another connection to leave when `holder`
    /// or the room has no free one. The token is cancelled when `id` must
    /// make place itself.
    pub(super) fn enter(&self, id: ClientId, holder: Option<IpAddr>) -> CancellationToken {
        let leave = CancellationToken::new();
        let mut places = self.places.lock();
        if let Some(oldest) = self.in_the_way(&places, holder) {
            if let Some(p) = places.remove(&oldest) {
                p.leave.cancel();
            }
        }
        places.insert(
            id,
            Place {
                holder,
                leave: leave.clone(),
            },
        );
        leave
    }

    /// `id` authenticated or closed.
    pub(super) fn leave(&self, id: ClientId) {
        self.places.lock().remove(&id);
    }

    /// The connection that leaves before one more of `holder` comes in.
    fn in_the_way(
        &self,
        places: &BTreeMap<ClientId, Place>,
        holder: Option<IpAddr>,
    ) -> Option<ClientId> {
        let oldest_of = |h| {
            places
                .iter()
                .find(|(_, p)| p.holder == h)
                .map(|(id, _)| *id)
        };
        let mut held: HashMap<Option<IpAddr>, usize> = HashMap::new();
        for p in places.values() {
            *held.entry(p.holder).or_insert(0) += 1;
        }
        if holder.is_some() && held.get(&holder).is_some_and(|n| *n >= PER_ADDRESS) {
            return oldest_of(holder);
        }
        if places.len() < self.capacity {
            return None;
        }
        let most = held.values().max().copied()?;
        places
            .iter()
            .find(|(_, p)| held.get(&p.holder) == Some(&most))
            .map(|(id, _)| *id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn address(n: u8) -> Option<IpAddr> {
        Some(IpAddr::from([203, 0, 113, n]))
    }

    /// One address holds at most its share; its oldest connection leaves
    /// for its newest, and nobody else's does.
    #[test]
    fn an_address_makes_place_for_itself() {
        let room = WaitingRoom::new(64);
        let trader = room.enter(1, address(1));
        let held: Vec<_> = (2..2 + PER_ADDRESS as u64)
            .map(|id| room.enter(id, address(2)))
            .collect();
        assert!(held.iter().all(|t| !t.is_cancelled()));
        let newest = room.enter(100, address(2));
        assert!(held[0].is_cancelled(), "its oldest leaves");
        assert!(held[1..].iter().all(|t| !t.is_cancelled()));
        assert!(!newest.is_cancelled() && !trader.is_cancelled());
    }

    /// A full room takes the place from whoever holds the most, so a client
    /// with one connection keeps it however many a few strangers open, and
    /// one more client always gets in.
    #[test]
    fn a_full_room_takes_the_place_from_whoever_holds_the_most() {
        let room = WaitingRoom::new(64);
        let trader = room.enter(1, address(200));
        let mut id = 1;
        for _ in 0..50 {
            for stranger in 0..8 {
                id += 1;
                drop(room.enter(id, address(stranger)));
            }
        }
        assert!(!trader.is_cancelled());
        assert_eq!(room.places.lock().len(), 64);
        let another = room.enter(id + 1, address(201));
        assert!(!another.is_cancelled() && !trader.is_cancelled());
        room.leave(1);
        assert_eq!(room.places.lock().len(), 63);
    }

    /// Tunnel callers cannot be told apart: one group with no share of its
    /// own to exceed, which makes place first when it holds the most.
    #[test]
    fn tunnel_callers_are_one_group() {
        let room = WaitingRoom::new(8);
        let trader = room.enter(1, address(1));
        let tunnel: Vec<_> = (2..=8).map(|id| room.enter(id, None)).collect();
        assert!(tunnel.iter().all(|t| !t.is_cancelled()));
        let next = room.enter(9, address(2));
        assert!(tunnel[0].is_cancelled());
        assert!(!trader.is_cancelled() && !next.is_cancelled());
    }
}
