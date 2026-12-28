//! Following the legs' orders in the broker's book (the order reconciler's
//! owner side): which orders the monitor owns, folding a book read into
//! each exit attempt, holding a Live exit whose placement is unconfirmed,
//! and, once its orders ended, clearing a leg that is flat or ending the
//! attempt the position book agrees with.

use super::exits::{protects_short, Cleared};
use super::telling::{begins, taker};
use super::{
    child_key, fold_child, leg_position, run_mode, ChildState, ExitAttempt, ExitChild, Gen, Inner,
    LegPosition, RiskMonitor, SentBy, BOOK_LAG_GRACE_MS,
};
use crate::scalping::store::{ExitLeg, Store};
use crate::scalping::unconfirmed::mode_word;
use crate::services::order_reconciler::{
    held_message, part_unread, Absence, BookSnapshot, Found, HeldOrder, OrderOwner, Unconfirmed,
    STILL_ON_ITS_WAY,
};
use crate::strategy::dispatch::{BookOrder, RunMode};
use chrono::{DateTime, Utc};
use serde_json::Value;
use std::collections::HashSet;
use std::sync::Weak;

/// How long after its orders ended the position book has to agree with an
/// attempt, before it is taken as it stands: past the grace it has to catch
/// up, with room for a zero row to last as long.
const FOLLOW_MS: i64 = BOOK_LAG_GRACE_MS + 15_000;

/// One leg as a reconcile pass follows its exit orders.
struct LegPass<'a> {
    key: &'a str,
    leg: &'a ExitLeg,
    mode: RunMode,
    book: &'a BookSnapshot,
}

/// What following one exit order found: whether it changed, and whether it
/// is still unresolved.
#[derive(Default)]
struct Followed {
    changed: bool,
    unresolved: usize,
}

/// What the position book makes of an attempt whose orders have all ended.
#[derive(Debug, PartialEq)]
pub(super) enum Settled {
    /// Nothing yet: the book is behind the orders, or they filled nothing.
    Wait,
    /// It shows what the orders left of the position: they have no more say.
    Over,
    /// The position the stop protects is closed: the stop goes too.
    Closed(Gen),
    /// It shows zero, and the stop was saved after the orders were sent: it
    /// goes too once zero has lasted.
    Zero(Gen),
}

impl Inner {
    /// Whether the reconciler still follows an attempt: until it has ended
    /// and left the row (`settled`), so none is kept for ever beside a stop
    /// whose position it does not know any more. Only one whose exits were
    /// all refused stays with its stop, and there is nothing to follow in it.
    fn follows(&self, key: &str, a: &ExitAttempt) -> bool {
        !a.only_refused() || a.has_levels() || !self.states.contains_key(key)
    }
}

/// The orders of `a` ended so long ago that the position book is not behind
/// them any more.
pub(super) fn past_following(a: &ExitAttempt, now: DateTime<Utc>) -> bool {
    a.settled_at
        .is_none_or(|t| (now - t).num_milliseconds() >= FOLLOW_MS)
}

/// Whether the position book may still show a position the orders of `a` have
/// closed since, though it shows the one they left: it can have stood there
/// before them, when they filled both ways.
pub(super) fn may_turn_back(a: &ExitAttempt, now: DateTime<Utc>) -> bool {
    a.both_ways() && !past_following(a, now)
}

impl RiskMonitor {
    /// Whether a leg of this mode has an exit the reconciler follows.
    pub fn has_working_exits(&self, mode: RunMode) -> bool {
        let inner = self.inner.lock();
        let mut attempts = inner.attempts.iter();
        attempts.any(|(k, e)| run_mode(&e.leg.mode) == mode && inner.follows(k, &e.attempt))
    }

    /// Which of these broker order ids are this monitor's exit orders. After a
    /// sign-in the order reconciler may ask before the records are read back:
    /// the saved ones are read for it then, and an error says that they cannot
    /// be. One that is there and makes no sense names no order, as once the
    /// monitor has read it (the trader is told of it there): an error for it
    /// would keep every owner from finding its orders until that stop is gone.
    pub fn owned_among(&self, order_ids: &[String]) -> crate::error::Result<HashSet<String>> {
        let numbers = |a: &ExitAttempt| -> Vec<String> {
            let each = a.children.iter().filter_map(|c| c.order_id.clone());
            each.collect()
        };
        let (mut mine, loaded): (HashSet<String>, bool) = {
            let inner = self.inner.lock();
            let attempts = inner.attempts.values();
            let known = attempts.flat_map(|e| numbers(&e.attempt)).collect();
            (known, inner.loaded)
        };
        if !loaded {
            let saved = self.store.legs(None)?;
            let saved = saved.iter().filter_map(|sl| sl.exit_attempt.as_deref());
            let read = saved.filter_map(|text| serde_json::from_str::<ExitAttempt>(text).ok());
            mine.extend(read.flat_map(|a| numbers(&a)));
        }
        let asked = order_ids.iter().filter(|id| mine.contains(*id));
        Ok(asked.cloned().collect())
    }

    /// Fold one book row into an order of the leg. One that may work on
    /// behind a refused cancel or change is held for the trader while their
    /// order book says rejected: nothing in it will say when it ended.
    fn fold_row(&self, p: &LegPass<'_>, akey: &str, child: &mut ExitChild, b: &BookOrder) {
        let before = child.change_refused;
        fold_child(child, b);
        if !child.change_refused {
            self.absence.forget(akey);
            if child.state == ChildState::Dead && child.by != SentBy::Entry {
                // `heard` tells of its end.
                self.forget_order_told(p.key, akey);
                return;
            }
            let how = match child.state {
                ChildState::Filled => "has filled",
                ChildState::Dead => "was cancelled or rejected",
                _ => "is in the order book",
            };
            let how = format!("order {} {}", b.order_id, how);
            self.tell_order_over(p.key, (child.by, akey), &how);
            return;
        }
        if !before {
            // Held for another reason until now, if at all.
            self.absence.forget(akey);
        }
        let u = exit_unconfirmed(p.leg, child);
        if self.absence.hold(akey, akey, &u, p.book.read_at) {
            let msg = change_refused_message(p.leg, child, &b.order_id);
            self.tell_held(p, "change", akey, msg);
        }
    }

    /// An accepted order, an exit or the page's own: folded from the book
    /// or, once the book no longer shows it (a day order past the session, a
    /// book that dropped it), judged absent; never left working silently
    /// (review P1-5).
    async fn follow_accepted(
        &self,
        p: &LegPass<'_>,
        akey: &str,
        id: &str,
        child: &mut ExitChild,
        live: &mut HashSet<String>,
    ) -> Followed {
        let mut f = Followed::default();
        // An answer recorded since the book was read: no other order without
        // one is taken for this row.
        p.book.keep(id);
        live.insert(akey.to_string());
        if let Some(b) = p.book.by_id(id) {
            let before = child.clone();
            self.fold_row(p, akey, child, b);
            f.changed = *child != before;
            return f;
        }
        let u = exit_unconfirmed(p.leg, child);
        match self.absence.judge(akey, akey, p.mode, p.book, &u).await {
            Absence::NotPlaced => {
                self.absence.forget(akey);
                tracing::warn!(
                    "Scalping order {} for {} is no longer in the broker's books; it ended",
                    id,
                    p.leg.symbol
                );
                child.state = ChildState::Dead;
                f.changed = true;
            }
            Absence::Wait => {}
            Absence::Hold { alert } => {
                f.unresolved += 1;
                if alert {
                    let what = if p.book.leaves_out(&p.leg.exchange) {
                        part_unread(&p.leg.exchange, "has filled")
                    } else {
                        "the broker's order book no longer shows it. It is not sent again. Check the order book and trade book; if it is not there, mark it as not placed on the Health page to resume protection.".to_string()
                    };
                    let msg = format!(
                        "{} {}: order {} ({} {}) was accepted, but {}",
                        begins(child.by),
                        p.leg.symbol,
                        id,
                        child.action,
                        child.qty,
                        what
                    );
                    self.tell_held(p, held_kind(child.by), akey, msg);
                }
            }
        }
        f
    }

    /// An exit order the broker did not confirm, one of `waiting` alike of
    /// the leg: matched to one order in the book, judged absent, or held when
    /// several orders match it.
    async fn find_unconfirmed(
        &self,
        p: &LegPass<'_>,
        akey: &str,
        child: &mut ExitChild,
        waiting: usize,
        live: &mut HashSet<String>,
    ) -> Followed {
        let mut f = Followed::default();
        live.insert(akey.to_string());
        let u = exit_unconfirmed(p.leg, child);
        // Its time is noted before it is sent, so an order read earlier is
        // another one.
        let sent_at = child.placed_at;
        let taken =
            |id: &str| p.book.owned(id) || p.book.seen_before(id, sent_at) || self.is_an_exit(id);
        let found = match p.book.find(&u, &taken) {
            Found::Ambiguous(n) => p.book.either_one(&u, &taken, waiting).ok_or(n),
            Found::Order(b) => Ok(b),
            Found::Absent => Err(0),
        };
        match found {
            Ok(b) => {
                self.absence.forget(akey);
                p.book.claim(&b.order_id);
                child.order_id = Some(b.order_id.clone());
                if child.by == SentBy::Entry {
                    self.list_traded(p.leg).await;
                }
                self.fold_row(p, akey, child, b);
                f.changed = true;
            }
            // A sandbox order waits for a price before it is recorded: until
            // it is answered its absence says nothing. A Live one is held
            // all the same, so that the trader is told of an exit without
            // an answer; it is never released this early.
            Err(0) if p.mode == RunMode::Sandbox && self.on_its_way(akey) => {
                self.absence.forget(akey);
                f.unresolved += 1;
            }
            Err(0) => {
                match self.absence.judge(akey, akey, p.mode, p.book, &u).await {
                    Absence::NotPlaced => {
                        self.absence.forget(akey);
                        tracing::warn!(
                            "Unconfirmed scalping order for {} is not in the broker's books after repeated checks: it was not placed",
                            p.leg.symbol
                        );
                        child.state = ChildState::Dead;
                        self.tell_order_over(p.key, (child.by, akey), "it was not placed");
                        f.changed = true;
                    }
                    Absence::Wait => f.unresolved += 1,
                    Absence::Hold { alert } => {
                        // Live: never on absence alone (P0-3). The leg
                        // stays protected and nothing more is sent for it.
                        f.unresolved += 1;
                        if alert {
                            let what = match child.by {
                                SentBy::Stop => "Scalping exit for",
                                by => begins(by),
                            };
                            let msg =
                                held_message(&format!("{} {}", what, p.leg.symbol), &u, p.book);
                            self.tell_held(p, held_kind(child.by), akey, msg);
                        }
                    }
                }
            }
            Err(n) => {
                f.unresolved += 1;
                let msg = format!(
                    "{} {}: {} orders in the order book match an order {} did not confirm, and nothing tells them apart. It is not sent again, and a stop on this contract sends nothing until all of them have filled or the next trading day begins. Check the order book, and manage this position yourself until then.",
                    begins(child.by), p.leg.symbol, n, taker(p.key)
                );
                if p.mode == RunMode::Sandbox {
                    self.alert_once(p.key, "ambiguous", msg);
                } else if self.absence.hold(akey, akey, &u, p.book.read_at) {
                    self.tell_held(p, held_kind(child.by), akey, msg);
                }
            }
        }
        f
    }

    /// An order of the page was found at the broker: its contract is on the
    /// scalping list from here on, as one that was accepted at once.
    async fn list_traded(&self, leg: &ExitLeg) {
        let l = leg.clone();
        let listed = move |s: &Store| s.track(&l.symbol, &l.exchange, &l.product, &l.mode);
        if self.write_row(listed).await.is_none() {
            tracing::error!("Scalping list could not record {}", leg.symbol);
        }
    }

    /// An order is held for the trader: listed on the Health page, and told.
    fn tell_held(&self, p: &LegPass<'_>, kind: &str, akey: &str, msg: String) {
        self.absence.describe(akey, &msg);
        p.book.alert_held(msg.clone());
        self.alert_once(p.key, &format!("{} {}", kind, akey), msg);
    }

    /// Whether a broker order is an exit order (or an entry) recorded here
    /// by now, also since the book was read.
    fn is_an_exit(&self, order_id: &str) -> bool {
        let inner = self.inner.lock();
        let mut orders = inner.attempts.values().flat_map(|e| &e.attempt.children);
        orders.any(|c| c.order_id.as_deref() == Some(order_id))
    }

    /// What the order book says of an exit order now, against `before`: a
    /// fill starts the retry pauses again; one rejected or cancelled after
    /// it was accepted counts as refused, and the trader is told.
    fn heard(&self, p: &LegPass<'_>, before: &ExitChild, now: &ExitChild) {
        if now.by == SentBy::Entry {
            return;
        }
        let grew = now.filled > before.filled;
        if grew {
            self.inner.lock().exit_filled(p.key);
        }
        let id = now.order_id.as_deref().unwrap_or_default();
        let row = p.book.by_id(id).filter(|_| now.state == ChildState::Dead);
        let Some(row) = row else {
            return;
        };
        if now.by == SentBy::Stop && !grew {
            self.inner.lock().exit_refused(p.key);
        }
        if before.order_id.is_none() {
            self.refused_after_all(p.key);
        }
        let what = if row.status.trim() == "rejected" {
            format!(
                "{} accepted order {} for {} and then rejected it",
                taker(p.key),
                id,
                now.qty
            )
        } else {
            format!(
                "order {} was cancelled with {} of {} filled",
                id, now.filled, now.qty
            )
        };
        let what = match row.reason.trim() {
            "" => what,
            why => format!("{}: {}", what, why),
        };
        let cause = format!("{} {}", row.status, row.reason);
        self.tell_not_closed(p.key, now.by, &cause, &what);
    }

    /// Applies what this pass learned about a leg's orders to its attempt as
    /// it stands now: a sender may have added orders or recorded answers
    /// since the snapshot, and those are kept.
    async fn apply_pass(&self, p: &LegPass<'_>, a: &ExitAttempt, touched: &[usize]) {
        self.update_attempt(p.leg, None, |slot| {
            let Some(c) = slot.as_mut().filter(|c| c.id == a.id) else {
                return;
            };
            for &i in touched {
                if let (Some(cur), Some(folded)) = (c.children.get_mut(i), a.children.get(i)) {
                    // The same order, not one sent since in place of it.
                    if cur.placed_at == folded.placed_at && !cur.terminal() {
                        *cur = folded.clone();
                    }
                }
            }
        })
        .await;
    }

    /// Follows the orders of one attempt in the order book: which of them
    /// changed, and how many are still unresolved.
    async fn follow_orders(
        &self,
        p: &LegPass<'_>,
        a: &mut ExitAttempt,
        live: &mut HashSet<String>,
    ) -> (Vec<usize>, usize) {
        let (mut touched, mut unresolved) = (Vec::new(), 0);
        let id = a.id.clone();
        for i in 0..a.children.len() {
            let waiting = self.waiting_alike(p.key, a, i);
            let child = &mut a.children[i];
            if child.terminal() {
                continue;
            }
            let akey = child_key(p.key, &id, i);
            let earlier = child.clone();
            let f = match (child.state, child.order_id.clone()) {
                (ChildState::Working, Some(id)) => {
                    self.follow_accepted(p, &akey, &id, child, live).await
                }
                _ => self.find_unconfirmed(p, &akey, child, waiting, live).await,
            };
            unresolved += f.unresolved;
            if f.changed {
                self.heard(p, &earlier, child);
                touched.push(i);
            }
        }
        (touched, unresolved)
    }

    /// Follow every working exit order of `mode` in one order-book read
    /// (the order reconciler's pass), a leg's with a stop or without. Once
    /// they have all ended the position book settles the leg. Returns how
    /// many unconfirmed orders are still unresolved.
    ///
    /// Live orders sent through another account than the one `book` was read
    /// through are left alone, their position too: those books say nothing
    /// about them (LOG-07).
    pub async fn reconcile_book(&self, mode: RunMode, book: &BookSnapshot) -> usize {
        let now = self.clock.now();
        let mut pending: Vec<(String, ExitLeg, ExitAttempt)> = {
            let mut inner = self.inner.lock();
            inner.blind.remove(mode_word(mode));
            let attempts = inner
                .attempts
                .iter()
                .filter(|(k, e)| run_mode(&e.leg.mode) == mode && inner.follows(k, &e.attempt));
            attempts
                .map(|(k, e)| (k.clone(), e.leg.clone(), e.attempt.clone()))
                .collect()
        };
        // A leg whose order the book does not show may need other books read:
        // the ones it answers for go first, so none waits for those.
        pending.sort_by_key(|(_, _, a)| !shown(a, book));
        let mut folded = Vec::with_capacity(pending.len());
        let mut unresolved = 0;
        let mut live = HashSet::new();
        for (key, leg, mut a) in pending {
            if mode == RunMode::Live && leg.owner.refusal(book.session.as_ref()).is_some() {
                let working = a.children.iter().enumerate().filter(|(_, c)| !c.terminal());
                for (i, c) in working {
                    live.insert(child_key(&key, &a.id, i));
                    unresolved += usize::from(c.state != ChildState::Working);
                }
                if a.ended() && past_following(&a, now) {
                    self.end_record(&leg, &a).await;
                }
                continue;
            }
            let p = LegPass {
                key: &key,
                leg: &leg,
                mode,
                book,
            };
            let (touched, open) = self.follow_orders(&p, &mut a, &mut live).await;
            unresolved += open;
            if !touched.is_empty() {
                self.apply_pass(&p, &a, &touched).await;
            }
            self.tell_answered(&key);
            folded.push((key, leg));
        }
        self.tell_unanswered();
        self.settle_all(mode, folded).await;
        // This destination's keys only: the other's pass keeps its own.
        let scope = format!("{}:", mode_word(mode));
        self.absence.retain_scope(&scope, &live);
        unresolved
    }

    /// How many orders of `a` look for a row like the one of its order `i`:
    /// the same side and size, sent, and without an answer. One still on its
    /// way may be answered with its number, so it does not count.
    fn waiting_alike(&self, key: &str, a: &ExitAttempt, i: usize) -> usize {
        let one = &a.children[i];
        let alike = |(n, c): &(usize, &ExitChild)| {
            let same = (c.action.as_str(), c.qty) == (one.action.as_str(), one.qty);
            let lost = c.state == ChildState::Unconfirmed && c.order_id.is_none();
            same && lost && !self.on_its_way(&child_key(key, &a.id, *n))
        };
        a.children.iter().enumerate().filter(alike).count()
    }

    /// Whether the exit order `child` was sent and is not answered yet.
    fn on_its_way(&self, child: &str) -> bool {
        self.inner.lock().on_their_way.contains(child)
    }

    /// Live orders held for the trader (P0-3).
    pub fn held_orders(&self) -> Vec<HeldOrder> {
        self.absence.held()
    }

    /// The trader checked the broker's books: the held order `id` was not
    /// placed. It ends as never placed; the leg stays protected and its next
    /// breach sends what is not covered.
    pub async fn confirm_not_placed(&self, id: &str) -> Result<bool, String> {
        if self.absence.held_key(id).is_none() {
            return Ok(false);
        }
        let mut parts = id.rsplitn(3, '#');
        let (Some(idx), Some(attempt_id), Some(key)) = (
            parts.next().and_then(|i| i.parse::<usize>().ok()),
            parts.next(),
            parts.next(),
        ) else {
            return Ok(false);
        };
        self.absence.forget(id);
        let leg = {
            let inner = self.inner.lock();
            inner.attempts.get(key).map(|e| e.leg.clone())
        };
        let Some(leg) = leg else {
            return Ok(false);
        };
        let mut ended = None;
        self.update_attempt(&leg, None, |slot| {
            if let Some(a) = slot.as_mut().filter(|a| a.id == attempt_id) {
                if let Some(c) = a.children.get_mut(idx).filter(|c| !c.terminal()) {
                    c.state = ChildState::Dead;
                    ended = Some(c.clone());
                }
            }
        })
        .await;
        let Some(order) = ended else {
            return Ok(false);
        };
        tracing::warn!(
            "Trader marked a scalping order for {} as not placed",
            leg.symbol
        );
        let how = match order.order_id.filter(|_| order.change_refused) {
            Some(id) => format!("order {} counts as ended, as you marked it", id),
            None => "you marked it as not placed".to_string(),
        };
        self.tell_order_over(key, (order.by, id), &how);
        self.tell_answered(key);
        let mode = run_mode(&leg.mode);
        self.settle_all(mode, vec![(key.to_string(), leg)]).await;
        Ok(true)
    }

    /// The leg's attempt once the order book has no more to say about it and
    /// nobody is sending for the leg.
    fn quiet_attempt(&self, key: &str) -> Option<ExitAttempt> {
        let inner = self.inner.lock();
        let quiet = |a: &ExitAttempt| a.ended() || a.only_position_tells();
        let sent = inner.attempts.get(key).filter(|e| quiet(&e.attempt));
        sent.filter(|_| !inner.inflight.contains_key(key))
            .map(|e| e.attempt.clone())
    }

    /// Orders of `a` work on behind a refused cancel or change, as far as
    /// anyone can tell. They are over once the position book has shown for
    /// BOOK_LAG_GRACE_MS that nothing is left of the position they were sent
    /// for: the attempt without them, and the trader is told. `None`: they
    /// may still fill.
    async fn end_hidden_orders(
        &self,
        key: &str,
        leg: &ExitLeg,
        a: &ExitAttempt,
        pos: Option<LegPosition>,
    ) -> Option<ExitAttempt> {
        let stop = self.inner.lock().states.get(key).map(|l| l.gen);
        let gone = matches!(pos?, LegPosition::Net(n) if n * a.side() <= 0);
        if self.zero_row_too_new(key, stop, gone) || !gone {
            return None;
        }
        let mut over = Vec::new();
        let (left, _) = self
            .update_attempt(leg, None, |slot| {
                let Some(now) = slot.as_mut().filter(|now| *now == a) else {
                    return;
                };
                let open = now.children.iter_mut().enumerate();
                for (i, c) in open.filter(|(_, c)| !c.terminal()) {
                    c.state = ChildState::Dead;
                    over.push((child_key(key, &a.id, i), c.clone()));
                }
            })
            .await;
        for (akey, c) in &over {
            self.absence.forget(akey);
            let how = format!(
                "the position that order {} was to close is not open any more. The order is not waited for any longer, and a stop on this contract sends its exit again",
                c.order_id.as_deref().unwrap_or_default()
            );
            self.tell_order_over(key, (c.by, akey), &how);
        }
        left.filter(|_| !over.is_empty())
    }

    /// Once every order is followed: the legs whose orders have all ended, or
    /// cannot be followed in the order book any further, or came with
    /// predefined levels that are not decided yet, are held against one read
    /// of `mode`'s position book. It is not read once for each of them:
    /// brokers limit how often it may be asked for, and refuse the reads that
    /// follow. A read that hangs is given up, and holds back no leg's next
    /// exit.
    async fn settle_all(&self, mode: RunMode, mut legs: Vec<(String, ExitLeg)>) {
        legs.retain(|(key, _)| self.quiet_attempt(key).is_some() || self.levels_wait(key));
        if legs.is_empty() {
            return;
        }
        let book = self.positions(mode_word(mode)).await.ok();
        let book = book.as_ref().map(|b| &b.body);
        let settling = legs.iter().map(|(key, leg)| self.settle(key, leg, book));
        futures_util::future::join_all(settling).await;
    }

    /// Every order of a leg has ended: hold what they left of the position
    /// against the position book (none: it could not be read). A leg that is
    /// flat is cleared; an attempt the book agrees with is over, and a stop
    /// still there protects what is left on its own.
    pub(super) async fn settle(&self, key: &str, leg: &ExitLeg, book: Option<&Value>) {
        let pos = book.map(|b| leg_position(b, &leg.symbol, &leg.exchange, &leg.product));
        self.decide_levels(leg, pos).await;
        // As it stands now: a sender may have begun while the book was read.
        let Some(mut a) = self.quiet_attempt(key) else {
            return;
        };
        if !a.ended() {
            let Some(left) = self.end_hidden_orders(key, leg, &a, pos).await else {
                return;
            };
            a = left;
        }
        let stop = self.inner.lock().states.get(key).map(|l| l.gen);
        let past = past_following(&a, self.clock.now());
        let verdict = settled(&a, stop, pos, past);
        if let (Some(gen), Some(_)) = (stop, pos) {
            if self.zero_row_too_new(key, Some(gen), verdict == Settled::Zero(gen)) {
                self.note_agreed(leg, &a).await;
                return;
            }
        }
        match verdict {
            Settled::Wait => {}
            Settled::Over => {
                let none_held = matches!(pos, Some(LegPosition::Net(0) | LegPosition::Missing));
                let closed = none_held && a.expected() == Some(0);
                let alerted = closed && self.inner.lock().troubled.remove(key);
                self.end_record(leg, &a).await;
                if closed {
                    self.tell_closed(key, false, alerted);
                }
                if let Some(LegPosition::Net(net)) = pos {
                    self.tell_wrong_side(key, net);
                }
            }
            Settled::Closed(gen) | Settled::Zero(gen) => {
                match self.clear_closed(key, gen, leg).await {
                    Cleared::Yes => tracing::info!(
                        "Scalping exit for {} filled and the position is flat; cleared",
                        leg.symbol
                    ),
                    Cleared::No => {}
                    // Tried again at the next pass. A position shown until
                    // then is a new one, and this stop protects it.
                    Cleared::Failed => self.note_agreed(leg, &a).await,
                }
            }
        }
    }

    /// The position book reads zero. When that is what the orders of `a`
    /// left, it has caught up with them: a position it shows later is a new
    /// one.
    async fn note_agreed(&self, leg: &ExitLeg, a: &ExitAttempt) {
        if a.agreed || a.expected() != Some(0) || a.both_ways() {
            return;
        }
        self.update_attempt(leg, None, |slot| {
            if let Some(c) = slot.as_mut().filter(|c| *c == a) {
                c.agreed = true;
            }
        })
        .await;
    }

    /// The orders of a leg are over and left it at `net`: a stop there for
    /// the other side does not protect it.
    fn tell_wrong_side(&self, key: &str, net: i64) {
        let stop = {
            let inner = self.inner.lock();
            inner.states.get(key).map(|l| (l.gen, l.sl.clone()))
        };
        if let Some((gen, sl)) = stop.filter(|(_, sl)| net != 0 && protects_short(sl) != (net < 0))
        {
            self.tell_other_side(key, gen, &sl, net);
        }
    }

    /// The attempt `a` has no more to say about its leg. Nothing when an
    /// order was added to it meanwhile.
    async fn end_record(&self, leg: &ExitLeg, a: &ExitAttempt) {
        self.update_attempt(leg, None, |slot| {
            if slot.as_ref() == Some(a) {
                *slot = None;
            }
        })
        .await;
    }
}

/// What the position book, `pos` (none: it could not be read), makes of the
/// attempt `a`, whose orders have all ended, of a leg whose stop now is
/// `stop`. `past`: it had FOLLOW_MS to agree.
///
/// A stop goes on proof only: a zero row, or, for the stop the orders
/// closed, no row at all after they filled the whole position. A stop saved
/// since they were sent may protect a new position the book does not show
/// yet. Orders that took nothing say nothing about a zero either. Exits that
/// were all refused stay with the stop. An attempt whose position the book
/// never showed for certain is over once it had its time: the trader has traded
/// elsewhere since, and it must prove nothing about that later. One with
/// predefined levels stays until they are decided.
pub(super) fn settled(
    a: &ExitAttempt,
    stop: Option<Gen>,
    pos: Option<LegPosition>,
    past: bool,
) -> Settled {
    if a.has_levels() {
        return Settled::Wait;
    }
    let agrees = a.agrees_with(pos);
    let shown = agrees && !a.both_ways();
    let Some(gen) = stop else {
        return if shown || past {
            Settled::Over
        } else {
            Settled::Wait
        };
    };
    if agrees && a.closed_for(gen) {
        return Settled::Closed(gen);
    }
    match pos {
        _ if a.only_refused() => Settled::Wait,
        Some(LegPosition::Net(0)) if a.took() => Settled::Zero(gen),
        _ if shown => Settled::Over,
        Some(LegPosition::Net(_) | LegPosition::Missing) if past => Settled::Over,
        _ => Settled::Wait,
    }
}

/// What kind of alert tells of an order held without an answer: what
/// `tell_answered` says at the end is about exits.
fn held_kind(by: SentBy) -> &'static str {
    match by {
        SentBy::Entry => "page_order",
        _ => "held",
    }
}

/// What the trader is told of an order behind a refused cancel or change. Not
/// the text that strategies use (`refused_change_message`): they cannot be
/// told that the order has ended, and this one can.
fn change_refused_message(leg: &ExitLeg, child: &ExitChild, id: &str) -> String {
    let beside = match child.by {
        SentBy::Entry => "",
        _ => ", and no other exit is sent beside it, so that the position is not closed twice",
    };
    format!(
        "{} {}: the broker refused a cancel or a change of order {} ({} {}) and shows it as rejected, but it may still be working. It is not sent again{}. Check the order at your broker. If it has ended, mark it as not placed on the Health page.",
        begins(child.by), leg.symbol, id, child.action, child.qty, beside
    )
}

/// Whether `book` has a row for every order of `a` that may still fill.
fn shown(a: &ExitAttempt, book: &BookSnapshot) -> bool {
    let listed = |id: &str| book.by_id(id).is_some();
    let mut open = a.children.iter().filter(|c| !c.terminal());
    open.all(|c| c.order_id.as_deref().is_some_and(listed))
}

/// An order as the reconciler looks it up: all of them are MARKET orders on
/// the leg's symbol, exchange and product.
pub(super) fn exit_unconfirmed<'a>(leg: &'a ExitLeg, child: &'a ExitChild) -> Unconfirmed<'a> {
    Unconfirmed {
        symbol: &leg.symbol,
        exchange: &leg.exchange,
        action: &child.action,
        quantity: child.qty,
        product: Some(&leg.product),
        client_tag: child.client_tag.as_deref(),
        placed_at: Some(child.placed_at),
        net_before: child.net_before,
        pricetype: Some("MARKET"),
        price: None,
        trigger_price: None,
        order_id: child.order_id.as_deref(),
        filled: child.filled,
    }
}

/// The scalping monitor as an owner of orders (the legs' exits and the
/// page's own).
pub struct ScalpingOrders(pub Weak<RiskMonitor>);

#[async_trait::async_trait]
impl OrderOwner for ScalpingOrders {
    fn name(&self) -> &'static str {
        "scalping"
    }

    fn has_open_orders(&self, mode: RunMode) -> bool {
        self.0.upgrade().is_some_and(|m| m.has_working_exits(mode))
    }

    fn owned_among(&self, order_ids: &[String]) -> crate::error::Result<HashSet<String>> {
        match self.0.upgrade() {
            Some(m) => m.owned_among(order_ids),
            None => Ok(HashSet::new()),
        }
    }

    async fn reconcile(&self, mode: RunMode, book: &BookSnapshot) -> crate::error::Result<usize> {
        Ok(match self.0.upgrade() {
            Some(m) => m.reconcile_book(mode, book).await,
            None => 0,
        })
    }

    async fn book_unread(&self, mode: RunMode) {
        if let Some(m) = self.0.upgrade() {
            m.order_book_unread(mode).await;
        }
    }

    fn held_orders(&self) -> Vec<HeldOrder> {
        self.0
            .upgrade()
            .map(|m| m.held_orders())
            .unwrap_or_default()
    }

    fn not_placed_refusal(&self, id: &str) -> Option<String> {
        let sending = self.0.upgrade().is_some_and(|m| m.on_its_way(id));
        sending.then(|| STILL_ON_ITS_WAY.to_string())
    }

    async fn confirm_not_placed(&self, id: &str) -> Result<bool, String> {
        match self.0.upgrade() {
            Some(m) => m.confirm_not_placed(id).await,
            None => Ok(false),
        }
    }
}
