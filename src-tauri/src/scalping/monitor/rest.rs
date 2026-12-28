//! What is left of a position for its stop, or for a Close, beside the orders
//! that may still take from it, and what the trader was told of that last.
//!
//! They lean on that word: told that the stop still protects 130 of 260, they
//! leave it to the stop, and told that nothing is sent, they close the position
//! at the broker. So each sentence about it is made here, from the rule that
//! decides what is sent (`ExitAttempt::free`), and none is written by hand.
//! What is left can change later: the position book catches up with an order
//! that nobody has confirmed, one of two is found, or a Close rests beside a
//! Buy. So as long as an order it is about is open, a word that is not true any
//! more is followed by the one that is (`Inner::rest_changed`).

use super::blind::what_to_check;
use super::exits::protected_side;
use super::telling::{order_words, sentence, subject, Alert};
use super::{ChildState, ExitChild, Inner, LegExit, SentBy};
use crate::scalping::store::MODE_LIVE;
use crate::scalping::unconfirmed::REMOVE_IT_FIRST;
use chrono::{DateTime, Utc};

/// How long something else must be left before the trader is told: the books
/// can be behind each other for a moment.
const CHANGED_MS: i64 = 10_000;

/// When an exit that did not get through is sent again. True whatever else is
/// under way: beside an order that may close all of it nothing is sent.
pub(super) const TRIED_AGAIN: &str =
    "tried again while the price is beyond the stop, for what no other order may still close";

/// What the orders under way leave of a position for its stop, or for a Close.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Left {
    /// All of it: no order takes from it.
    All,
    /// This much beside those that do; 0 also when nobody knows.
    Beside(i64),
}

impl Left {
    /// Nothing more is sent for the position.
    pub(super) fn is_nothing(self) -> bool {
        self == Self::Beside(0)
    }
}

/// What the trader was told last is left of the position of a leg.
pub(super) struct Word {
    /// The side of that position (1 long, -1 short).
    side: i64,
    left: Left,
    /// Since when it is not true.
    untrue_since: Option<DateTime<Utc>>,
}

impl Inner {
    /// What is left of a position on `side` for a stop or a Close to send
    /// (`ExitAttempt::free`).
    pub(super) fn left(&self, key: &str, side: i64) -> Left {
        let sent = self.attempts.get(key);
        let taking = |e: &&LegExit| e.attempt.taking(side).next().is_some();
        let Some(e) = sent.filter(taking) else {
            return Left::All;
        };
        let free = e.attempt.free(side, self.reads.shown(&e.leg));
        Left::Beside(free.unwrap_or_default())
    }

    /// The position book shows no position on `side`.
    pub(super) fn is_gone(&self, key: &str, side: i64) -> bool {
        let sent = self.attempts.get(key);
        let shown = sent.and_then(|e| self.reads.shown(&e.leg));
        shown.is_some_and(|net| net * side <= 0)
    }

    /// The leg has a stop for a position on `side`.
    pub(super) fn has_a_stop_for(&self, key: &str, side: i64) -> bool {
        let stop = self.states.get(key);
        stop.is_some_and(|l| protected_side(&l.sl) == side)
    }

    /// What is said of a position on `side` beside the orders under way: what
    /// they leave of it.
    pub(super) fn of_the_rest(&self, key: &str, side: i64) -> String {
        let has_stop = self.has_a_stop_for(key, side);
        match self.left(key, side) {
            Left::Beside(0) => " Nothing more is sent for this position.".to_string(),
            Left::Beside(rest) if has_stop => {
                format!(" The stop still protects the other {}.", rest)
            }
            Left::Beside(rest) => format!(" A Close still sends the other {}.", rest),
            Left::All if has_stop => " The stop still protects the position.".to_string(),
            Left::All => " A Close still closes all that is open.".to_string(),
        }
    }

    /// The same once an order has ended, for the message that tells of its end:
    /// the trader hears it, so only for one that is sent. Empty while the
    /// position book shows no position.
    pub(super) fn left_after(&mut self, key: &str, side: i64) -> String {
        if self.is_gone(key, side) {
            return String::new();
        }
        self.says(key, side, self.left(key, side));
        self.of_the_rest(key, side)
    }

    /// The trader hears that `left` is left of a position on `side`.
    fn says(&mut self, key: &str, side: i64, left: Left) {
        let word = Word {
            side,
            left,
            untrue_since: None,
        };
        self.words.insert(key.to_string(), word);
    }

    /// Remembers that the trader is told `alert`. False when they were before.
    pub(super) fn notes(&mut self, alert: &Alert) -> bool {
        let told = format!("{}|{}", alert.key, alert.reason);
        if !self.alerted.insert(told) {
            return false;
        }
        self.troubled.insert(alert.key.clone());
        if let Some((side, left)) = alert.leaves {
            self.says(&alert.key, side, left);
        }
        true
    }

    /// Where something else than the trader was told last has been left of a
    /// position for a while: what is left now. The word is over with the
    /// orders it is about, those that take from the position or, when none did,
    /// all of them. It says nothing of a position that is gone.
    pub(super) fn rest_changed(&mut self, now: DateTime<Utc>) -> Vec<Alert> {
        let mut words = std::mem::take(&mut self.words);
        let mut changed = Vec::new();
        words.retain(|key, word| {
            let Some(e) = self.attempts.get(key) else {
                return false;
            };
            let left = self.left(key, word.side);
            if e.attempt.ended() || (left == Left::All && word.left != Left::All) {
                return false;
            }
            if left == word.left || self.is_gone(key, word.side) {
                word.untrue_since = None;
                return true;
            }
            let since = *word.untrue_since.get_or_insert(now);
            if (now - since).num_milliseconds() >= CHANGED_MS {
                changed.extend(self.rest_is_now(key, e, (word.side, left)));
            }
            true
        });
        self.words = words;
        for alert in &changed {
            self.forget_told(&alert.key, &["rest"]);
        }
        changed
    }

    /// `left` is left of a position on `side` now, beside the orders `e` of the
    /// leg `key` that take from it.
    fn rest_is_now(&self, key: &str, e: &LegExit, (side, left): (i64, Left)) -> Option<Alert> {
        let Left::Beside(rest) = left else {
            return None;
        };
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
                about, sentence(&orders), sender, self.what_settles(key, e, (side, &taking))
            )
        };
        let reason = format!("rest {}", rest);
        Some(Alert::new(key, reason, message).leaves(side, left))
    }

    /// What the trader can do about the `orders` beside which nothing is sent
    /// for the position on `side` of the leg `key`.
    fn what_settles(&self, key: &str, e: &LegExit, (side, orders): (i64, &[&ExitChild])) -> String {
        if orders.iter().any(|c| c.change_refused) {
            "Check it at your broker. If it has ended, mark it as not placed on the Health page."
                .to_string()
        } else if self.is_blind(&e.leg.mode) {
            without_a_book(key, Left::Beside(0))
        } else if orders.iter().any(|c| c.state == ChildState::Unconfirmed) {
            self.next_step(key, &e.leg, side)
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
/// order book cannot be read, with `left` of the position for the stop. With
/// nothing left they are on their own, also when the order has filled. Whoever
/// closes the position elsewhere removes its stop first: it may sell it again.
pub(super) fn without_a_book(key: &str, left: Left) -> String {
    let what = what_to_check(key);
    if !key.starts_with(MODE_LIVE) {
        return what;
    }
    let what = if left.is_nothing() {
        what
    } else {
        format!("Check the order in your broker's app. If it is not there and you still hold the position, close the position there. {}", REMOVE_IT_FIRST)
    };
    format!("The order book cannot be read. {}", what)
}
