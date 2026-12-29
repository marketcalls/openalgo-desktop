//! Sending the orders of one exit, a stop's or a Close's: each is written
//! into the leg's attempt and to the database before it is sent, and its
//! answer after it. (The page's own orders: `placing`.)

use super::closing::Claim;
use super::writes::Saved;
use super::{
    child_key, run_mode, ChildState, ExitAttempt, ExitChild, Gen, LegPosition, RiskMonitor, SentBy,
};
use crate::scalping::store::ExitLeg;
use crate::strategy::dispatch::{DispatchResult, OrderPayload};
use std::ops::Deref;

/// Who sends an exit, for which leg and on what position.
pub(super) struct Sending<'a> {
    /// The right to send for the leg.
    pub claim: &'a Claim,
    pub leg: &'a ExitLeg,
    pub by: SentBy,
    /// The stop the leg has, if any. An order of the stop's own is sent only
    /// while that stop is there.
    pub stop: Option<Gen>,
    /// The position the exit was decided on: all of it, or the part of it
    /// that is certain. Never none.
    pub held: LegPosition,
    /// The leg's record it was decided on.
    pub known: Option<ExitAttempt>,
    /// The orders of that record have no more say: a new one begins.
    pub anew: bool,
    /// All of the position is to go, so what the strategies hold of it ends
    /// (`shares`).
    pub whole: bool,
}

/// One order the broker accepted, or gave no definite answer to.
pub struct Part {
    pub quantity: i64,
    pub order_id: Option<String>,
    pub confirmed: bool,
}

/// Why the orders after the last sent one were not sent.
pub enum Halt {
    /// Nothing was sent: the trader's Close took over from the stop.
    GaveWay,
    /// The broker refused this one.
    Refused(String),
    /// The stop was removed meanwhile.
    StopGone,
    /// The page wrote an order into the leg's record after this exit was
    /// decided: the two together may be too much.
    Overtaken,
    /// The next order could not be saved, and so was not sent.
    NotSaved,
    /// The last answer could not be saved; `rest`: orders were held back.
    AnswerNotSaved { rest: bool },
}

/// What sending an exit came to.
pub struct Sent {
    /// The quantity the exit was for.
    pub wanted: i64,
    pub parts: Vec<Part>,
    pub halt: Option<Halt>,
    /// What orders of the page have just added to the position, or still may,
    /// that the position book does not show yet: it is not in `wanted`. Only
    /// for a Close: of all of the position, or of a row, as far as it shows it.
    pub unshown: i64,
    /// A Close: what is said of a part that was held back, or that nobody
    /// knows of, and that may still be open.
    pub in_doubt: Option<String>,
}

impl Sent {
    pub fn accepted(&self) -> usize {
        self.parts.iter().filter(|p| p.confirmed).count()
    }

    /// What went out.
    pub fn quantity(&self) -> i64 {
        self.parts.iter().map(|p| p.quantity).sum()
    }
}

/// The order's state after the broker's answer: working when accepted,
/// unconfirmed when it may be at the broker (never sent again until the
/// order reconciler settles it, LOG-08), none when refused.
fn answer_state(r: &DispatchResult) -> Option<ChildState> {
    if r.ok {
        Some(ChildState::Working)
    } else if r.uncertain {
        Some(ChildState::Unconfirmed)
    } else {
        None
    }
}

/// An order that was sent and is not answered yet. It ends when this is
/// dropped, however its task ends.
pub(super) struct OnItsWay<M: Deref<Target = RiskMonitor>> {
    monitor: M,
    child: String,
}

impl<M: Deref<Target = RiskMonitor>> OnItsWay<M> {
    /// The order `child` is on its way until this is dropped.
    pub(super) fn new(monitor: M, child: String) -> Self {
        monitor.inner.lock().on_their_way.insert(child.clone());
        Self { monitor, child }
    }
}

impl<M: Deref<Target = RiskMonitor>> Drop for OnItsWay<M> {
    fn drop(&mut self) {
        self.monitor.inner.lock().on_their_way.remove(&self.child);
    }
}

impl Sending<'_> {
    /// Whether the page wrote an order into the leg's record, now `there`,
    /// after the exit was decided, or the record is gone with an order that
    /// was counted (the broker refused it). `own`: the attempt the exit is
    /// sent in, and what its count of those orders was when it began.
    fn overtaken(&self, there: Option<&ExitAttempt>, (own, pressed): (&ExitAttempt, u64)) -> bool {
        // Another session's record is over, and this one takes its place.
        let Some(there) = there.filter(|a| !a.of_another(&self.leg.owner)) else {
            return !own.ended();
        };
        let known = self.known.as_ref().filter(|k| k.id == there.id);
        let then = if there.id == own.id {
            pressed
        } else {
            known.map_or(0, |k| k.pressed)
        };
        there.pressed != then
    }
}

impl RiskMonitor {
    /// Sends `parts` one after another, continuing the leg's record or
    /// beginning a new one. A refusal ends it. After an order without a definite answer
    /// a stop goes on with the rest of the position, which it must protect; a
    /// Close holds the rest back for the trader to decide.
    pub(super) async fn send_exit(&self, s: &Sending<'_>, parts: &[i64]) -> Sent {
        let mut sent = Sent {
            wanted: parts.iter().sum(),
            parts: Vec::with_capacity(parts.len()),
            halt: None,
            unshown: 0,
            in_doubt: None,
        };
        if !s.claim.begin() {
            sent.halt = Some(Halt::GaveWay);
            return sent;
        }
        let goes_on = s.known.clone().filter(|_| !s.anew);
        let mut a = goes_on.unwrap_or_else(|| ExitAttempt::on(s.held, s.leg.owner.clone()));
        a.stop = s.stop;
        let pressed = a.pressed;
        let is_long = s.held.shown().is_some_and(|net| net > 0);
        let action = if is_long { "SELL" } else { "BUY" };
        for (i, &quantity) in parts.iter().enumerate() {
            let rest = i + 1 < parts.len();
            let order = (action, quantity);
            let idx = match self.remember_child(s, &mut a, pressed, order).await {
                Ok(idx) => idx,
                Err(halt) => {
                    sent.halt = Some(halt);
                    break;
                }
            };
            let order = OrderPayload {
                symbol: s.leg.symbol.clone(),
                exchange: s.leg.exchange.clone(),
                action: action.to_string(),
                quantity,
                product: s.leg.product.clone(),
                pricetype: "MARKET".into(),
                strategy: s.strategy().into(),
            };
            // Held until the answer is recorded.
            let _on_its_way = OnItsWay::new(self, child_key(&s.leg.key(), &a.id, idx));
            let r = self.gateway.place(run_mode(&s.leg.mode), &order).await;
            let state = answer_state(&r);
            let id = r.broker_order_id.as_deref();
            let answer = (state, id, r.client_tag.as_deref());
            let saved = self.record_answer(s.leg, &mut a, idx, answer).await;
            let Some(state) = state else {
                let why = r
                    .error
                    .unwrap_or_else(|| "The exit order was rejected".into());
                sent.halt = Some(Halt::Refused(why));
                break;
            };
            let confirmed = state == ChildState::Working;
            sent.parts.push(Part {
                quantity,
                order_id: r.broker_order_id.filter(|i| !i.is_empty()),
                confirmed,
            });
            if !saved {
                // The orders already sent are followed in memory; no more
                // are sent while they cannot be saved.
                sent.halt = Some(Halt::AnswerNotSaved { rest });
                break;
            }
            if !confirmed && s.by == SentBy::Close {
                break;
            }
        }
        self.tell_closing(s, parts, &sent);
        sent
    }

    /// Writes an exit order into the attempt before it is sent, as an
    /// order with no answer yet: a quit or crash while it is in flight
    /// leaves it unconfirmed and looked up in the book, never forgotten and
    /// sent again (review P2-5). Answers its place in the attempt, or why it
    /// is not sent.
    async fn remember_child(
        &self,
        s: &Sending<'_>,
        a: &mut ExitAttempt,
        pressed: u64,
        (action, quantity): (&str, i64),
    ) -> Result<usize, Halt> {
        let pending = ExitChild {
            order_id: None,
            client_tag: None,
            action: action.to_string(),
            qty: quantity,
            filled: 0,
            state: ChildState::Unconfirmed,
            placed_at: self.clock.now(),
            net_before: s.held.exact(),
            by: s.by,
            change_refused: false,
            closes: s.whole,
            levels: None,
        };
        let own_stop = s.stop.filter(|_| s.by == SentBy::Stop).map(|gen| gen.0);
        let mut overtaken = false;
        let (now, saved) = self
            .update_attempt(s.leg, own_stop, |slot| {
                overtaken = s.overtaken(slot.as_ref(), (&*a, pressed));
                if overtaken {
                    return;
                }
                if slot.as_ref().is_none_or(|c| c.id != a.id) {
                    *slot = Some(a.clone());
                }
                if let Some(c) = slot {
                    c.children.push(pending);
                    c.stop = s.stop;
                }
            })
            .await;
        if overtaken {
            return Err(Halt::Overtaken);
        }
        if let Some(now) = now {
            *a = now;
        }
        let idx = a.children.len().saturating_sub(1);
        let halt = match saved {
            Saved::Yes => return Ok(idx),
            Saved::StopGone => Halt::StopGone,
            Saved::Failed => Halt::NotSaved,
        };
        // Not sent: it could not be remembered.
        self.change_child(s.leg, a, idx, never_sent).await;
        Err(halt)
    }

    /// Records the broker's answer on the order, in the row and in memory.
    /// `answer`: the order's state after it (none: refused), its number and
    /// the tag it was sent with. Answers whether the row was written.
    pub(super) async fn record_answer(
        &self,
        leg: &ExitLeg,
        a: &mut ExitAttempt,
        idx: usize,
        answer: (Option<ChildState>, Option<&str>, Option<&str>),
    ) -> bool {
        let (state, order_id, tag) = answer;
        let order_id = order_id.filter(|i| !i.is_empty()).map(str::to_string);
        let tag = tag.map(str::to_string);
        let of_the_page = a.children.get(idx).is_some_and(|c| c.by == SentBy::Entry);
        let akey = child_key(&leg.key(), &a.id, idx);
        // The answer goes onto that order, as it stands now (a reconcile
        // pass may already have found it in the book).
        let saved = self
            .change_child(leg, a, idx, |c, idx| {
                let Some(state) = state else {
                    return never_sent(c, idx);
                };
                let Some(ch) = c.children.get_mut(idx) else {
                    return;
                };
                if ch.order_id.is_none() {
                    ch.order_id = order_id;
                }
                if ch.client_tag.is_none() {
                    ch.client_tag = tag;
                }
                if ch.state == ChildState::Unconfirmed && ch.order_id.is_some() {
                    ch.state = state;
                }
            })
            .await;
        if state != Some(ChildState::Unconfirmed) {
            // Accepted or refused: that the book did not show it on its way
            // says nothing now, and the trader has nothing to decide.
            self.absence.forget(&akey);
        }
        let key = leg.key();
        if of_the_page && state != Some(ChildState::Unconfirmed) {
            let how = match state {
                Some(_) => "the broker has confirmed it.",
                None => "it was refused, so nothing of it is at the broker.",
            };
            self.tell_order_over(&key, (SentBy::Entry, &akey), how);
        }
        match state {
            Some(_) => self.tell_answered(&key),
            None if of_the_page => {}
            None => self.refused_after_all(&key),
        }
        saved == Saved::Yes
    }

    /// Changes order `idx` of `a` where it stands now, in memory and on the
    /// row, and brings `a` up to date with it.
    pub(super) async fn change_child(
        &self,
        leg: &ExitLeg,
        a: &mut ExitAttempt,
        idx: usize,
        change: impl FnOnce(&mut ExitAttempt, usize),
    ) -> Saved {
        let id = a.id.clone();
        let (now, saved) = self
            .update_attempt(leg, None, |slot| {
                if let Some(c) = slot.as_mut().filter(|c| c.id == id) {
                    change(c, idx);
                }
            })
            .await;
        match now.filter(|c| c.id == id) {
            Some(c) => *a = c,
            None => a.children.clear(),
        }
        saved
    }
}

/// Order `idx` never reached the broker: it leaves nothing behind, or says
/// so when a later order (an entry of the page) follows it.
pub(super) fn never_sent(c: &mut ExitAttempt, idx: usize) {
    if c.children.len() == idx + 1 && c.children[idx].order_id.is_none() {
        c.children.pop();
    } else if let Some(ch) = c.children.get_mut(idx).filter(|ch| ch.order_id.is_none()) {
        ch.state = ChildState::Dead;
    }
}
