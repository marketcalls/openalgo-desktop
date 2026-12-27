//! Exits: the worker a breach starts and clearing the stop. The orders
//! themselves go out through `sending`, as a Close's do.

use super::closing::Claim;
use super::sending::{Halt, Sending};
use super::telling::taker;
use super::{
    chunks, due, exit_chunk, run_mode, Due, ExitAttempt, ExitOutcome, Flatness, Gen, LegPosition,
    RiskMonitor, SentBy, BOOK_LAG_GRACE_MS, SL_UPDATE_EVENT,
};
use crate::risk::BreachReason;
use crate::scalping::store::{ExitLeg, SlState, MODE_LIVE};
use crate::services::live_owner::LiveOwner;
use crate::strategy::dispatch::RunMode;
use crate::strategy::tick_feed::Key;
use chrono::{DateTime, Utc};
use serde_json::json;
use std::sync::Arc;

/// Zero rows this far apart do not count together: the position may have
/// been opened and closed in between.
const ZERO_GAP_MS: i64 = 120_000;

/// The zero rows read for a leg, for one saved stop.
pub(super) struct ZeroRows {
    gen: Gen,
    first: DateTime<Utc>,
    last: DateTime<Utc>,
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
        let outcome = self.execute_exit(&claim, gen, &sl).await;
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
                self.clear(&key, gen, &ExitLeg::of(&sl)).await;
            }
            ExitOutcome::Placed {
                orders,
                unconfirmed,
            } => {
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
                tracing::warn!(
                    "Scalping {} exit for {} was refused and the position is still open; it stays protected and will be retried: {}",
                    why,
                    sl.symbol,
                    msg
                );
            }
            ExitOutcome::Stale => {
                tracing::info!(
                    "Scalping {} for {}: the stop was changed, or you pressed Close, while its exit was being decided; the stop sent nothing",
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

    /// A position the book does not show: while exit orders still work the
    /// reconciler follows them; otherwise the leg is not flat on the book's
    /// word alone (an empty or lagging book right after an entry, a stale
    /// zero row, an unreadable row) and stays protected.
    fn unknown_position(
        &self,
        key: &str,
        sl: &SlState,
        unreadable: bool,
        known: Option<&ExitAttempt>,
    ) -> ExitOutcome {
        if known.is_some_and(ExitAttempt::working) {
            return ExitOutcome::Waiting;
        }
        self.alert_once(
            key,
            "unknown_position",
            format!(
                "Scalping stop for {} {}: the broker's position book does not show this position{}, so OpenAlgo cannot tell whether it is still open. The stop stays and no exit is sent until the book shows it. Check the position at the broker.",
                sl.symbol,
                sl.exchange,
                if unreadable { " with a readable quantity" } else { "" }
            ),
        );
        ExitOutcome::Refused("The position book does not show this position yet".into())
    }

    /// A leg read as flat that this stop's own exit orders did not close is
    /// flat only once the book has shown it so for BOOK_LAG_GRACE_MS: right
    /// after an entry the book can still carry an earlier, closed row of the
    /// same contract at zero (review P1-4). True while that grace runs; any
    /// other row resets it.
    pub(super) fn zero_row_too_new(&self, key: &str, gen: Gen, zero_row: bool) -> bool {
        let mut inner = self.inner.lock();
        if !zero_row {
            inner.zero_since.remove(key);
            return false;
        }
        let now = self.clock.now();
        // Zero for an earlier stop, or long ago, says nothing about the
        // position this stop protects now.
        let first = match inner.zero_since.get(key) {
            Some(z) if z.gen == gen && (now - z.last).num_milliseconds() < ZERO_GAP_MS => z.first,
            _ => now,
        };
        let last = now;
        inner
            .zero_since
            .insert(key.to_string(), ZeroRows { gen, first, last });
        (now - first).num_milliseconds() < BOOK_LAG_GRACE_MS
    }

    /// Exit orders were sent but could not be saved: the trader is told,
    /// with whether the rest of the exit was held back.
    fn alert_unsaved(&self, key: &str, sl: &SlState, rest_held: bool) {
        self.alert_once(
            key,
            "persist",
            format!(
                "Scalping stop for {}: exit orders were sent but could not be saved{}. The stop stays; check the order book at the broker.",
                sl.symbol,
                if rest_held { ", so the rest of the exit was not sent" } else { "" }
            ),
        );
    }

    /// The position is on the other side than the stop protects (the trader
    /// turned it, or closed it and opened the opposite one): an exit would
    /// close a position this stop was never set for. True, and the trader
    /// told once per saved stop, when nothing is to be sent.
    fn other_side(&self, key: &str, gen: Gen, sl: &SlState, net: i64) -> bool {
        let short_stop = sl.side.eq_ignore_ascii_case("SELL");
        if net == 0 || (net < 0) == short_stop {
            return false;
        }
        let side = |short: bool| if short { "short" } else { "long" };
        self.alert_once(
            key,
            &format!("other_side {}", gen.1),
            format!(
                "Scalping stop for {} {}: it was set for a {} position, but the position is now {} {}. No exit was sent, and this stop does not protect it. Remove the stop, or set it again for the position you hold.",
                sl.symbol,
                sl.exchange,
                side(short_stop),
                net.abs(),
                side(net < 0)
            ),
        );
        true
    }

    /// Why this leg's exit cannot be attempted now, before anything is read
    /// or sent: no session for its side, a Live stop set on another session
    /// (LOG-07), or exit orders sent earlier that could not be read back.
    fn exit_blocked(&self, key: &str, sl: &SlState, mode: RunMode) -> Option<String> {
        if let Err(e) = self.gateway.authorised(mode) {
            self.tell_not_closed(
                key,
                SentBy::Stop,
                &e,
                &format!("its exit was not sent: {}", e),
            );
            return Some(e);
        }
        if let Some(why) = self.owner_refusal(key, sl) {
            return Some(why);
        }
        self.inner.lock().broken.contains(key).then(|| {
            "The exit orders sent earlier for this stop could not be read back".to_string()
        })
    }

    /// LOG-07: a Live stop set on another broker or account than the session
    /// connected now is not exited through it; nothing is read or sent, the
    /// stop stays, and the trader is told once.
    fn owner_refusal(&self, key: &str, sl: &SlState) -> Option<String> {
        if sl.mode != MODE_LIVE {
            return None;
        }
        let why = sl
            .owner
            .refusal(LiveOwner::active(self.gateway.as_ref()).as_ref())?;
        self.alert_once(
            key,
            "owner",
            format!("Scalping stop for {}: {}", sl.symbol, why),
        );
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
            self.alert_once(
                key,
                "too_many_orders",
                format!(
                    "Scalping stop for {} {}: {}. That quantity is what the broker's position book shows. The stop stays; check the position at the broker and close it there.",
                    sl.symbol, sl.exchange, why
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
    /// of another account must not settle this stop (LOG-07).
    fn leg_of_stop(&self, sl: &SlState) -> ExitLeg {
        let mut leg = ExitLeg::of(sl);
        let session = LiveOwner::active(self.gateway.as_ref());
        let named = |s: &LiveOwner| sl.mode == MODE_LIVE && !s.account.is_empty();
        if let Some(session) = session.filter(named) {
            leg.owner = session;
        }
        leg
    }

    /// Exit one leg in the mode it was opened in: read its net position,
    /// then send whole-lot, freeze-safe MARKET orders for what is neither
    /// filled nor still working from earlier exits of this leg.
    async fn execute_exit(&self, claim: &Claim, gen: Gen, sl: &SlState) -> ExitOutcome {
        let key = claim.key();
        let mode = run_mode(&sl.mode);
        if let Some(why) = self.exit_blocked(key, sl, mode) {
            return ExitOutcome::Refused(why);
        }
        let leg = self.leg_of_stop(sl);
        let known = match self.record_of(&leg) {
            Ok(known) => known,
            Err(why) => {
                let text = format!("Scalping stop for {}: {}", sl.symbol, why);
                self.alert_once(key, "owner", text);
                return ExitOutcome::Refused(why);
            }
        };
        let read_at = self.clock.now();
        let read = self.read_leg(&leg, known.as_ref()).await;
        if !claim.holds() {
            return ExitOutcome::Stale;
        }
        let (pos, flat) = match read {
            Ok(r) => r,
            Err(why) => {
                self.tell_book_unread(key, &why);
                return ExitOutcome::Refused(why);
            }
        };
        // This stop's own orders closed it, or zero has to last.
        let own = known.as_ref().is_some_and(|a| a.closed_for(gen));
        if self.zero_row_too_new(key, gen, flat == Flatness::Flat && !own) {
            return ExitOutcome::Waiting;
        }
        let net = match flat {
            Flatness::Open(n) => n,
            Flatness::Flat if own || pos != LegPosition::Missing => 0,
            _ => {
                let unreadable = pos == LegPosition::Unreadable;
                return self.unknown_position(key, sl, unreadable, known.as_ref());
            }
        };
        // Only for the stop this exit was claimed for (LOG-06: the trader
        // may have edited or replaced it meanwhile).
        if self.inner.lock().states.get(key).map(|l| l.gen) != Some(gen) {
            return ExitOutcome::Stale;
        }
        if self.other_side(key, gen, sl, net) {
            return ExitOutcome::Refused("The position is on the other side of this stop".into());
        }
        let due = due(known.as_ref(), net, read_at);
        if let Some(a) = &known {
            self.tell_waiting_part(key, a, a.waiting(net, due), (net, read_at));
        }
        let (quantity, anew) = match due {
            Due::Send { quantity, anew } => (quantity, anew),
            Due::Covered => {
                // What covers it may have ended: ask the order book now.
                self.ask_for_a_pass();
                return ExitOutcome::Waiting;
            }
            Due::Flat => return ExitOutcome::Flat,
        };
        let parts = match self.exit_orders(key, sl, quantity) {
            Ok(p) => p,
            Err(outcome) => return outcome,
        };
        let sending = Sending {
            claim,
            leg: &leg,
            by: SentBy::Stop,
            stop: Some(gen),
            net,
        };
        let attempt = known.filter(|_| !anew);
        let sent = self.send_exit(&sending, attempt, &parts).await;
        self.stop_outcome(key, sl, sent)
    }

    /// What a stop's exit came to, with the trader told of what was sent or
    /// held back unsaved.
    fn stop_outcome(&self, key: &str, sl: &SlState, sent: super::sending::Sent) -> ExitOutcome {
        let first = sent.parts.is_empty();
        match sent.halt {
            None => ExitOutcome::Placed {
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
                ExitOutcome::Refused(why.clone())
            }
            Some(Halt::GaveWay) => ExitOutcome::Stale,
            Some(Halt::StopGone) if first => ExitOutcome::Stale,
            Some(Halt::StopGone) => {
                self.alert_once(
                    key,
                    "removed",
                    format!(
                        "Scalping stop for {}: it was removed while its exit was being sent. {} of {} went out and the rest was not sent. Check the position, and close what is left if you want to be out.",
                        sl.symbol,
                        sent.quantity(),
                        sent.wanted
                    ),
                );
                ExitOutcome::Refused("The stop was removed while its exit was being sent".into())
            }
            Some(Halt::NotSaved) => {
                self.alert_once(
                    key,
                    "persist",
                    format!(
                        "Scalping stop for {}: its exit could not be saved in OpenAlgo's data folder, so {} was not sent. The position is still open. The disk may be full, or the database busy for a moment: it is tried again while the price is beyond the stop. If it does not go through, close the position yourself, a Live one in your broker's app.",
                        sl.symbol,
                        if first { "it" } else { "the rest of it" }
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

    /// Forget a closed leg: its row, its state, its subscription when no
    /// other leg needs the instrument, then tell the terminal. Only for the
    /// stop the exit was decided on: a replacement is never touched, nor the
    /// row while an exit order on it works.
    pub(super) async fn clear(&self, key: &str, gen: Gen, leg: &ExitLeg) -> bool {
        // In turn with the writes of the leg's exit orders: none is added
        // to the row while it goes.
        let writers = self.writers(key);
        let turn = writers.attempt.lock().await;
        {
            let inner = self.inner.lock();
            let sent = inner.attempts.get(key);
            if inner.states.get(key).map(|l| l.gen) != Some(gen)
                || sent.is_some_and(|e| e.attempt.working())
            {
                return false;
            }
        }
        // On the blocking pool: a busy database holds no async worker.
        let store = self.store.clone();
        let deleted = tokio::task::spawn_blocking(move || store.delete_sl_exact(gen.0, gen.1))
            .await
            .unwrap_or_else(|e| Err(crate::error::AppError::Internal(e.to_string())));
        match deleted {
            Ok(true) => {}
            Ok(false) => {
                // Edited since: the new stop stays, and decides next tick.
                return false;
            }
            Err(e) => {
                tracing::error!(
                    "Scalping stop for {} could not be removed: {}",
                    leg.symbol,
                    e
                );
            }
        }
        let symkey: Key = (leg.symbol.clone(), leg.exchange.clone());
        let now = self.clock.now();
        let (forgotten, troubled) = {
            let mut inner = self.inner.lock();
            let troubled = inner.troubled.remove(key);
            inner.note_closed(key, now);
            if inner.states.get(key).map(|l| l.gen) == Some(gen) {
                inner.states.remove(key);
                // Its orders ended, and went with its row.
                inner.attempts.remove(key);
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
        self.tell_closed(key, true, troubled);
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
        true
    }
}
