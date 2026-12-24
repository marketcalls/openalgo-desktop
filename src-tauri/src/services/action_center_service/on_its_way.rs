//! The approved orders being sent right now.
//!
//! An order's Action Center record reads `submitting` from the claim until
//! its answer is recorded, and also for good when there was no definite
//! answer. Only the first may still arrive at the broker, and the record does
//! not tell them apart. This does: it is in memory only, so an order whose
//! sending ended with the app is not on its way after a restart.

use parking_lot::Mutex;
use std::collections::HashSet;

/// The Action Center ids of the orders on their way.
#[derive(Default)]
pub struct ApprovalsOnTheirWay(Mutex<HashSet<i64>>);

impl ApprovalsOnTheirWay {
    pub fn contains(&self, id: i64) -> bool {
        self.0.lock().contains(&id)
    }

    /// The claimed order `id` is on its way until the answer is dropped.
    pub(super) fn send(&self, id: i64) -> OnItsWay<'_> {
        self.0.lock().insert(id);
        OnItsWay { all: self, id }
    }
}

/// One approved order on its way.
pub(super) struct OnItsWay<'a> {
    all: &'a ApprovalsOnTheirWay,
    id: i64,
}

impl Drop for OnItsWay<'_> {
    fn drop(&mut self) {
        self.all.0.lock().remove(&self.id);
    }
}
