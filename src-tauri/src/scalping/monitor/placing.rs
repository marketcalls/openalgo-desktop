//! The page's orders (its Buy and Sell keys). Each is written into the leg's
//! record before it is sent, with its answer after it, so the stop and the
//! Close count it like every other order of the leg, and its predefined
//! levels are decided here (`predefined`), whether or not the page is there.
//!
//! What was held before the first order of a record comes from the last read
//! of the position book, when that can be used (`reads`): the page reads it
//! when it opens a contract, after every fill and again and again meanwhile,
//! so as a rule the order goes out at once. Only without such a read is the
//! book asked first, and the order waits for it, but not long: an answer that
//! comes after the order may show its own fill already.

use super::exits::protected_side;
use super::predefined::Levels;
use super::sending::{never_sent, OnItsWay};
use super::writes::Saved;
use super::{child_key, ChildState, ExitAttempt, ExitChild, Gen, LegPosition, RiskMonitor, SentBy};
use super::{SCALPING_EXIT, SCALPING_STRATEGY};
use crate::scalping::store::ExitLeg;
use crate::scalping::unconfirmed::{repeat_refusal, ORDERS_UNREAD};
use std::sync::Arc;
use std::time::Duration;

/// The longest an order of the page waits for the position book, and for a
/// price its levels are measured from.
pub(super) const BEFORE_ORDER: Duration = Duration::from_millis(500);

/// An order the page is about to send.
pub struct NewOrder {
    /// `BUY` / `SELL`.
    pub action: String,
    pub quantity: i64,
    /// The predefined stop-loss and target it brings.
    pub levels: Option<Levels>,
}

impl NewOrder {
    /// 1 buys, -1 sells.
    pub(super) fn side(&self) -> i64 {
        if self.action.eq_ignore_ascii_case("BUY") {
            1
        } else {
            -1
        }
    }
}

/// Why an order of the page is not sent, in the trader's words, with the
/// HTTP status it is answered with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotSent {
    pub status: u16,
    pub why: String,
}

pub(super) fn not_sent<T>(status: u16, why: impl Into<String>) -> Result<T, NotSent> {
    Err(NotSent {
        status,
        why: why.into(),
    })
}

/// The broker's answer to an order of the page.
pub enum Answer<'a> {
    /// Accepted, with its number.
    Accepted(Option<&'a str>),
    Refused,
    /// No definite answer, with the tag it was sent with.
    Unconfirmed(Option<&'a str>),
}

/// An order of the page on its way: written into the record, and to be
/// answered. Dropped without an answer it stays there as one the broker did
/// not confirm, and the order reconciler looks for it.
pub struct Placing {
    monitor: Arc<RiskMonitor>,
    leg: ExitLeg,
    attempt: ExitAttempt,
    idx: usize,
    _on_its_way: OnItsWay<Arc<RiskMonitor>>,
}

impl Placing {
    /// The name the order carries: a Sell of all that is held is no trade of
    /// the terminal's own (`shares`).
    pub fn strategy(&self) -> &'static str {
        match self.attempt.children.get(self.idx) {
            Some(order) if order.closes => SCALPING_EXIT,
            _ => SCALPING_STRATEGY,
        }
    }

    /// Records the answer. An accepted order from a flat position has its
    /// stop when this returns.
    pub async fn answered(mut self, answer: Answer<'_>) {
        let (state, order_id, tag) = match answer {
            Answer::Accepted(id) => (Some(ChildState::Working), id, None),
            Answer::Refused => (None, None, None),
            Answer::Unconfirmed(tag) => (Some(ChildState::Unconfirmed), None, tag),
        };
        let m = &self.monitor;
        let answer = (state, order_id, tag);
        let sent = self.attempt.children.get(self.idx).cloned();
        m.record_answer(&self.leg, &mut self.attempt, self.idx, answer)
            .await;
        if let (Some(order), Some(id)) = (sent.filter(|c| c.closes), order_id) {
            m.tell_closed_by(&self.leg, id, order.qty);
        }
        if state.is_some() {
            m.decide_levels(&self.leg, None).await;
            m.ask_for_a_pass();
        }
    }
}

impl RiskMonitor {
    /// Writes an order of the page into the record of `leg`, before it is
    /// sent; or says why it is not to be sent.
    pub async fn begin_order(
        self: &Arc<Self>,
        leg: &ExitLeg,
        order: NewOrder,
    ) -> Result<Placing, NotSent> {
        self.may_place(leg).await?;
        self.make_way(leg, &order).await?;
        let side = order.side();
        let (price, ()) = tokio::join!(
            self.price_for(leg, order.levels.as_ref()),
            self.know_the_position(leg)
        );
        self.turned_stop_goes(leg, &order).await?;
        let (leg, stop) = self.recorded_as(leg);
        let held = self.last_seen(&leg);
        // The last read of the position book has to say so too, and not only
        // of a part: more may be held than the orders placed here have made.
        let stands = self.inner.lock().reads.stands(&leg);
        let shown = stands.and_then(LegPosition::exact);
        let mut child = ExitChild {
            order_id: None,
            client_tag: None,
            action: order.action,
            qty: order.quantity,
            filled: 0,
            state: ChildState::Unconfirmed,
            placed_at: self.clock.now(),
            net_before: None,
            by: SentBy::Entry,
            change_refused: false,
            closes: false,
            levels: order.levels.map(|l| Levels {
                price: l.price.or(price),
                seen: stop.map(|(gen, _)| gen),
                ..l
            }),
        };
        let at_stake = stop.map(|(gen, _)| gen);
        let (now, saved) = self
            .update_attempt(&leg, None, |slot| {
                // As it is now: another key may have been pressed meanwhile.
                // One whose own predefined stop is still there goes on too,
                // though its orders came to nothing: that stop goes with it.
                let brought = |a: &ExitAttempt| a.set.is_some_and(|set| at_stake == Some(set));
                let goes_on =
                    |a: &ExitAttempt| (a.counts() || brought(a)) && !a.of_another(&leg.owner);
                if !slot.as_ref().is_some_and(goes_on) {
                    let before = held_before(held, stop, side);
                    *slot = Some(ExitAttempt {
                        net0_absent: held == Some(LegPosition::Missing),
                        ..ExitAttempt::on(before, leg.owner.clone())
                    });
                }
                if let Some(a) = slot {
                    // An order against the stop closes what it protects.
                    if let Some((gen, _)) = stop.filter(|(_, protects)| *protects != side) {
                        a.stop = Some(gen);
                    }
                    child.closes = a.closed_by(&child) && a.expected() == shown;
                    a.children.push(child);
                    a.pressed += 1;
                }
            })
            .await;
        let Some(mut attempt) = now else {
            return not_sent(500, ORDERS_UNREAD);
        };
        let idx = attempt.children.len().saturating_sub(1);
        if saved != Saved::Yes {
            self.change_child(&leg, &mut attempt, idx, never_sent).await;
            return not_sent(503, format!(
                "Nothing was sent for {}: OpenAlgo could not save the order in its data folder first. Check that the disk has free space, then try again.",
                leg.symbol
            ));
        }
        let child = child_key(&leg.key(), &attempt.id, idx);
        Ok(Placing {
            _on_its_way: OnItsWay::new(self.clone(), child),
            monitor: self.clone(),
            leg,
            attempt,
            idx,
        })
    }

    /// The leg as its orders are recorded, and its stop, with the side that
    /// protects. An account the record names is not lost to a session that
    /// names none.
    fn recorded_as(&self, leg: &ExitLeg) -> (ExitLeg, Option<(Gen, i64)>) {
        let key = leg.key();
        let inner = self.inner.lock();
        let same = |held: &&super::LegExit| held.leg.owner.refusal(Some(&leg.owner)).is_none();
        let held = inner.attempts.get(&key).filter(same);
        let stop = inner.states.get(&key);
        let stop = stop.map(|l| (l.gen, protected_side(&l.sl)));
        (held.map_or(leg, |h| &h.leg).clone(), stop)
    }

    /// Whether the page may place an order on this leg: not while an order
    /// of the page or a Close of it is unconfirmed, as the two could be taken
    /// for each other in the order book; nor while the orders sent earlier
    /// cannot be read, or may fill at another broker.
    async fn may_place(&self, leg: &ExitLeg) -> Result<(), NotSent> {
        if !self.load_attempts().await {
            return not_sent(500, ORDERS_UNREAD);
        }
        let key = leg.key();
        if self.inner.lock().broken.contains(&key) {
            return not_sent(409, super::closing::unreadable_orders(leg));
        }
        self.record_of(leg).or_else(|why| not_sent(409, why))?;
        if self.lost_an_answer(leg, |c| c.by != SentBy::Stop) {
            return not_sent(409, repeat_refusal(leg));
        }
        Ok(())
    }

    /// Some order of the leg that `counts` was sent, and its answer is not on
    /// its way any more: as the record is now, not as somebody read it before
    /// that answer came.
    pub(super) fn lost_an_answer(
        &self,
        leg: &ExitLeg,
        counts: impl Fn(&ExitChild) -> bool,
    ) -> bool {
        let key = leg.key();
        let inner = self.inner.lock();
        let own = |a: &&ExitAttempt| !a.of_another(&leg.owner);
        let sent = inner.attempts.get(&key).map(|e| &e.attempt).filter(own);
        sent.is_some_and(|a| {
            let mut orders = a.children.iter().enumerate();
            orders.any(|(i, c)| {
                let open = c.state == ChildState::Unconfirmed && counts(c);
                open && !inner.on_their_way.contains(&child_key(&key, &a.id, i))
            })
        })
    }

    /// The price the levels of an order are measured from, when the page had
    /// none that is fresh.
    async fn price_for(&self, leg: &ExitLeg, levels: Option<&Levels>) -> Option<f64> {
        levels.filter(|l| l.price.is_none())?;
        let asked = self.price_now(leg);
        tokio::time::timeout(BEFORE_ORDER, asked).await.ok()?
    }

    /// Reads the position book, for at most `BEFORE_ORDER`, when an order of
    /// the leg begins a record and the last read does not say what is held.
    async fn know_the_position(&self, leg: &ExitLeg) {
        let goes_on = self.record_of(leg).ok().flatten();
        let known = goes_on.is_some_and(|a| a.counts()) || self.last_seen(leg).is_some();
        if !known {
            let read = self.positions(&leg.mode);
            // What it said, `last_seen` knows.
            let _ = tokio::time::timeout(BEFORE_ORDER, read).await;
        }
    }

    /// Where the leg stands by the last read of the position book. While a
    /// record of it goes on that book can be behind its orders, so it says
    /// nothing: the record does.
    fn last_seen(&self, leg: &ExitLeg) -> Option<LegPosition> {
        let now = self.clock.now();
        let inner = self.inner.lock();
        let own = |a: &ExitAttempt| a.counts() && !a.of_another(&leg.owner);
        let sent = inner.attempts.get(&leg.key());
        let goes_on = sent.is_some_and(|e| own(&e.attempt));
        inner.reads.says(leg, now).filter(|_| !goes_on)
    }
}

/// The position before the first order of a record, one on `side`, when the
/// last read of the position book showed `seen`. Not known when that does not
/// say; also when it shows nothing beside a stop that protects the other
/// side: that position is closed, or the book is behind.
pub(super) fn held_before(
    seen: Option<LegPosition>,
    stop: Option<(Gen, i64)>,
    side: i64,
) -> LegPosition {
    let other_side = stop.is_some_and(|(_, protects)| protects != side);
    match seen.unwrap_or(LegPosition::Unreadable) {
        LegPosition::Net(0) | LegPosition::Missing if other_side => LegPosition::Unreadable,
        LegPosition::Missing => LegPosition::Net(0),
        held => held,
    }
}
