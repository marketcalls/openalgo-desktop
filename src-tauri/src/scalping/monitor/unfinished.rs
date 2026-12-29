//! An exit that has not got through, for as long as it lasts: what the row
//! of its stop says, to a page opened later too (web `StopExit`), the trader
//! told again of an order nobody has confirmed, and what is said when the
//! stop went away, or was changed, while its orders were on their way.

use super::exits::protected_side;
use super::guard::{subject_of, Guard};
use super::rest::{without_a_book, Rest};
use super::sending::Sent;
use super::telling::{late, may_take, order_words, quoted, sentence, taker, Alert};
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
    /// The side of the position it may have closed (1 long, -1 short; 0: not
    /// known).
    side: i64,
    order: ExitChild,
    /// The reasons it is raised for: open still, and gone.
    open: String,
    gone: String,
    minutes: i64,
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
            let then = if self.has_prices(stop, now) {
                Guard::of_reached(&stop.sl).tried_again()
            } else {
                "not tried again before prices reach OpenAlgo".to_string()
            };
            format!(
                "The last exit did not get through: {}. It is {}.",
                quoted(what),
                then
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
        let e = self.sent_for(key, sl)?;
        let side = protected_side(sl);
        let rest = self.rest(key, side, now);
        let mut taking = e.attempt.taking(side);
        let order = taking.find(|c| c.state == ChildState::Unconfirmed && late(c, now))?;
        Some(format!(
            "{} has not confirmed {}, so that part is not sent again.{} {}",
            sentence(taker(key)),
            order_words(order),
            rest.says(),
            self.next_step(key, &e.leg, side, &rest)
        ))
    }

    /// What the trader does about an order of `leg` nobody has confirmed, which
    /// may have taken from the position on the side it `was`; that stands like
    /// `rest` now.
    pub(super) fn next_step(&self, key: &str, leg: &ExitLeg, was: i64, rest: &Rest) -> String {
        if self.is_blind(&leg.mode) {
            return without_a_book(key, rest);
        }
        if rest.is_turned() && !rest.is_nothing() {
            return "Check the order book and the position.".to_string();
        }
        let Some(guard) = self.guard_for(key, was) else {
            return way_out(leg, "press Close again");
        };
        let waits = format!("the {} does not wait for it any longer", guard.noun());
        if leg.mode == MODE_LIVE {
            format!("{}, and {}.", MARK_IT, waits)
        } else {
            format!(
                "OpenAlgo looks for it in the order book. If it was not placed, {}.",
                waits
            )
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
        let takes = |c: &ExitChild| may_take(&e.attempt, c, side);
        let lost = orders.filter(|(_, c)| c.state == ChildState::Unconfirmed && takes(c));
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

    /// What `r` says. `read`: the position book has just been read for it. Then
    /// the position is gone, on the other side, or as it was; without it nobody
    /// knows, and only what is sent for it is said.
    fn reminds(&mut self, r: &Reminder, read: bool, now: DateTime<Utc>) -> Alert {
        let order = order_words(&r.order);
        let head = format!(
            "{}: {} has still not confirmed {}, sent {} minutes ago",
            self.subject(&r.key, r.order.by),
            taker(&r.key),
            order,
            r.minutes
        );
        let rest = self.rest(&r.key, r.side, now);
        let next = self.next_step(&r.key, &r.leg, r.side, &rest);
        let is_gone = matches!(rest, Rest::Gone { .. });
        if read && is_gone {
            // Said once, and this time is over all the same.
            self.alerted.insert(format!("{}|{}", r.key, r.open));
            let message = format!(
                "{}. The position book shows no open position any more, so that order may have closed it. Until it is settled, a stop or a target on this contract may send nothing. {}",
                head, next
            );
            return Alert::new(&r.key, r.gone.as_str(), message).leaves(r.side, rest);
        }
        if read && rest.is_turned() {
            let message = format!("{}. It may have filled.{} {}", head, rest.says(), next);
            return Alert::new(&r.key, r.open.as_str(), message).leaves(r.side, rest);
        }
        let is_open = match self.reads.shown(&r.leg) {
            Some(_) if read => "the position still shows open",
            _ => "the position book does not say whether the position is still open",
        };
        let head = format!("{}, and {}. That part is not sent again.", head, is_open);
        if is_gone || rest.is_turned() {
            // By a read from before: nobody can say it now.
            return Alert::new(&r.key, r.open.as_str(), format!("{} {}", head, next));
        }
        let message = format!("{}{} {}", head, rest.says(), next);
        Alert::new(&r.key, r.open.as_str(), message).leaves(r.side, rest)
    }
}

impl RiskMonitor {
    /// What the row of the stop of the leg `key` says of its exit; none while
    /// there is nothing to say.
    pub fn unfinished(&self, key: &str) -> Option<Unfinished> {
        self.ask_who_now();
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
            let alert = self.inner.lock().reminds(&r, read, now);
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
                "What you set now counts only for what that exit leaves of the position.",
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
            "{}: it had already fired when you {} it. Its exit of {} was sent{}. {} Check the order book and the position.",
            subject_of(key, sl), did, sent.quantity(), unclear, now
        );
        self.alert_once(key, &format!("fired {}", gen.1), message);
    }
}
