//! Exits: the worker a breach starts and clearing the stop. The orders
//! themselves go out through `sending`, as a Close's do.

use super::closing::Claim;
use super::guard::{subject_of, Guard};
use super::idle::Session;
use super::reconcile::may_turn_back;
use super::sending::{Halt, Sending};
use super::telling::{more_may_be_open, taker, waiting_part};
use super::{
    chunks, due, exit_chunk, run_mode, slkey, Due, ExitAttempt, ExitOutcome, Flatness, Gen, Inner,
    LegPosition, RiskMonitor, SentBy, BOOK_LAG_GRACE_MS, SL_UPDATE_EVENT,
};
use crate::risk::BreachReason;
use crate::scalping::store::{ExitLeg, SlState, SlUpsert, MODE_LIVE};
use crate::services::live_owner::LiveOwner;
use crate::strategy::tick_feed::Key;
use chrono::{DateTime, Utc};
use serde_json::json;
use std::sync::Arc;

/// Zero rows this far apart do not count together: the position may have
/// been opened and closed in between.
const ZERO_GAP_MS: i64 = 120_000;

/// A stop's exit, decided and ready to be sent.
struct Decided {
    leg: ExitLeg,
    /// The position it was decided on.
    held: LegPosition,
    /// The leg's record it was decided on, and whether a new one begins.
    known: Option<ExitAttempt>,
    anew: bool,
    parts: Vec<i64>,
}

/// The zero rows read for a leg, for one saved stop or for none.
pub(super) struct ZeroRows {
    gen: Option<Gen>,
    first: DateTime<Utc>,
    last: DateTime<Utc>,
}

/// Whether the stop is a short position's.
pub(super) fn protects_short(sl: &SlState) -> bool {
    sl.side.eq_ignore_ascii_case("SELL")
}

/// The side of the position the stop protects: 1 long, -1 short.
pub(super) fn protected_side(sl: &SlState) -> i64 {
    if protects_short(sl) {
        -1
    } else {
        1
    }
}

/// What became of a stop whose position is closed (`RiskMonitor::clear`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Cleared {
    Yes,
    /// It stays: the trader has changed it, or an order on its leg may still
    /// open a position it protects.
    No,
    /// It could not be removed from the database, so it is still enforced.
    Failed,
}

impl Inner {
    /// Notes a zero row of the leg, or that it is none any more, and answers
    /// whether it is still too new (`RiskMonitor::zero_row_too_new`).
    pub(super) fn zero_row(
        &mut self,
        key: &str,
        gen: Option<Gen>,
        zero_row: bool,
        now: DateTime<Utc>,
    ) -> bool {
        if !zero_row {
            self.zero_since.remove(key);
            return false;
        }
        // Zero for an earlier stop, or long ago, says nothing about the
        // position this stop protects now.
        let first = match self.zero_since.get(key) {
            Some(z) if z.gen == gen && (now - z.last).num_milliseconds() < ZERO_GAP_MS => z.first,
            _ => now,
        };
        let last = now;
        self.zero_since
            .insert(key.to_string(), ZeroRows { gen, first, last });
        (now - first).num_milliseconds() < BOOK_LAG_GRACE_MS
    }

    /// Whether the stop `gen` of a leg whose position is closed goes, and
    /// then whether the leg's orders stay. None: it stays. A replacement is
    /// never touched, nor the stop while an order on it may still fill, the
    /// page's own included, or one filled so lately that the position book may
    /// not show it yet. The orders go with the stop, unless the position book
    /// may yet show a position they have closed, which a Close would sell
    /// again, or does not show yet what they left: the next order would begin
    /// on a position that is not there.
    pub(super) fn lets_go(&self, key: &str, gen: Gen, now: DateTime<Utc>) -> Option<bool> {
        let stop = self.states.get(key).filter(|l| l.gen == gen)?;
        let side = protected_side(&stop.sl);
        let sent = self.attempts.get(key).map(|e| &e.attempt);
        let goes = !sent.is_some_and(|a| !a.ended() || a.unseen(side, now));
        let unseen_yet = |a: &ExitAttempt| a.expected() != Some(0) && !a.had_time(now);
        goes.then(|| sent.is_some_and(|a| may_turn_back(a, now) || unseen_yet(a)))
    }
}

impl RiskMonitor {
    pub(super) async fn run_exit(
        self: Arc<Self>,
        // Given back when this ends, after the clear: no price in between
        // can send a second exit for a leg that was just closed.
        claim: Claim,
        gen: Gen,
        sl: SlState,
        reason: Option<BreachReason>,
        ltp: f64,
    ) {
        let key = claim.key().to_string();
        let decided = self.decide_exit(&claim, gen, &sl).await;
        self.tell_reached(&key, gen, &sl);
        let outcome = match decided {
            Ok(exit) => self.send_decided(&claim, gen, &sl, exit).await,
            Err(nothing_to_send) => nothing_to_send,
        };
        let why = match reason {
            Some(BreachReason::Target) => "target",
            _ => "stop loss",
        };
        match &outcome {
            ExitOutcome::Flat => {
                tracing::info!(
                    "Scalping {} for {} found the position already flat; cleared",
                    why,
                    sl.symbol
                );
                self.clear_closed(&key, gen, &ExitLeg::of(&sl)).await;
            }
            ExitOutcome::Placed {
                orders,
                unconfirmed,
            } => {
                self.inner.lock().exit_sent(&key);
                tracing::info!(
                    "Scalping {} exit for {} sent in {} order(s) near {:.2} ({} unconfirmed); the stop stays until the position is flat",
                    why,
                    sl.symbol,
                    orders + unconfirmed,
                    ltp,
                    unconfirmed
                );
            }
            ExitOutcome::Waiting => {
                tracing::debug!(
                    "Scalping {} for {}: exit orders already cover the position",
                    why,
                    sl.symbol
                );
            }
            ExitOutcome::Refused(msg) => {
                self.inner.lock().note_problem(&key, msg);
                tracing::warn!(
                    "Scalping {} exit for {} was refused and the position is still open; the exit will be tried again: {}",
                    why,
                    sl.symbol,
                    msg
                );
            }
            ExitOutcome::Stale => {
                tracing::info!(
                    "Scalping {} for {}: the stop was changed, or you pressed Close or placed an order, while its exit was being decided; the stop sent nothing",
                    why,
                    sl.symbol
                );
                // Nothing went out: what is there now decides without a
                // cooldown.
                self.inner.lock().tries.remove(&key);
            }
        }
        drop(claim);
    }

    /// A position the book does not show: while orders of the leg may still
    /// fill the reconciler follows them; otherwise the leg is not flat on the book's
    /// word alone (an empty or lagging book right after an entry, a stale
    /// zero row, an unreadable row) and stays protected.
    fn unknown_position(
        &self,
        key: &str,
        sl: &SlState,
        unreadable: bool,
        known: Option<&ExitAttempt>,
    ) -> ExitOutcome {
        if known.is_some_and(|a| !a.ended()) {
            self.ask_for_a_pass();
            return ExitOutcome::Waiting;
        }
        self.alert_once(
            key,
            "unknown_position",
            format!(
                "{}: the broker's position book does not show this position{}, so OpenAlgo cannot tell whether it is still open. The {} stays and no exit is sent until the book shows it. Check the position at the broker.",
                subject_of(key, sl),
                if unreadable { " with a readable quantity" } else { "" },
                Guard::of_reached(sl).noun()
            ),
        );
        ExitOutcome::Refused("The position book does not show this position yet".into())
    }

    /// A leg read as flat that this stop's own exit orders did not close is
    /// flat only once the book has shown it so for BOOK_LAG_GRACE_MS: right
    /// after an entry the book can still carry an earlier, closed row of the
    /// same contract at zero (review P1-4). True while that grace runs; any
    /// other row resets it.
    pub(super) fn zero_row_too_new(&self, key: &str, gen: Option<Gen>, zero_row: bool) -> bool {
        let now = self.clock.now();
        self.inner.lock().zero_row(key, gen, zero_row, now)
    }

    /// Exit orders were sent but could not be saved: the trader is told,
    /// with whether the rest of the exit was held back.
    fn alert_unsaved(&self, key: &str, sl: &SlState, rest_held: bool) {
        self.alert_once(
            key,
            "persist",
            format!(
                "{}: exit orders were sent but could not be saved{}. The {} stays; check the order book at the broker.",
                subject_of(key, sl),
                if rest_held { ", so the rest of the exit was not sent" } else { "" },
                Guard::of_reached(sl).noun()
            ),
        );
    }

    /// The position is on the other side than the stop protects (the trader
    /// turned it, or closed it and opened the opposite one): an exit would
    /// close a position this stop was never set for. Told once per saved
    /// stop; there is nothing to tell of a row with neither level.
    pub(super) fn tell_other_side(&self, key: &str, gen: Gen, sl: &SlState, pos: LegPosition) {
        let Some(guard) = Guard::of(sl) else {
            return;
        };
        let side = |short: bool| if short { "short" } else { "long" };
        let is_short = pos.shown().is_some_and(|net| net < 0);
        let does = match guard {
            Guard::Target => "close",
            Guard::Stop | Guard::Both => "protect",
        };
        self.alert_once(
            key,
            &format!("other_side {}", gen.1),
            format!(
                "{}: it was set for a {} position, but the position is now {} {}. No exit is sent for it, and this {} does not {} it. Remove the {}, or set it again for the position you hold.",
                subject_of(key, sl),
                side(protects_short(sl)),
                pos.amount(),
                side(is_short),
                guard.noun(),
                does,
                guard.noun()
            ),
        );
    }

    /// Why the stop `u` the trader saves now is refused: orders followed here
    /// have just closed or turned the position it is for. The row it was set
    /// on is from before them, and it would take the place of the stop that
    /// protects what is held, or is about to be.
    pub fn stop_for_old_side(&self, u: &SlUpsert) -> Option<String> {
        let short = |s: &str| s.eq_ignore_ascii_case("SELL");
        let side = if u.side.as_deref().is_some_and(short) {
            -1
        } else {
            1
        };
        let key = slkey(&u.mode, &u.symbol, &u.exchange, &u.product);
        let now = self.clock.now();
        let inner = self.inner.lock();
        let a = &inner.attempts.get(&key)?.attempt;
        let net = a.expected().filter(|_| !a.had_time(now))?;
        // An order under way opens a position on its side again.
        let opens = || a.taking(-side).next().is_some();
        let what = match net * side {
            0 if !opens() => format!(
                "your last order has closed the position in {}, so there is nothing for it to close",
                u.symbol
            ),
            ..=-1 => format!(
                "your last order has changed the position in {} to {} {}, and it is for the other side",
                u.symbol,
                net.abs(),
                if net < 0 { "short" } else { "long" }
            ),
            _ => return None,
        };
        Some(format!(
            "The stop-loss or target was not saved: {}. Refresh the positions and set it on the row you see then.",
            what
        ))
    }

    /// Why this leg's exit cannot be attempted now, before anything is read
    /// or sent: no session for its side, a Live stop set on another session
    /// (LOG-07), or exit orders sent earlier that could not be read back.
    fn exit_blocked(&self, key: &str, sl: &SlState) -> Option<String> {
        if let Err(e) = self.gateway.authorised(run_mode(&sl.mode)) {
            self.inner.lock().session = Some(Session::SignedOut);
            let what = format!("its exit was not sent: {}", e);
            self.tell_not_through(key, SentBy::Stop, &e, &what);
            return Some(e);
        }
        if let Some(why) = self.owner_refusal(key, sl) {
            return Some(why);
        }
        self.inner
            .lock()
            .broken
            .contains(key)
            .then(|| "The exit orders sent earlier for it could not be read back".to_string())
    }

    /// LOG-07: a Live stop set on another broker or account than the session
    /// connected now is not exited through it; nothing is read or sent, the
    /// stop stays, and the trader is told once.
    fn owner_refusal(&self, key: &str, sl: &SlState) -> Option<String> {
        if sl.mode != MODE_LIVE {
            return None;
        }
        let active = LiveOwner::active(self.gateway.as_ref());
        let why = sl.owner.refusal(active.as_ref());
        // What is said beside this exit goes by the same answer.
        self.inner.lock().session = Some(Session::Of(active));
        let why = why?;
        self.alert_once(key, "owner", format!("{}: {}", subject_of(key, sl), why));
        Some(why)
    }

    /// The orders an exit of `qty` is sent in: whole lots, never above the
    /// freeze, and counted before they are built. More than
    /// `MAX_SPLIT_ORDERS` of them is refused like any exit that cannot go
    /// out (the stop stays managed), and the trader is told: the quantity
    /// is the broker's position book's, and a wrong one there must not
    /// become hundreds of orders.
    fn exit_orders(&self, key: &str, sl: &SlState, qty: i64) -> Result<Vec<i64>, ExitOutcome> {
        let chunk = exit_chunk(&self.symbols, &self.freeze, &sl.symbol, &sl.exchange, qty)
            .map_err(|why| {
                let what = format!("its exit of {} was not sent: {}", qty, why);
                self.tell_not_closed(key, SentBy::Stop, &why, &what);
                ExitOutcome::Refused(why)
            })?;
        chunks(qty, chunk).map_err(|why| {
            let noun = Guard::of_reached(sl).noun();
            self.alert_once(
                key,
                "too_many_orders",
                format!(
                    "{}: {}. That quantity is what the broker's position book shows. The {} stays. Check the position at the broker. Before you close it there, remove the {} here first.",
                    subject_of(key, sl), why, noun, noun
                ),
            );
            ExitOutcome::Refused(why)
        })
    }

    /// The leg a stop's exit is for. A Live one's orders are the session's
    /// they go through now, whose stop it is (`owner_refusal`): the row names
    /// no account, or another name for the same one, when it was saved before
    /// accounts were recorded as they are now. A session that names no
    /// account itself takes nothing away from what the row says: the books
    /// of another account must not settle this stop (LOG-07). A row that names
    /// no broker says nothing: without the session's name the orders on
    /// record would count as another broker's, and be sent again.
    fn leg_of_stop(&self, sl: &SlState) -> ExitLeg {
        let mut leg = ExitLeg::of(sl);
        let session = LiveOwner::active(self.gateway.as_ref());
        let live = sl.mode == MODE_LIVE;
        let named = |s: &LiveOwner| live && (!s.account.is_empty() || sl.owner.broker.is_empty());
        if let Some(session) = session.filter(named) {
            leg.owner = session;
        }
        leg
    }

    /// Decides the exit of one leg, in the mode it was opened in: its net
    /// position, and whole-lot, freeze-safe MARKET orders for what the orders
    /// sent earlier neither filled nor may still fill. `Err`: nothing is to
    /// be sent, and why.
    async fn decide_exit(
        &self,
        claim: &Claim,
        gen: Gen,
        sl: &SlState,
    ) -> Result<Decided, ExitOutcome> {
        let key = claim.key();
        if let Some(why) = self.exit_blocked(key, sl) {
            return Err(ExitOutcome::Refused(why));
        }
        let leg = self.leg_of_stop(sl);
        let known = self.record_of(&leg).map_err(|why| {
            let text = format!("{}: {}", subject_of(key, sl), why);
            self.alert_once(key, "owner", text);
            ExitOutcome::Refused(why)
        })?;
        let read_at = self.clock.now();
        let held = self
            .held_to_exit(claim, gen, sl, (&leg, known.as_ref()))
            .await?;
        let net = held.shown().unwrap_or_default();
        let known = self.record_since(&leg, known);
        let known = known.map_err(ExitOutcome::Refused)?;
        let due = due(known.as_ref(), net, read_at);
        let other_side = net != 0 && (net < 0) != protects_short(sl);
        if other_side && matches!(due, Due::Send { .. }) {
            // Not while the orders sent say that the book is behind.
            self.tell_other_side(key, gen, sl, held);
            let why = "The position is on the other side";
            return Err(ExitOutcome::Refused(why.into()));
        }
        if let Some(a) = known.as_ref().filter(|_| !other_side) {
            let waiting = a.waiting(net, due);
            self.raise(waiting_part((key, sl), a, waiting, (held, read_at)));
        }
        let (quantity, anew) = match due {
            Due::Send { quantity, anew } => (quantity, anew),
            Due::Covered => {
                // What covers it may have ended: ask the order book now.
                self.ask_for_a_pass();
                let rests = self.inner.lock().exit_rests(key, sl, read_at);
                self.raise(rests);
                return Err(ExitOutcome::Waiting);
            }
            Due::Flat => return Err(ExitOutcome::Flat),
        };
        Ok(Decided {
            parts: self.exit_orders(key, sl, quantity)?,
            known,
            anew,
            leg,
            held,
        })
    }

    /// The position the stop `sl` is to close, as the book shows it, 0 when it
    /// is proven flat; `known`: the orders sent for it earlier. `Err` when the
    /// book does not say, the leg is not this claim's any more, or the stop
    /// is not there any more (LOG-06: the trader may have edited or replaced
    /// it meanwhile).
    async fn held_to_exit(
        &self,
        claim: &Claim,
        gen: Gen,
        sl: &SlState,
        (leg, known): (&ExitLeg, Option<&ExitAttempt>),
    ) -> Result<LegPosition, ExitOutcome> {
        let key = claim.key();
        let read = self.read_leg(leg, known).await;
        if !claim.holds() {
            return Err(ExitOutcome::Stale);
        }
        let (pos, flat) = read.map_err(|why| {
            self.tell_book_unread(key, sl, &why);
            ExitOutcome::Refused(format!("the position book could not be read: {}", why))
        })?;
        // This stop's own orders closed it, or zero has to last.
        let own = known.is_some_and(|a| a.closed_for(gen));
        if self.zero_row_too_new(key, Some(gen), flat == Flatness::Flat && !own) {
            return Err(ExitOutcome::Waiting);
        }
        // Levels nobody has decided about yet: this read may do it, and a stop
        // set by it takes the place of this one.
        self.decide_levels(leg, Some(pos)).await;
        let held = match flat {
            Flatness::Open(_) => pos,
            Flatness::Flat if own || pos != LegPosition::Missing => LegPosition::Net(0),
            _ => {
                let unreadable = pos == LegPosition::Unreadable;
                return Err(self.unknown_position(key, sl, unreadable, known));
            }
        };
        if self.inner.lock().states.get(key).map(|l| l.gen) != Some(gen) {
            return Err(ExitOutcome::Stale);
        }
        Ok(held)
    }

    async fn send_decided(
        &self,
        claim: &Claim,
        gen: Gen,
        sl: &SlState,
        exit: Decided,
    ) -> ExitOutcome {
        let sent_before = exit.known.as_ref().filter(|_| !exit.anew);
        let quantity = exit.parts.iter().sum();
        let whole = self.closes_all((&exit.leg, exit.held), sent_before, quantity);
        let sending = Sending {
            claim,
            leg: &exit.leg,
            by: SentBy::Stop,
            stop: Some(gen),
            held: exit.held,
            known: exit.known,
            anew: exit.anew,
            whole,
        };
        let sent = self.send_exit(&sending, &exit.parts).await;
        if matches!(sent.halt, None | Some(Halt::Overtaken)) && !sent.parts.is_empty() {
            self.tell_had_fired(claim.key(), gen, sl, &sent);
        }
        if matches!(exit.held, LegPosition::AtLeast(_)) && !sent.parts.is_empty() {
            let message = format!(
                "{}: {} was sent. {}",
                subject_of(claim.key(), sl),
                sent.quantity(),
                more_may_be_open(&exit.leg)
            );
            self.alert_once(claim.key(), &format!("part {}", gen.1), message);
        }
        self.stop_outcome(claim.key(), sl, sent)
    }

    /// What a stop's exit came to, with the trader told of what was sent or
    /// held back unsaved.
    fn stop_outcome(&self, key: &str, sl: &SlState, sent: super::sending::Sent) -> ExitOutcome {
        let first = sent.parts.is_empty();
        match sent.halt {
            Some(Halt::GaveWay) => ExitOutcome::Stale,
            // Decided again at the next price, on the record as it is then.
            Some(Halt::Overtaken) if first => ExitOutcome::Stale,
            None | Some(Halt::Overtaken) => ExitOutcome::Placed {
                orders: sent.accepted(),
                unconfirmed: sent.parts.len() - sent.accepted(),
            },
            Some(Halt::Refused(ref why)) => {
                self.inner.lock().exit_refused(key);
                let what = if first {
                    format!("{} refused its exit: {}", taker(key), why)
                } else {
                    format!(
                        "{} of {} went out and {} refused the rest: {}",
                        sent.quantity(),
                        sent.wanted,
                        taker(key),
                        why
                    )
                };
                self.tell_not_closed(key, SentBy::Stop, why, &what);
                ExitOutcome::Refused(what)
            }
            Some(Halt::StopGone) if first => ExitOutcome::Stale,
            Some(Halt::StopGone) => {
                self.alert_once(
                    key,
                    "removed",
                    format!(
                        "{}: it was removed while its exit was being sent. {} of {} went out and the rest was not sent. Check the position, and close what is left if you want to be out.",
                        subject_of(key, sl),
                        sent.quantity(),
                        sent.wanted
                    ),
                );
                ExitOutcome::Refused("It was removed while its exit was being sent".into())
            }
            Some(Halt::NotSaved) => {
                self.alert_once(
                    key,
                    "persist",
                    format!(
                        "{}: its exit could not be saved in OpenAlgo's data folder, so {} was not sent. The position is still open. The disk may be full, or the database busy for a moment: it is {}. If it does not go through, close the position yourself, a Live one in your broker's app, and remove the {} here first.",
                        subject_of(key, sl),
                        if first { "it" } else { "the rest of it" },
                        Guard::of_reached(sl).tried_again(),
                        Guard::of_reached(sl).noun()
                    ),
                );
                ExitOutcome::Refused("The exit could not be saved before sending".into())
            }
            Some(Halt::AnswerNotSaved { rest }) => {
                self.alert_unsaved(key, sl, rest);
                if rest {
                    return ExitOutcome::Refused("The exit orders could not be saved".into());
                }
                ExitOutcome::Placed {
                    orders: sent.accepted(),
                    unconfirmed: sent.parts.len() - sent.accepted(),
                }
            }
        }
    }

    /// The position of a leg was just closed, or found closed: its stop goes.
    /// The trader is told, once, when it cannot be removed. A row with neither
    /// level that stays closes nothing.
    pub(super) async fn clear_closed(&self, key: &str, gen: Gen, leg: &ExitLeg) -> Cleared {
        let now = self.clock.now();
        self.inner.lock().note_closed(key, now);
        let cleared = self.clear(key, gen, leg).await;
        let stays = || {
            let inner = self.inner.lock();
            let noun = inner.guard(key)?.noun();
            Some((inner.subject(key, SentBy::Stop), noun))
        };
        let failed = cleared == Cleared::Failed;
        if let Some((subject, noun)) = failed.then(stays).flatten() {
            self.alert_once(
                key,
                "not_removed",
                format!(
                    "{}: the position is closed, but its {} could not be removed because OpenAlgo could not write to its data folder. The {} is still active and would also close a new position in this contract. Check that the disk has free space. If the {} is still listed after that, remove it yourself.",
                    subject, noun, noun, noun
                ),
            );
        }
        cleared
    }

    /// The stop of a closed leg goes (`take_off`): the one the exit was decided
    /// on, when nothing speaks against it (`Inner::lets_go`).
    pub(super) async fn clear(&self, key: &str, gen: Gen, leg: &ExitLeg) -> Cleared {
        let goes = |inner: &Inner, now| inner.lets_go(key, gen, now);
        let tell = |troubled| self.tell_closed(key, troubled);
        self.take_off((key, gen), leg, goes, tell).await
    }

    /// Forget the stop `gen` of a leg: its row, its state, its subscription
    /// when no other leg needs the instrument, then tell the terminal. `goes`:
    /// whether it still goes, and then whether the leg's orders stay. `tell`:
    /// the word to the trader, with whether one about the leg is open. One the
    /// database does not let go of stays enforced: the next start would bring
    /// it back.
    pub(super) async fn take_off(
        &self,
        (key, gen): (&str, Gen),
        leg: &ExitLeg,
        goes: impl FnOnce(&Inner, DateTime<Utc>) -> Option<bool>,
        tell: impl FnOnce(bool),
    ) -> Cleared {
        // In turn with the writes of the leg's orders: none is added, the
        // page's own included, while the stop goes.
        let writers = self.writers(key);
        let turn = writers.attempt.lock().await;
        let (keep_orders, ended) = {
            let now = self.clock.now();
            let inner = self.inner.lock();
            let Some(keep_orders) = goes(&inner, now) else {
                return Cleared::No;
            };
            let sent = inner.attempts.get(key);
            let ended = sent.map(|e| e.attempt.children.clone());
            (keep_orders, ended.unwrap_or_default())
        };
        if !keep_orders {
            self.keep_numbers(leg, ended).await;
        }
        // On the blocking pool: a busy database holds no async worker.
        let store = self.store.clone();
        let deleted = tokio::task::spawn_blocking(move || store.delete_sl_exact(gen, keep_orders))
            .await
            .unwrap_or_else(|e| Err(crate::error::AppError::Internal(e.to_string())));
        match deleted {
            Ok(true) => {}
            Ok(false) => {
                // Edited since: the new stop stays, and decides next tick.
                return Cleared::No;
            }
            Err(e) => {
                tracing::error!(
                    "Scalping stop for {} could not be removed: {}",
                    leg.symbol,
                    e
                );
                return Cleared::Failed;
            }
        }
        let symkey: Key = (leg.symbol.clone(), leg.exchange.clone());
        let now = self.clock.now();
        let (forgotten, troubled) = {
            let mut inner = self.inner.lock();
            let troubled = inner.troubled.remove(key);
            if inner.states.get(key).map(|l| l.gen) == Some(gen) {
                inner.states.remove(key);
                if !keep_orders {
                    inner.attempts.remove(key);
                }
                inner.moves += 1;
                // A sync reading the stops now may have read this row
                // before its delete: it reads again (`install`).
                inner.clears += 1;
            }
            drop(turn);
            drop(writers);
            inner.prune(now);
            let needed = inner.wanted().contains(&symkey);
            let unsubscribe = !needed && inner.subscribed.remove(&symkey);
            (unsubscribe.then_some(symkey), troubled)
        };
        tell(troubled);
        if let (Some(src), Some(k)) = (&self.prices, forgotten) {
            src.unsubscribe(std::slice::from_ref(&k)).await;
        }
        self.ui
            .emit(
                SL_UPDATE_EVENT,
                json!({
                    "symbol": leg.symbol,
                    "exchange": leg.exchange,
                    "product": leg.product,
                    "cleared": true,
                }),
            )
            .await;
        Cleared::Yes
    }
}
