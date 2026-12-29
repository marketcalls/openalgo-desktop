//! What is set on a position: a stop-loss, a target, or both. A target alone
//! closes it when the price goes its way, and nothing does when the price goes
//! the other way, however far. Told that "the stop" protects it, the trader
//! leaves a position alone that nothing closes. So the words for what is set,
//! and for the level that the price has reached, are made here.

use super::exits::protected_side;
use super::rest::Left;
use super::telling::{begins, on_leg};
use super::{leg_risk, Inner, Leg, SentBy};
use crate::risk::{evaluate_position, BreachReason};
use crate::scalping::store::SlState;

/// The stop of a short that has a target alone, as the page has always put
/// it: no price reaches it (JavaScript's largest whole number).
pub(super) const NO_STOP_ABOVE: f64 = 9_007_199_254_740_991.0;

/// What a trader has to know who leaves a position to what is set on it.
pub(super) const ONLY_A_TARGET: &str = "Only a target is set for this position, no stop-loss.";

/// What can close a position by its price.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Guard {
    Stop,
    Target,
    Both,
}

/// What sends nothing, or a Close when nothing is set.
pub(super) fn sends_nothing(guard: Option<Guard>) -> &'static str {
    match guard {
        Some(Guard::Stop) => "the stop sends nothing",
        Some(Guard::Target) => "the target sends nothing",
        Some(Guard::Both) => "the stop and the target send nothing",
        None => "a Close sends nothing",
    }
}

impl Guard {
    /// What a stop-loss, and a target, make; none when neither is set.
    pub(super) fn with(has_stop: bool, has_target: bool) -> Option<Self> {
        match (has_stop, has_target) {
            (true, true) => Some(Self::Both),
            (true, false) => Some(Self::Stop),
            (false, true) => Some(Self::Target),
            (false, false) => None,
        }
    }

    /// What `sl` has. A stop that no price can reach is none, and a row can be
    /// left with neither.
    pub(super) fn of(sl: &SlState) -> Option<Self> {
        let risk = leg_risk("", sl);
        let has_stop = risk.effective_stop().is_some_and(|p| p < NO_STOP_ABOVE);
        let has_target = risk.target_price.is_some_and(|p| p > 0.0);
        Self::with(has_stop, has_target)
    }

    /// The same of one that a price has reached, so that something is set.
    pub(super) fn of_reached(sl: &SlState) -> Self {
        Self::of(sl).unwrap_or(Self::Stop)
    }

    /// What a message about it begins with, before the contract's name.
    fn begins(self) -> &'static str {
        match self {
            Self::Stop | Self::Both => "Scalping stop for",
            Self::Target => "Scalping target for",
        }
    }

    /// One word for it, where the trader is asked to remove it.
    pub(super) fn noun(self) -> &'static str {
        match self {
            Self::Stop | Self::Both => "stop",
            Self::Target => "target",
        }
    }

    /// That it stays, in a sentence that ends with a space.
    pub(super) fn stays(self) -> &'static str {
        match self {
            Self::Stop => "The stop that is there stays as it is. ",
            Self::Target => "The target that is there stays as it is. ",
            Self::Both => "The stop and the target that are there stay as they are. ",
        }
    }

    /// The level that a price reaches, when it is not known which one it was.
    pub(super) fn either(self) -> &'static str {
        match self {
            Self::Stop => "the stop",
            Self::Target => "the target",
            Self::Both => "the stop or the target",
        }
    }

    /// When an exit that did not get through is sent again. True whatever else
    /// is under way: beside an order that may close all of it nothing is sent.
    pub(super) fn tried_again(self) -> String {
        format!(
            "tried again while the price is beyond {}, for what no other order may still close",
            self.either()
        )
    }

    /// What it does for a position of which the orders under way leave `left`,
    /// and only so much of is `certain` when the broker states it in two sizes:
    /// in a sentence that begins with a space.
    pub(super) fn does(self, left: Left, certain: Option<i64>) -> String {
        let (what, comma) = match (left, certain) {
            (Left::Beside(rest), _) => (format!("the other {}", rest), ""),
            (Left::All, Some(n)) => (format!("{} of the position, all that is certain", n), ","),
            (Left::All, None) => ("the position".to_string(), ""),
        };
        match self {
            Self::Stop | Self::Both => format!(" The stop still protects {}.", what),
            Self::Target => format!(
                " {} The target still closes {}{} when it is reached.",
                ONLY_A_TARGET, what, comma
            ),
        }
    }

    /// It is for a position on the other side, which was `side`.
    pub(super) fn is_for_another(self, side: &str) -> String {
        match self {
            Self::Stop => format!(
                " The stop here was set for a {} position and does not protect it.",
                side
            ),
            Self::Target => format!(
                " The target here was set for a {} position and does not close it.",
                side
            ),
            Self::Both => format!(
                " The stop and the target here were set for a {} position and do not protect it.",
                side
            ),
        }
    }
}

impl Inner {
    /// The leg `key`, when a stop-loss or a target is set on it. A position
    /// whose row has neither is one without a stop.
    pub(super) fn with_a_level(&self, key: &str) -> Option<&Leg> {
        let leg = self.states.get(key);
        leg.filter(|l| Guard::of(&l.sl).is_some())
    }

    /// What is set on the leg `key`, for whichever side.
    pub(super) fn guard(&self, key: &str) -> Option<Guard> {
        self.states.get(key).and_then(|l| Guard::of(&l.sl))
    }

    /// What is set on it for a position on `side`.
    pub(super) fn guard_for(&self, key: &str, side: i64) -> Option<Guard> {
        let stop = self.states.get(key);
        stop.filter(|l| protected_side(&l.sl) == side)
            .and_then(|l| Guard::of(&l.sl))
    }

    /// The level of `sl` that the last price has reached.
    pub(super) fn level_reached(&self, key: &str, sl: &SlState) -> &'static str {
        let leg = self.states.get(key);
        let price = leg.and_then(|l| l.priced).map(|(_, ltp)| ltp);
        match evaluate_position(&leg_risk(key, sl), price).reason {
            Some(BreachReason::Target) => Guard::Target.either(),
            Some(_) => Guard::Stop.either(),
            None => Guard::of_reached(sl).either(),
        }
    }

    /// What a message about the leg `key` begins with: about an order of `by`,
    /// or about what is set on it.
    pub(super) fn subject(&self, key: &str, by: SentBy) -> String {
        let guard = self.guard(key).filter(|_| by == SentBy::Stop);
        on_leg(guard.map_or(begins(by), Guard::begins), key)
    }
}

/// What a message about the stop or the target `sl` of the leg `key` begins
/// with.
pub(super) fn subject_of(key: &str, sl: &SlState) -> String {
    on_leg(Guard::of_reached(sl).begins(), key)
}
