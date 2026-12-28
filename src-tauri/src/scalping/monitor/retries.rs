//! How often a stop's exit is tried again. A refused exit order is followed
//! by a growing pause (3, 6, 12, then 15 seconds): a broker that says no is not
//! asked twenty times a minute, and once its reason is gone the position does
//! not wait long for its exit. An exit that never went out (the
//! position book could not be read, no session, not saved) is tried every
//! three seconds, as nothing was refused.

use super::telling::PER_HIT;
use super::{elapsed_ms, Gen, Inner, EXIT_RETRY_COOLDOWN_MS};
use chrono::{DateTime, Utc};

/// The longest pause between two tries.
const PAUSE_MAX_MS: i64 = 15_000;
/// Doublings after which the pause is `PAUSE_MAX_MS` anyway.
const DOUBLINGS_MAX: u32 = 3;
/// A stop whose last try is older was not beyond its price meanwhile: the
/// next hit is told anew.
const NEW_HIT_MS: i64 = 600_000;

/// The tries of one leg's stop since it was hit.
pub(super) struct Tries {
    gen: Gen,
    /// The last one.
    at: DateTime<Utc>,
    /// Exit orders refused in a row.
    refused: u32,
}

/// The wait after a try, once `refused` orders in a row were refused.
fn pause_ms(refused: u32) -> i64 {
    let doublings = refused.saturating_sub(1).min(DOUBLINGS_MAX);
    (EXIT_RETRY_COOLDOWN_MS << doublings).min(PAUSE_MAX_MS)
}

impl Inner {
    /// Whether the stop `gen` of a leg may be tried now. One changed since
    /// its last try starts with the shortest pause again.
    pub(super) fn may_try(&self, key: &str, gen: Gen, now: DateTime<Utc>) -> bool {
        self.tries.get(key).is_none_or(|t| {
            let refused = if t.gen == gen { t.refused } else { 0 };
            elapsed_ms(now, Some(&t.at)) >= pause_ms(refused)
        })
    }

    /// A try begins. A changed stop, or a hit long after the last one, may
    /// tell the trader again what was told before.
    pub(super) fn begin_try(&mut self, key: &str, gen: Gen, now: DateTime<Utc>) {
        let same_hit = |t: &&Tries| t.gen == gen && elapsed_ms(now, Some(&t.at)) < NEW_HIT_MS;
        let refused = self.tries.get(key).filter(same_hit).map(|t| t.refused);
        if refused.is_none() {
            self.forget_told(key, PER_HIT);
        }
        let refused = refused.unwrap_or(0);
        let at = now;
        self.tries
            .insert(key.to_string(), Tries { gen, at, refused });
    }

    /// An exit order of the leg was refused, at once or later in the order
    /// book.
    pub(super) fn exit_refused(&mut self, key: &str) {
        if let Some(t) = self.tries.get_mut(key) {
            t.refused = t.refused.saturating_add(1);
        }
    }

    /// An exit order of the leg filled, in part or whole: the broker takes
    /// them, so the pauses start again.
    pub(super) fn exit_filled(&mut self, key: &str) {
        if let Some(t) = self.tries.get_mut(key) {
            t.refused = 0;
        }
        self.forget_told(key, PER_HIT);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pause_grows_from_3_seconds_to_15() {
        let pauses: Vec<i64> = (0..=8).map(|n| pause_ms(n) / 1000).collect();
        assert_eq!(pauses, [3, 3, 6, 12, 15, 15, 15, 15, 15]);
        assert_eq!(pause_ms(u32::MAX), PAUSE_MAX_MS);
    }
}
