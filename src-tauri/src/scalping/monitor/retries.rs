//! How often a stop's exit is tried again. A refused exit order is followed
//! by a growing pause (3, 6, 12, then 15 seconds): a broker that says no is not
//! asked twenty times a minute, and once its reason is gone the position does
//! not wait long for its exit. An exit that never went out (the
//! position book could not be read, no session, not saved) is tried every
//! three seconds, as nothing was refused.

use super::telling::PER_HIT;
use super::{elapsed_ms, ExitChild, Gen, Inner, SentBy, EXIT_RETRY_COOLDOWN_MS};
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
    /// Why the last one did not get through, until one does.
    problem: Option<String>,
    /// One went out since. It may be refused in the order book yet.
    sent_again: bool,
}

impl Tries {
    /// The last try was the stop `gen`'s, and not long ago.
    fn of_this_hit(&self, gen: Gen, now: DateTime<Utc>) -> bool {
        self.gen == gen && elapsed_ms(now, Some(&self.at)) < NEW_HIT_MS
    }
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
        let last = self.tries.remove(key).filter(|t| t.of_this_hit(gen, now));
        if last.is_none() {
            self.forget_told(key, PER_HIT);
        }
        let tries = match last {
            Some(last) => Tries { at: now, ..last },
            None => Tries {
                gen,
                at: now,
                refused: 0,
                problem: None,
                sent_again: false,
            },
        };
        self.tries.insert(key.to_string(), tries);
    }

    /// The last try of the stop did not get through: `what` happened.
    pub(super) fn note_problem(&mut self, key: &str, what: &str) {
        if let Some(t) = self.tries.get_mut(key) {
            t.problem = Some(what.to_string());
            t.sent_again = false;
        }
    }

    /// The last try of the stop went out. An order may be refused in the
    /// order book yet, as the ones before it were.
    pub(super) fn exit_sent(&mut self, key: &str) {
        if let Some(t) = self.tries.get_mut(key) {
            t.sent_again = t.refused > 0;
            if !t.sent_again {
                t.problem = None;
            }
        }
    }

    /// The exit was sent again after one that did not get through, and an
    /// order of it may still fill.
    pub(super) fn is_sent_again(&self, key: &str) -> bool {
        let open = |c: &ExitChild| c.by == SentBy::Stop && !c.terminal();
        let sent = self.attempts.get(key);
        self.tries.get(key).is_some_and(|t| t.sent_again)
            && sent.is_some_and(|e| e.attempt.children.iter().any(open))
    }

    /// Why the last try of the stop `gen` did not get through.
    pub(super) fn problem(&self, key: &str, gen: Gen, now: DateTime<Utc>) -> Option<&str> {
        let last = self.tries.get(key).filter(|t| t.of_this_hit(gen, now))?;
        last.problem.as_deref()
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
            t.problem = None;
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
