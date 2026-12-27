//! Sending the orders of one exit, a stop's or a Close's: each is written
//! into the leg's attempt and to the database before it is sent, and its
//! answer after it.

use super::closing::Claim;
use super::writes::Saved;
use super::{
    child_key, run_mode, ChildState, ExitAttempt, ExitChild, Gen, RiskMonitor, SentBy,
    SCALPING_STRATEGY,
};
use crate::scalping::store::ExitLeg;
use crate::strategy::dispatch::{DispatchResult, OrderPayload};

/// Who sends an exit, for which leg and on what position.
pub(super) struct Sending<'a> {
    /// The right to send for the leg.
    pub claim: &'a Claim,
    pub leg: &'a ExitLeg,
    pub by: SentBy,
    /// The stop the leg has, if any. An order of the stop's own is sent only
    /// while that stop is there.
    pub stop: Option<Gen>,
    /// The signed position the exit was decided on.
    pub net: i64,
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

/// An exit order that was sent and is not answered yet. It ends when this is
/// dropped, however the exit's task ends.
struct OnItsWay<'a> {
    monitor: &'a RiskMonitor,
    child: String,
}

impl Drop for OnItsWay<'_> {
    fn drop(&mut self) {
        self.monitor.inner.lock().on_their_way.remove(&self.child);
    }
}

impl RiskMonitor {
    /// Sends `parts` one after another, continuing `attempt` or beginning a
    /// new one. A refusal ends it. After an order without a definite answer
    /// a stop goes on with the rest of the position, which it must protect; a
    /// Close holds the rest back for the trader to decide.
    pub(super) async fn send_exit(
        &self,
        s: &Sending<'_>,
        attempt: Option<ExitAttempt>,
        parts: &[i64],
    ) -> Sent {
        let mut sent = Sent {
            wanted: parts.iter().sum(),
            parts: Vec::with_capacity(parts.len()),
            halt: None,
        };
        if !s.claim.begin() {
            sent.halt = Some(Halt::GaveWay);
            return sent;
        }
        let mut a = attempt.unwrap_or_else(|| ExitAttempt::new(s.net, s.leg.owner.clone()));
        a.stop = s.stop;
        let action = if s.net > 0 { "SELL" } else { "BUY" };
        for (i, &quantity) in parts.iter().enumerate() {
            let rest = i + 1 < parts.len();
            let idx = match self.remember_child(s, &mut a, action, quantity).await {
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
                strategy: SCALPING_STRATEGY.into(),
            };
            // Held until the answer is recorded.
            let _on_its_way = self.send_off(child_key(&s.leg.key(), &a.id, idx));
            let r = self.gateway.place(run_mode(&s.leg.mode), &order).await;
            let state = answer_state(&r);
            let saved = self.record_answer(s.leg, &mut a, idx, (state, &r)).await;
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
        action: &str,
        quantity: i64,
    ) -> Result<usize, Halt> {
        let pending = ExitChild {
            order_id: None,
            client_tag: None,
            action: action.to_string(),
            qty: quantity,
            filled: 0,
            state: ChildState::Unconfirmed,
            placed_at: self.clock.now(),
            net_before: Some(s.net),
            by: s.by,
        };
        let own_stop = s.stop.filter(|_| s.by == SentBy::Stop).map(|gen| gen.0);
        let (now, saved) = self
            .update_attempt(s.leg, own_stop, |slot| {
                if slot.as_ref().is_none_or(|c| c.id != a.id) {
                    *slot = Some(a.clone());
                }
                if let Some(c) = slot {
                    c.children.push(pending);
                    c.settled_at = None;
                    c.agreed = false;
                    c.stop = s.stop;
                }
            })
            .await;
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

    /// The exit order `child` is on its way until the answer is dropped.
    fn send_off(&self, child: String) -> OnItsWay<'_> {
        self.inner.lock().on_their_way.insert(child.clone());
        OnItsWay {
            monitor: self,
            child,
        }
    }

    /// Records the broker's answer on the order, in the row and in memory.
    /// Answers whether the row was written.
    async fn record_answer(
        &self,
        leg: &ExitLeg,
        a: &mut ExitAttempt,
        idx: usize,
        (state, r): (Option<ChildState>, &DispatchResult),
    ) -> bool {
        let order_id = r.broker_order_id.clone().filter(|i| !i.is_empty());
        let tag = r.client_tag.clone();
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
        match state {
            Some(_) => self.tell_answered(&leg.key()),
            None => self.refused_after_all(&leg.key()),
        }
        saved == Saved::Yes
    }

    /// Changes order `idx` of `a` where it stands now, in memory and on the
    /// row, and brings `a` up to date with it.
    async fn change_child(
        &self,
        leg: &ExitLeg,
        a: &mut ExitAttempt,
        idx: usize,
        change: impl FnOnce(&mut ExitAttempt, usize),
    ) -> Saved {
        let at = self.clock.now();
        let id = a.id.clone();
        let (now, saved) = self
            .update_attempt(leg, None, |slot| {
                if let Some(c) = slot.as_mut().filter(|c| c.id == id) {
                    change(c, idx);
                    c.settle_if_ended(at);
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
fn never_sent(c: &mut ExitAttempt, idx: usize) {
    if c.children.len() == idx + 1 && c.children[idx].order_id.is_none() {
        c.children.pop();
    } else if let Some(ch) = c.children.get_mut(idx).filter(|ch| ch.order_id.is_none()) {
        ch.state = ChildState::Dead;
    }
}
