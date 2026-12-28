//! An exit that has not got through, for as long as it lasts: what the row
//! of its stop says, to a page opened later too (web `StopExit`), the trader
//! told again of an order nobody has confirmed, and what is said when the
//! stop went away, or was changed, while its orders were on their way.

use super::exits::protected_side;
use super::rest::{without_a_book, TRIED_AGAIN};
use super::sending::Sent;
use super::telling::{late, order_words, quoted, sentence, subject, taker, Alert};
use super::{child_key, run_mode, ChildState, ExitChild, Gen, Inner, LegExit, RiskMonitor, SentBy};
use crate::scalping::store::{ExitLeg, SlState, MODE_LIVE};
use crate::scalping::unconfirmed::{mode_word, way_out, MARK_IT};
use crate::strategy::dispatch::RunMode;
use chrono::{DateTime, Utc};

/// When the trader is told again of an order without a definite answer.
const REMIND_AFTER_MS: [i64; 2] = [300_000, 900_000];

/// What the stop of a leg could not finish.
pub struct Unfinished {
    /// `retrying`, `needs_you` or `needs_you_retrying`, as on the web.
    pub state: &'static str,
    pub message: String,
}

/// An order of a leg that is due to be told of again.
struct Reminder {
    key: String,
    leg: ExitLeg,
    /// The side of the position it may have closed (1 long, -1 short).
    side: i64,
    order: ExitChild,
    /// The reasons it is raised for: open still, and gone.
    open: String,
    gone: String,
    minutes: i64,
}

impl Reminder {
    /// The position book, at `shown`, has no position left that the order
    /// could close.
    fn is_gone(&self, shown: Option<i64>) -> bool {
        shown.is_some_and(|net| net * self.side <= 0)
    }
}

impl Inner {
    /// What the stop of the leg `key` could not finish: an order that takes
    /// from its position and that nobody has confirmed for a while, and what
    /// became of its last try when that did not get through.
    pub(super) fn unfinished(&self, key: &str, now: DateTime<Utc>) -> Option<Unfinished> {
        let stop = self.states.get(key)?;
        let unclear = self.unclear(key, &stop.sl, now);
        let refused = self.problem(key, stop.gen, now).map(|what| {
            if self.is_sent_again(key) {
                return format!(
                    "An earlier exit did not get through: {}. It was sent again and has not filled yet.",
                    quoted(what)
                );
            }
            format!(
                "The last exit did not get through: {}. It is {}.",
                quoted(what),
                TRIED_AGAIN
            )
        });
        let state = match (&unclear, &refused) {
            (Some(_), Some(_)) => "needs_you_retrying",
            (Some(_), None) => "needs_you",
            (None, Some(_)) => "retrying",
            (None, None) => return None,
        };
        let said: Vec<String> = [unclear, refused].into_iter().flatten().collect();
        Some(Unfinished {
            state,
            message: said.join(" "),
        })
    }

    /// What is said of the first order nobody has confirmed that takes from
    /// the position the stop `sl` protects.
    fn unclear(&self, key: &str, sl: &SlState, now: DateTime<Utc>) -> Option<String> {
        let e = self.attempts.get(key)?;
        let side = protected_side(sl);
        let mut taking = e.attempt.taking(side);
        let order = taking.find(|c| c.state == ChildState::Unconfirmed && late(c, now))?;
        Some(format!(
            "{} has not confirmed {}, so that part is not sent again.{} {}",
            sentence(taker(key)),
            order_words(order),
            self.of_the_rest(key, side),
            self.next_step(key, &e.leg, side)
        ))
    }

    /// What the trader does about an order of `leg` nobody has confirmed, which
    /// may take from the position on `side`.
    pub(super) fn next_step(&self, key: &str, leg: &ExitLeg, side: i64) -> String {
        if self.is_blind(&leg.mode) {
            without_a_book(key, self.left(key, side))
        } else if !self.has_a_stop_for(key, side) {
            way_out(leg, "press Close again")
        } else if leg.mode == MODE_LIVE {
            format!("{}, and the stop does not wait for it any longer.", MARK_IT)
        } else {
            "OpenAlgo looks for it in the order book. If it was not placed, the stop does not wait for it any longer.".to_string()
        }
    }

    /// The orders of `mode` that may have closed a position and have had no
    /// definite answer for so long that the trader is told again. `opened`:
    /// when OpenAlgo was started, which tells of them anew by itself.
    fn reminders(&self, mode: RunMode, opened: DateTime<Utc>, now: DateTime<Utc>) -> Vec<Reminder> {
        let legs = self.attempts.iter();
        let of_mode = legs.filter(|(_, e)| run_mode(&e.leg.mode) == mode);
        of_mode
            .flat_map(|(key, e)| self.reminders_of(key, e, opened, now))
            .collect()
    }

    fn reminders_of(
        &self,
        key: &str,
        e: &LegExit,
        opened: DateTime<Utc>,
        now: DateTime<Utc>,
    ) -> Vec<Reminder> {
        let side = self.held_side(key, &e.attempt);
        let orders = e.attempt.children.iter().enumerate();
        let lost = orders.filter(|(_, c)| c.state == ChildState::Unconfirmed && c.signed(side) < 0);
        let due = lost.filter_map(|(i, c)| {
            let waited = (now - c.placed_at.max(opened)).num_milliseconds();
            let nth = REMIND_AFTER_MS
                .iter()
                .filter(|after| waited >= **after)
                .count();
            // Of an order of the page its own end is told, of the exits theirs.
            let kind = if c.by == SentBy::Entry {
                "page_again"
            } else {
                "again"
            };
            let order = child_key(key, &e.attempt.id, i);
            let open = format!("{} {} {}", kind, nth, order);
            (nth > 0 && !self.raised(key, &open)).then(|| Reminder {
                key: key.to_string(),
                leg: e.leg.clone(),
                side,
                order: c.clone(),
                open,
                gone: format!("{} 0 {}", kind, order),
                minutes: (now - c.placed_at).num_minutes(),
            })
        });
        due.collect()
    }

    /// What `r` says when the position book shows `shown` of its leg (none:
    /// it does not say).
    fn reminds(&self, r: &Reminder, shown: Option<i64>) -> Alert {
        let order = order_words(&r.order);
        let head = format!(
            "{}: {} has still not confirmed {}, sent {} minutes ago",
            subject(&r.key, r.order.by),
            taker(&r.key),
            order,
            r.minutes
        );
        let left = self.left(&r.key, r.side);
        let next = self.next_step(&r.key, &r.leg, r.side);
        if r.is_gone(shown) {
            let message = format!(
                "{}. The position book shows no open position any more, so that order may have closed it. Until it is settled, a stop on this contract may send nothing. {}",
                head, next
            );
            return Alert::new(&r.key, r.gone.as_str(), message);
        }
        let message = format!(
            "{}, and {}. That part is not sent again.{} {}",
            head,
            if shown.is_some() {
                "the position still shows open"
            } else {
                "the position book does not say whether the position is still open"
            },
            self.of_the_rest(&r.key, r.side),
            next
        );
        Alert::new(&r.key, r.open.as_str(), message).leaves(r.side, left)
    }
}

impl RiskMonitor {
    /// What the row of the stop of the leg `key` says of its exit; none while
    /// there is nothing to say.
    pub fn unfinished(&self, key: &str) -> Option<Unfinished> {
        let now = self.clock.now();
        self.inner.lock().unfinished(key, now)
    }

    /// Tells the trader again of the orders of `mode` that nobody has
    /// confirmed for a long while, and whether their positions still show
    /// open: at the end of a pass of the order reconciler.
    pub(super) async fn remind(&self, mode: RunMode) {
        let now = self.clock.now();
        let due = self.inner.lock().reminders(mode, self.opened, now);
        if due.is_empty() {
            return;
        }
        // What it shows, the reads know.
        let read = self.positions(mode_word(mode)).await.is_ok();
        for r in due {
            let alert = {
                let mut inner = self.inner.lock();
                let shown = read.then(|| inner.reads.shown(&r.leg)).flatten();
                if r.is_gone(shown) {
                    // Said once, and this time is over all the same.
                    inner.alerted.insert(format!("{}|{}", r.key, r.open));
                }
                inner.reminds(&r, shown)
            };
            self.raise([alert]);
        }
    }

    /// All of an exit went out, and the stop `gen` it was for is not there
    /// any more, or is another one: the trader was at the row meanwhile, and
    /// is told that it had fired already.
    pub(super) fn tell_had_fired(&self, key: &str, gen: Gen, sl: &SlState, sent: &Sent) {
        let there = self.inner.lock().states.get(key).map(|l| l.gen);
        let (did, now) = match there {
            Some(there) if there == gen => return,
            Some(_) => (
                "changed",
                "The new level protects only what that exit leaves of the position.",
            ),
            None => ("removed", "It sends nothing more."),
        };
        let unclear: i64 = {
            let lost = sent.parts.iter().filter(|p| !p.confirmed);
            lost.map(|p| p.quantity).sum()
        };
        let unclear = match unclear {
            0 => String::new(),
            q => format!(", {} of it without a clear answer", q),
        };
        let message = format!(
            "Scalping stop for {} {}: it had already fired when you {} it. Its exit of {} was sent{}. {} Check the order book and the position.",
            sl.symbol, sl.exchange, did, sent.quantity(), unclear, now
        );
        self.alert_once(key, &format!("fired {}", gen.1), message);
    }
}
