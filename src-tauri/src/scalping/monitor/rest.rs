//! How the position of a leg stands beside its orders, what is left of it for
//! its stop, or for a Close, and what the trader was told of that last.
//!
//! They lean on that word: told that the stop still protects 130 of 260, they
//! leave it to the stop, and told that nothing is sent, they close the position
//! at the broker. So each sentence about it is made here, and none is written by
//! hand: from what the position book shows, from the rule that decides what is
//! sent (`ExitAttempt::free`), and from what keeps every exit back (`idle`).
//! An order without an answer may have turned the position, or closed it, and
//! the stop is only for the side it was set for.
//!
//! What is left can change later: the position book catches up with an order
//! that nobody has confirmed, one of two is found, a Close rests beside a Buy,
//! or the prices stop. So as long as an order it is about is open, a word that
//! is not true any more is followed by the one that is (`Inner::rest_changed`).

use super::blind::what_to_check;
use super::exits::protected_side;
use super::guard::{sends_nothing, Guard, ONLY_A_TARGET};
use super::idle::Idle;
use super::telling::{order_words, sentence, Alert};
use super::{ChildState, ExitAttempt, ExitChild, Inner, LegExit, LegPosition, SentBy};
use crate::scalping::store::MODE_LIVE;
use crate::scalping::unconfirmed::REMOVE_IT_FIRST;
use chrono::{DateTime, Utc};

/// How long something else must be left before the trader is told: the books
/// can be behind each other for a moment.
const CHANGED_MS: i64 = 10_000;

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

/// The position of a leg beside its orders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Rest {
    /// Nobody knows what is held, nor on which side.
    Unknown,
    /// The position book shows none. `waits`: an order that may close one is
    /// open, so a stop for the next one may send nothing.
    Gone {
        waits: bool,
    },
    Open(Open),
}

/// A position that is open, or that nobody has seen closed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Open {
    /// 1 long, -1 short.
    pub(super) side: i64,
    pub(super) left: Left,
    /// What is set on the leg, and whether it is for this side.
    set: Option<(Guard, bool)>,
    /// It is on the other side than its orders, or its stop, were for.
    turned: bool,
    /// The position book shows it like this.
    book: Option<LegPosition>,
    /// Without that: how much is held by the fills of the orders, signed.
    by_orders: Option<i64>,
    /// Why nothing is sent whatever is left.
    idle: Option<Idle>,
}

impl Rest {
    /// Nothing is left of a position on `side` for what is set on it.
    pub(super) fn nothing(side: i64) -> Self {
        Self::Open(Open {
            side,
            left: Left::Beside(0),
            set: Some((Guard::Stop, true)),
            turned: false,
            book: None,
            by_orders: None,
            idle: None,
        })
    }

    /// It is open, and nothing more is sent for it.
    pub(super) fn is_nothing(&self) -> bool {
        matches!(self, Self::Open(o) if o.left.is_nothing())
    }

    /// Some of it is left, on the side its orders were for.
    pub(super) fn is_a_part(&self) -> bool {
        matches!(self, Self::Open(o) if !o.turned && matches!(o.left, Left::Beside(1..)))
    }

    /// It is on the other side than its orders, or its stop, were for.
    pub(super) fn is_turned(&self) -> bool {
        matches!(self, Self::Open(o) if o.turned)
    }

    /// What is said of it: each sentence begins with a space.
    pub(super) fn says(&self) -> String {
        match self {
            Self::Unknown => " OpenAlgo does not know what you hold in this contract. Check the position before you close anything.".to_string(),
            Self::Gone { waits: true } => " The position book shows no open position. Until this order is settled, a stop or a target on this contract may send nothing.".to_string(),
            Self::Gone { waits: false } => " The position book shows no open position.".to_string(),
            Self::Open(o) if o.turned => o.is_there() + &o.is_sent(),
            Self::Open(o) => o.is_sent(),
        }
    }

    /// The last word was about orders that took from the position, and none
    /// does any more: another message tells of their end.
    fn is_over(&self, word: &Self) -> bool {
        match (self, word) {
            (Self::Open(now), Self::Open(word)) => {
                now.side == word.side && now.left == Left::All && word.left != Left::All
            }
            _ => false,
        }
    }

    /// Something else is so than the last word, and the trader is to hear it.
    /// Not that the position is gone, or not known any more, nor that they have
    /// set or removed its stop themselves.
    fn is_news(&self, word: &Self) -> bool {
        let Self::Open(now) = self else {
            return false;
        };
        let same = match word {
            Self::Open(word) if word.side == now.side => word,
            _ => return now.book.is_some(),
        };
        let idle = same.is_set_for_it() == now.is_set_for_it() && same.idle != now.idle;
        now.left != same.left || (idle && !now.left.is_nothing())
    }
}

impl Open {
    /// Nothing but its orders keeps an exit of it back.
    pub(super) fn acts(&self) -> bool {
        self.idle.is_none() && !self.turned
    }

    /// Something is set on the leg: for this side, or for the other one.
    fn is_set_for_it(&self) -> Option<bool> {
        self.set.map(|(_, for_it)| for_it)
    }

    /// What is set for it.
    fn guard(&self) -> Option<Guard> {
        self.set.and_then(|(guard, for_it)| for_it.then_some(guard))
    }

    /// How much is held, and that nothing is set for it.
    fn is_there(&self) -> String {
        let words = |side: i64| if side < 0 { "short" } else { "long" };
        let held = match (self.book, self.by_orders) {
            (Some(pos), _) => format!(
                " The position book shows {} {}.",
                pos.amount(),
                words(self.side)
            ),
            (None, Some(net)) => format!(
                " By the orders that have filled, you hold {} {}.",
                net.abs(),
                words(self.side)
            ),
            (None, None) => String::new(),
        };
        let stop = match self.set {
            Some((_, true)) => String::new(),
            Some((guard, false)) => guard.is_for_another(words(-self.side)),
            None => " No stop here protects it.".to_string(),
        };
        held + &stop
    }

    /// What is sent for it beside the orders under way: what they leave of it,
    /// unless something keeps every exit back.
    fn is_sent(&self) -> String {
        // All that is certain of it, when the broker states it in two sizes.
        let certain = match self.book {
            Some(LegPosition::AtLeast(n)) => Some(n.abs()),
            _ => None,
        };
        let close = match (self.left, certain) {
            (Left::Beside(0), _) => return " Nothing more is sent for this position.".to_string(),
            (Left::Beside(rest), _) => format!(" A Close still sends the other {}.", rest),
            (Left::All, Some(n)) => format!(" A Close still sends {}, all that is certain.", n),
            (Left::All, None) => " A Close still closes all that is open.".to_string(),
        };
        match (&self.idle, self.guard()) {
            (Some(idle), guard) => idle.says(guard, &close),
            (None, Some(guard)) => guard.does(self.left, certain),
            (None, None) => close,
        }
    }
}

/// What the trader was told last of the position of a leg.
pub(super) struct Word {
    /// The side of the one its orders, or its stop, were for (1 long, -1 short;
    /// 0: not known).
    was: i64,
    rest: Rest,
    /// Since when it is not true.
    untrue_since: Option<DateTime<Utc>>,
}

/// A position book at `net` is behind the fills of `a` that are known: they
/// took the position from that side to another, and the book has not had its
/// time to show it.
fn is_behind(a: &ExitAttempt, net: i64, now: DateTime<Utc>) -> bool {
    let came_to = a.expected().filter(|_| !a.had_time(now));
    let was_there = |i: usize| a.before(i).is_some_and(|q| q.signum() == net.signum());
    came_to.is_some_and(|q| q.signum() != net.signum()) && (0..a.children.len()).any(was_there)
}

impl Inner {
    /// What is left of a position on `side` for a stop or a Close to send
    /// (`ExitAttempt::free`).
    fn left(&self, key: &str, side: i64) -> Left {
        let sent = self.attempts.get(key);
        let taking = |e: &&LegExit| e.attempt.taking(side).next().is_some();
        let Some(e) = sent.filter(taking) else {
            return Left::All;
        };
        let free = e.attempt.free(side, self.reads.shown(&e.leg));
        Left::Beside(free.unwrap_or_default())
    }

    /// The position of the leg `key` beside its orders. `was`: the side of the
    /// one they, or its stop, were for (0: not known). What the position book
    /// shows says better which side it is on now.
    pub(super) fn rest(&self, key: &str, was: i64, now: DateTime<Utc>) -> Rest {
        let sent = self.attempts.get(key);
        let orders = sent.map(|e| &e.attempt);
        let is_open = orders.is_some_and(|a| !a.ended());
        let is_so = |net: i64| !orders.is_some_and(|a| is_behind(a, net, now));
        let book = sent.and_then(|e| self.reads.stands(&e.leg));
        let book = book.filter(|pos| pos.shown().is_some_and(is_so));
        let shown = book.and_then(LegPosition::shown);
        if shown == Some(0) {
            let takes = orders.is_some_and(|a| a.taking(was).next().is_some());
            let waits = takes || (was == 0 && is_open);
            return Rest::Gone { waits };
        }
        let by_orders = orders.and_then(ExitAttempt::expected);
        let by_orders = by_orders.filter(|net| *net != 0);
        let side = shown.or(by_orders).map_or(was, i64::signum);
        if side == 0 && is_open {
            return Rest::Unknown;
        }
        let stop = self.states.get(key).map(|l| &l.sl);
        let set = stop.and_then(|sl| Some((Guard::of(sl)?, protected_side(sl) == side)));
        let for_another = set.is_some_and(|(_, for_it)| !for_it);
        Rest::Open(Open {
            side,
            left: self.left(key, side),
            set,
            turned: for_another || (set.is_none() && was != 0 && was != side),
            book,
            by_orders,
            idle: self.idle(key, side, now),
        })
    }

    /// What is left of the position once an order has ended, for the message
    /// that tells of its end: the trader hears it, so only for one that is sent.
    /// Empty while the position book shows no position.
    pub(super) fn left_after(&mut self, key: &str, was: i64, now: DateTime<Utc>) -> String {
        let rest = self.rest(key, was, now);
        if matches!(rest, Rest::Gone { .. }) {
            return String::new();
        }
        let says = rest.says();
        self.hears(key, was, rest);
        says
    }

    /// The trader hears that the position stands like `rest`.
    fn hears(&mut self, key: &str, was: i64, rest: Rest) {
        let word = Word {
            was,
            rest,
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
        if let Some((was, rest)) = &alert.leaves {
            self.hears(&alert.key, *was, rest.clone());
        }
        true
    }

    /// Where a position has stood otherwise for a while than the trader was
    /// told last: how it stands now. The word is over with the orders it is
    /// about, those that take from the position or, when none did, all of them.
    /// It says nothing of a position that is gone.
    pub(super) fn rest_changed(&mut self, now: DateTime<Utc>) -> Vec<Alert> {
        let mut words = std::mem::take(&mut self.words);
        let mut changed = Vec::new();
        words.retain(|key, word| {
            let sent = self.attempts.get(key);
            let Some(e) = sent.filter(|e| !e.attempt.ended()) else {
                return false;
            };
            let rest = self.rest(key, word.was, now);
            if rest.is_over(&word.rest) {
                return false;
            }
            if !rest.is_news(&word.rest) {
                word.untrue_since = None;
                return true;
            }
            let since = *word.untrue_since.get_or_insert(now);
            if (now - since).num_milliseconds() >= CHANGED_MS {
                changed.extend(self.rest_is_now(key, e, word, rest));
            }
            true
        });
        self.words = words;
        for alert in &changed {
            self.forget_told(&alert.key, &["rest"]);
        }
        changed
    }

    /// The position of the leg `key` stands like `rest` now, beside the orders
    /// `e`, and not as the last `word` has it.
    fn rest_is_now(&self, key: &str, e: &LegExit, word: &Word, rest: Rest) -> Option<Alert> {
        let Rest::Open(now) = &rest else {
            return None;
        };
        let mut about: Vec<&ExitChild> = e.attempt.taking(now.side).collect();
        if about.is_empty() {
            about = e.attempt.children.iter().collect();
            about.retain(|c| !c.terminal());
        }
        let (first, others) = about.split_first()?;
        let orders = match others {
            [] => order_words(first),
            [other] => format!("{} and {}", order_words(first), order_words(other)),
            others => format!("{} and {} others", order_words(first), others.len()),
        };
        let was = match &word.rest {
            Rest::Open(was) if was.side == now.side => Some(was),
            _ => None,
        };
        let guard = now.guard();
        let by_stop = was.is_some() && guard.is_some();
        let subject = self.subject(key, if by_stop { SentBy::Stop } else { first.by });
        let next = || self.what_settles(key, e, (word.was, &about), &rest);
        let message = match (was, now.left) {
            // Another position than the one the trader was told of.
            (None, _) => format!(
                "{}: {} {} not settled yet.{}{} {}",
                subject,
                sentence(&orders),
                if others.is_empty() { "is" } else { "are" },
                now.is_there(),
                now.is_sent(),
                if now.left.is_nothing() {
                    next()
                } else {
                    "Check the order book and the position.".to_string()
                }
            ),
            (Some(_), Left::Beside(0)) => format!(
                "{}: nothing more is sent for this position now. {} may still close it or a part of it, so {} until that is settled. {}",
                subject, sentence(&orders), sends_nothing(guard), next()
            ),
            (Some(_), _) if now.idle.is_some() => format!("{}:{}", subject, now.is_sent()),
            (Some(was), _) if was.idle.is_some() => {
                let it = if guard.is_some() { "it" } else { "a Close" };
                format!("{}: {} can send orders again.{}", subject, it, now.is_sent())
            }
            (Some(_), Left::Beside(left)) => {
                let what = match guard {
                    Some(Guard::Target) => format!(
                        "{} It closes {} of the position now, when it is reached.",
                        ONLY_A_TARGET, left
                    ),
                    Some(_) => format!("it protects {} of the position now.", left),
                    None => format!("a Close sends {} of the position now.", left),
                };
                format!(
                    "{}: {} No more than that is sent while {} may still close a part of it.",
                    subject, what, orders
                )
            }
            (Some(_), Left::All) => format!("{}:{}", subject, now.is_sent()),
        };
        Some(Alert::new(key, "rest", message).leaves(word.was, rest))
    }

    /// What the trader can do about the `orders` beside which nothing is sent
    /// for the position of the leg `key`, which stands like `rest`.
    fn what_settles(
        &self,
        key: &str,
        e: &LegExit,
        (was, orders): (i64, &[&ExitChild]),
        rest: &Rest,
    ) -> String {
        if orders.iter().any(|c| c.change_refused) {
            "Check it at your broker. If it has ended, mark it as not placed on the Health page."
                .to_string()
        } else if self.is_blind(&e.leg.mode) {
            without_a_book(key, rest)
        } else if orders.iter().any(|c| c.state == ChildState::Unconfirmed) {
            self.next_step(key, &e.leg, was, rest)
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
/// order book cannot be read, with the position like `rest`. With nothing left
/// they are on their own, also when the order has filled. Whoever closes the
/// position elsewhere removes its stop first: it may sell it again.
pub(super) fn without_a_book(key: &str, rest: &Rest) -> String {
    let what = what_to_check(key);
    if !key.starts_with(MODE_LIVE) {
        return what;
    }
    let what = match rest {
        Rest::Open(o) if o.left.is_nothing() => what,
        Rest::Open(o) if !o.turned => format!(
            "Check the order in your broker's app. If it is not there and you still hold the position, close the position there. {}",
            REMOVE_IT_FIRST
        ),
        Rest::Gone { waits: true } => what,
        _ => "Check the order and the position in your broker's app.".to_string(),
    };
    format!("The order book cannot be read. {}", what)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A broker states the position in two sizes, 75 the smaller: neither how
    /// much is held nor what is sent for it is said to be all of it.
    #[test]
    fn a_position_of_two_sizes_is_told_by_what_is_certain() {
        let says = |book, set: Option<(Guard, bool)>| {
            let open = Open {
                side: 1,
                left: Left::All,
                set,
                turned: set.is_some_and(|(_, for_it)| !for_it),
                book: Some(book),
                by_orders: Some(150),
                idle: None,
            };
            Rest::Open(open).says()
        };
        let least = LegPosition::AtLeast(75);
        for (set, want) in [
            (
                Some((Guard::Stop, true)),
                " The stop still protects 75 of the position, all that is certain.",
            ),
            (
                Some((Guard::Target, true)),
                " Only a target is set for this position, no stop-loss. The target still closes 75 of the position, all that is certain, when it is reached.",
            ),
            (None, " A Close still sends 75, all that is certain."),
            (
                Some((Guard::Stop, false)),
                " The position book shows at least 75 long. The stop here was set for a short position and does not protect it. A Close still sends 75, all that is certain.",
            ),
        ] {
            assert_eq!(says(least, set), want);
        }
        let known = LegPosition::Net(75);
        assert_eq!(
            says(known, Some((Guard::Stop, true))),
            " The stop still protects the position."
        );
        assert_eq!(says(known, None), " A Close still closes all that is open.");
    }
}
