//! When each order of a destination's book was first read. An order that was
//! in a book before another one was sent is not that other one, whatever it
//! looks like: a broker that shows no client tag gives two orders of the same
//! contract, side and size nothing else to tell them apart by.

use super::{slot, BookSnapshot};
use crate::strategy::dispatch::RunMode;
use chrono::{DateTime, Utc};
use std::collections::HashMap;
use std::sync::Arc;

/// Order ids, each with the end of the first read that showed it.
pub(super) type SeenAt = Arc<HashMap<String, DateTime<Utc>>>;

/// The orders of the last book read, per destination. Bounded by that book: an
/// order it does not show any more is forgotten.
#[derive(Default)]
pub(super) struct FirstSeen([SeenAt; 2]);

impl BookSnapshot {
    /// Notes the orders of this read in `first`, and keeps since when each of
    /// them is known.
    pub(super) fn noted_in(mut self, first: &mut FirstSeen, mode: RunMode) -> Self {
        let before = &mut first.0[slot(mode)];
        let since = |id: &String| before.get(id).copied().unwrap_or(self.read_at);
        let ids = self.rows.iter().map(|r| &r.order_id);
        let now: SeenAt = Arc::new(ids.map(|id| (id.clone(), since(id))).collect());
        *before = now.clone();
        self.seen = now;
        self
    }

    /// Whether a read that ended before `at` showed this order already. Only
    /// an owner that notes the time of an order before it sends it can say by
    /// this that the two are not the same.
    pub fn seen_before(&self, order_id: &str, at: DateTime<Utc>) -> bool {
        self.seen.get(order_id).is_some_and(|since| *since < at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::strategy::dispatch::BookOrder;
    use chrono::{Duration, TimeZone};

    fn at(secs: i64) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 28, 5, 0, 0).unwrap() + Duration::seconds(secs)
    }

    fn read(ids: &[&str], secs: i64) -> BookSnapshot {
        let row = |id: &&str| BookOrder {
            order_id: id.to_string(),
            ..Default::default()
        };
        BookSnapshot::new(ids.iter().map(row).collect(), at(secs))
    }

    /// An order is known since the first read that showed it, in its own
    /// destination, and no longer than the book shows it.
    #[test]
    fn an_order_is_known_since_its_first_read() {
        let mut first = FirstSeen::default();
        read(&["A"], 0).noted_in(&mut first, RunMode::Live);
        let book = read(&["A", "B"], 5).noted_in(&mut first, RunMode::Live);
        assert!(book.seen_before("A", at(1)));
        assert!(!book.seen_before("A", at(0)), "in the same moment");
        assert!(!book.seen_before("B", at(5)));
        assert!(!book.seen_before("C", at(9)));
        let sandbox = read(&["A"], 6).noted_in(&mut first, RunMode::Sandbox);
        assert!(!sandbox.seen_before("A", at(6)), "another book");
        read(&["B"], 10).noted_in(&mut first, RunMode::Live);
        let again = read(&["A", "B"], 15).noted_in(&mut first, RunMode::Live);
        assert!(!again.seen_before("A", at(15)));
        assert!(again.seen_before("B", at(6)));
    }
}
