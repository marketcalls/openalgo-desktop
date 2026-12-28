//! What is left of a position for its stop, or for a Close, beside the orders
//! that may still take from it, and what the trader was told of that last.
//!
//! They lean on that word: told that the stop still protects 130 of 260, they
//! leave it to the stop, and told that nothing is sent, they close the position
//! at the broker. What is left can change without a new order: the position
//! book catches up with one that nobody has confirmed, or one of two is found.
//! So for as long as an order may take from the position, a word that is not
//! true any more is followed by the one that is (`Inner::rest_changed`).

use super::blind::what_to_check;
use super::exits::protected_side;
use super::telling::{order_words, sentence, subject, Alert};
use super::{ChildState, ExitChild, Inner, LegExit, SentBy};
use crate::scalping::store::MODE_LIVE;
use chrono::{DateTime, Utc};

/// How long something else must be left before the trader is told: the books
/// can be behind each other for a moment.
const CHANGED_MS: i64 = 10_000;

/// What the trader was told last is left of the position of a leg.
pub(super) struct Word {
    /// The side of that position (1 long, -1 short).
    side: i64,
    rest: i64,
    /// Since when it is not true.
    untrue_since: Option<DateTime<Utc>>,
}

impl Inner {
    /// What is left of a position on `side` for a stop or a Close to send;
    /// 0 also when nobody knows (`ExitAttempt::free`).
    pub(super) fn rest(&self, key: &str, side: i64) -> i64 {
        let free = |e: &LegExit| e.attempt.free(side, self.reads.shown(&e.leg));
        let left = self.attempts.get(key).and_then(free);
        left.unwrap_or_default()
    }

    /// The leg has a stop for a position on `side`.
    pub(super) fn has_a_stop_for(&self, key: &str, side: i64) -> bool {
        let stop = self.states.get(key);
        stop.is_some_and(|l| protected_side(&l.sl) == side)
    }

    /// What is said of the part of a position on `side` that the orders under
    /// way leave.
    pub(super) fn of_the_rest(&self, key: &str, side: i64) -> String {
        match self.rest(key, side) {
            0 => " Nothing more is sent for this position.".to_string(),
            rest if self.has_a_stop_for(key, side) => {
                format!(" The stop still protects the other {}.", rest)
            }
            rest => format!(" A Close still sends the other {}.", rest),
        }
    }

    /// Remembers that the trader is told `alert`. False when they were before.
    pub(super) fn notes(&mut self, alert: &Alert) -> bool {
        let told = format!("{}|{}", alert.key, alert.reason);
        if !self.alerted.insert(told) {
            return false;
        }
        self.troubled.insert(alert.key.clone());
        if let Some((side, rest)) = alert.rest {
            let word = Word {
                side,
                rest,
                untrue_since: None,
            };
            self.words.insert(alert.key.clone(), word);
        }
        true
    }

    /// Where something else than the trader was told last has been left of a
    /// position for a while: what is left now. The word is over with the
    /// orders it is about, and says nothing of a position that is gone.
    pub(super) fn rest_changed(&mut self, now: DateTime<Utc>) -> Vec<Alert> {
        let mut words = std::mem::take(&mut self.words);
        let mut changed = Vec::new();
        words.retain(|key, word| {
            let Some(e) = self.attempts.get(key) else {
                return false;
            };
            if e.attempt.taking(word.side).next().is_none() {
                return false;
            }
            let rest = self.rest(key, word.side);
            let shown = self.reads.shown(&e.leg);
            let is_gone = shown.is_some_and(|net| net * word.side <= 0);
            if rest == word.rest || is_gone {
                word.untrue_since = None;
                return true;
            }
            let since = *word.untrue_since.get_or_insert(now);
            if (now - since).num_milliseconds() >= CHANGED_MS {
                changed.extend(self.rest_is_now(key, e, (word.side, rest)));
            }
            true
        });
        self.words = words;
        for alert in &changed {
            self.forget_told(&alert.key, &["rest"]);
        }
        changed
    }

    /// `rest` is left of a position on `side` now, beside the orders `e` of the
    /// leg `key`.
    fn rest_is_now(&self, key: &str, e: &LegExit, (side, rest): (i64, i64)) -> Option<Alert> {
        let taking: Vec<&ExitChild> = e.attempt.taking(side).collect();
        let (first, others) = taking.split_first()?;
        let orders = match others {
            [] => order_words(first),
            [other] => format!("{} and {}", order_words(first), order_words(other)),
            others => format!("{} and {} others", order_words(first), others.len()),
        };
        let has_stop = self.has_a_stop_for(key, side);
        let about = subject(key, if has_stop { SentBy::Stop } else { first.by });
        let message = if rest > 0 {
            let sends = if has_stop {
                "it protects"
            } else {
                "a Close sends"
            };
            format!(
                "{}: {} {} of the position now. No more than that is sent while {} may still close a part of it.",
                about, sends, rest, orders
            )
        } else {
            let sender = if has_stop { "the stop" } else { "a Close" };
            format!(
                "{}: nothing more is sent for this position now. {} may still close it or a part of it, so {} sends nothing until that is settled. {}",
                about, sentence(&orders), sender, self.what_settles(key, e, &taking)
            )
        };
        let reason = format!("rest {}", rest);
        Some(Alert::new(key, reason, message).leaves(side, rest))
    }

    /// What the trader can do about the `orders` beside which nothing is sent
    /// for the leg `key`.
    fn what_settles(&self, key: &str, e: &LegExit, orders: &[&ExitChild]) -> String {
        if orders.iter().any(|c| c.change_refused) {
            "Check it at your broker. If it has ended, mark it as not placed on the Health page."
                .to_string()
        } else if self.is_blind(&e.leg.mode) {
            without_a_book(key, 0)
        } else if orders.iter().any(|c| c.state == ChildState::Unconfirmed) {
            self.next_step(key, &e.leg, 0)
        } else {
            let them = if orders.len() == 1 { "it" } else { "them" };
            format!(
                "Check the order book. If you cancel {} there, the position can be closed again.",
                them
            )
        }
    }
}

/// What the trader can do about an order without a definite answer while the
/// order book cannot be read, with `rest` of the position left for the stop.
/// With nothing left they are on their own, also when the order has filled.
pub(super) fn without_a_book(key: &str, rest: i64) -> String {
    if !key.starts_with(MODE_LIVE) {
        return what_to_check(key).to_string();
    }
    let what = if rest > 0 {
        "Check the order in your broker's app. If it is not there and you still hold the position, close the position there."
    } else {
        what_to_check(key)
    };
    format!("The order book cannot be read. {}", what)
}
