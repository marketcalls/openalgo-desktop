//! One sender per position: the claim a stop's exit or a Close holds on its
//! leg while it reads the position and sends, and the trader's Close.
//!
//! A Close is an exit like a stop's: it holds the same claim, writes the
//! same record before it sends, and sends only what no earlier order covers
//! ([`due`]). It covers legs without a stop too. It never waits for another
//! sender: the trader is told who is at work, and nothing is sent.

use super::sending::{Halt, Sending, Sent};
use super::telling::Alert;
use super::{
    chunks, due, exit_chunk, leg_position, read_error, run_mode, Due, ExitAttempt, Inner, LegExit,
    LegPosition, RiskMonitor, SentBy,
};
use crate::scalping::store::{ExitLeg, SlState, MODE_LIVE};
use crate::scalping::unconfirmed::{repeat_refusal, ORDERS_UNREAD};
use crate::services::live_owner::LiveOwner;
use crate::strategy::dispatch::Book;
use chrono::{DateTime, Utc};
use serde_json::Value;
use std::sync::Arc;
use std::time::Duration;
use tokio_util::task::task_tracker::TaskTrackerToken;

/// What a second Close is told while the first is being sent (web #2909).
pub const CLOSE_UNDER_WAY: &str = "Your Close is already under way. Nothing was sent for this one.";
/// How long Close All goes by one read of the position book.
const BOOK_GOOD_MS: i64 = 3_000;
/// How long the broker's answer to a Close may take before a stop hit
/// meanwhile tells the trader.
const ANSWER_WAIT_MS: i64 = 5_000;
/// The longest a Close waits for the position book.
pub(super) const BOOK_WAIT: Duration = Duration::from_secs(5);

/// The right to send exit orders for one leg. Given back when dropped,
/// however its holder ends; a quit waits for it.
pub(super) struct Claim {
    monitor: Arc<RiskMonitor>,
    key: String,
    _sending: TaskTrackerToken,
}

impl Claim {
    /// Takes the leg for `by`, in the hold of the lock that found it free.
    pub(super) fn take(
        monitor: &Arc<RiskMonitor>,
        inner: &mut Inner,
        key: &str,
        by: SentBy,
    ) -> Self {
        inner.inflight.insert(key.to_string(), by);
        inner.moves += 1;
        Self {
            monitor: monitor.clone(),
            key: key.to_string(),
            _sending: monitor.exiting.token(),
        }
    }

    pub(super) fn key(&self) -> &str {
        &self.key
    }
}

impl Inner {
    /// Exit orders under way cover all of the position the stop `sl`
    /// protects, so it sends nothing beside them.
    pub(super) fn covered(&self, key: &str, sl: &SlState) -> bool {
        let short = sl.side.eq_ignore_ascii_case("SELL");
        // Orders of another session cover nothing of this stop's position. A
        // stop saved before sessions were recorded is any session's.
        let own = |e: &LegExit| sl.owner.refusal(Some(&e.leg.owner)).is_none();
        let sent = self.attempts.get(key);
        sent.is_some_and(|e| own(e) && e.attempt.covers(short))
    }

    /// A stop was hit while the broker has not confirmed the Close of its
    /// leg: nothing is sent beside it, and the trader is told once per
    /// Close. Not in the first seconds, when the answer is just on its way.
    pub(super) fn close_unanswered(
        &self,
        key: &str,
        sl: &SlState,
        now: DateTime<Utc>,
    ) -> Option<Alert> {
        let a = &self.attempts.get(key)?.attempt;
        let (_, close) = a.unconfirmed(Some(SentBy::Close))?;
        let answered = !self.inflight.contains_key(key);
        if !answered && (now - close.placed_at).num_milliseconds() < ANSWER_WAIT_MS {
            return None;
        }
        let message = format!(
            "Scalping stop for {} {}: the stop was reached, but the broker has not confirmed your Close of {}, so that quantity is not sent again. Check the order book at the broker. If the Close is not there, mark it as not placed on the Health page and the stop protects all of the position again.",
            sl.symbol, sl.exchange, close.qty
        );
        Some((
            key.to_string(),
            format!("close_unconfirmed {}", a.id),
            message,
        ))
    }
}

impl RiskMonitor {
    /// Claims a leg whose stop or target was hit, and starts its retry
    /// clock. None while someone else sends for it, once OpenAlgo is
    /// closing, while its earlier exit orders cannot be read (never sent
    /// again blindly; the trader was alerted) or cover the whole position,
    /// and shortly after its last try.
    pub(super) fn claim_breach(
        self: &Arc<Self>,
        inner: &mut Inner,
        key: &str,
        sl: &SlState,
        now: DateTime<Utc>,
    ) -> Option<Claim> {
        let busy = inner.inflight.contains_key(key) || self.exiting.is_closed();
        let gen = (sl.id, sl.version);
        if busy
            || inner.broken.contains(key)
            || inner.covered(key, sl)
            || !inner.may_try(key, gen, now)
        {
            return None;
        }
        inner.begin_try(key, gen, now);
        Some(Claim::take(self, inner, key, SentBy::Stop))
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        let mut inner = self.monitor.inner.lock();
        inner.inflight.remove(&self.key);
        inner.moves += 1;
    }
}

/// The row the trader pressed Close on.
pub struct Ask {
    /// `BUY` / `SELL`.
    pub action: String,
    pub quantity: i64,
}

/// Why a Close sent nothing, in the trader's words.
pub enum NotClosed {
    /// The position book shows nothing to close.
    Flat(String),
    /// The position book has no row for it.
    Missing(String),
    /// Refused, with the HTTP status it is answered with.
    Refused(u16, String),
}

/// A position book read once for several legs (Close All), and what the
/// monitor had done when it was read.
pub struct Positions {
    pub body: Value,
    at: DateTime<Utc>,
    moves: u64,
}

fn refused<T>(status: u16, why: impl Into<String>) -> Result<T, NotClosed> {
    Err(NotClosed::Refused(status, why.into()))
}

impl RiskMonitor {
    /// The leg an exit from the page is for. A Live one goes through the
    /// session signed in now.
    pub fn exit_leg(&self, mode: &str, symbol: &str, exchange: &str, product: &str) -> ExitLeg {
        let live = mode == MODE_LIVE;
        let owner = live.then(|| LiveOwner::active(self.gateway.as_ref()));
        let owner = owner.flatten().unwrap_or_default();
        ExitLeg {
            symbol: symbol.to_string(),
            exchange: exchange.to_string(),
            product: product.to_string(),
            mode: mode.to_string(),
            owner,
        }
    }

    /// Whether the leg has a stop here or exit orders on their way.
    pub async fn manages(&self, leg: &ExitLeg) -> bool {
        let known = self.load_attempts().await;
        let key = leg.key();
        let inner = self.inner.lock();
        !known || inner.states.contains_key(&key) || inner.attempts.contains_key(&key)
    }

    /// The position book for a Close All, read in good time or not at all.
    pub async fn positions(&self, mode: &str) -> Result<Positions, String> {
        let (at, moves) = (self.clock.now(), self.inner.lock().moves);
        let read = self.gateway.book(run_mode(mode), Book::Positions);
        let body = match tokio::time::timeout(BOOK_WAIT, read).await {
            Ok(Ok(body)) => body,
            Ok(Err(e)) => return Err(read_error(&e)),
            Err(_) => return Err("the broker did not answer in time".into()),
        };
        Ok(Positions { body, at, moves })
    }

    /// Close one leg for the trader: `ask` is the row Close was pressed on,
    /// none closes what the book shows. `seen` is a book read for several
    /// legs, read again here once anything was sent or it is a few seconds
    /// old.
    pub async fn close(
        self: &Arc<Self>,
        leg: &ExitLeg,
        ask: Option<&Ask>,
        seen: Option<&mut Positions>,
    ) -> Result<Sent, NotClosed> {
        if !self.load_attempts().await {
            return refused(500, ORDERS_UNREAD);
        }
        if let Some(ask) = ask {
            // A quantity no order can carry is refused before anything else.
            self.close_parts(leg, ask.quantity)?;
        }
        let signed_in = self.gateway.authorised(run_mode(&leg.mode));
        signed_in.or_else(|why| refused(403, why))?;
        let claim = self.claim_close(leg)?;
        let Some(seen) = seen else {
            return self.close_claimed(leg, ask, None).await;
        };
        let closed = self.close_claimed(leg, ask, Some(&mut *seen)).await;
        drop(claim);
        // Its own claim and release are no reason to read the book again.
        seen.moves += 2;
        closed
    }

    /// Takes the leg for a Close, unless someone is sending for it, or an
    /// order of it has no definite answer and may be at the broker.
    fn claim_close(self: &Arc<Self>, leg: &ExitLeg) -> Result<Claim, NotClosed> {
        let key = leg.key();
        let mut inner = self.inner.lock();
        if self.exiting.is_closed() {
            return refused(503, "OpenAlgo is closing, so nothing was sent.");
        }
        match inner.inflight.get(&key) {
            None => {}
            Some(SentBy::Stop) => {
                return refused(409, format!(
                    "The stop for {} was hit and its exit is being sent now. Nothing was sent for this Close.",
                    leg.symbol
                ))
            }
            Some(_) => return refused(409, CLOSE_UNDER_WAY),
        }
        if inner.broken.contains(&key) {
            return refused(409, format!(
                "The exit orders sent earlier for {} could not be read back, so nothing was sent. Check the position and the order book at the broker, then remove its stop and set it again.",
                leg.symbol
            ));
        }
        let unanswered = |a: &ExitAttempt| a.unconfirmed(None).is_some();
        if inner
            .attempts
            .get(&key)
            .is_some_and(|e| unanswered(&e.attempt))
        {
            return refused(409, repeat_refusal(&leg.symbol));
        }
        Ok(Claim::take(self, &mut inner, &key, SentBy::Close))
    }

    /// The orders a Close of `quantity` is sent in: whole lots, never above
    /// the freeze.
    fn close_parts(&self, leg: &ExitLeg, quantity: i64) -> Result<Vec<i64>, NotClosed> {
        exit_chunk(
            &self.symbols,
            &self.freeze,
            &leg.symbol,
            &leg.exchange,
            quantity,
        )
        .and_then(|chunk| chunks(quantity, chunk))
        .or_else(|why| refused(400, why))
    }

    /// The Close of a leg this caller holds the claim of.
    async fn close_claimed(
        &self,
        leg: &ExitLeg,
        ask: Option<&Ask>,
        seen: Option<&mut Positions>,
    ) -> Result<Sent, NotClosed> {
        let known = self.record_of(leg).or_else(|why| refused(409, why))?;
        let (pos, read_at) = match self.position_now(leg, known.as_ref(), seen).await {
            Ok(read) => read,
            // Nothing was sent for it and the book cannot be read: the row
            // the trader pressed says what to close.
            Err(why) => match ask.filter(|_| known.is_none()) {
                Some(ask) => {
                    let sign = if ask.action == "SELL" { 1 } else { -1 };
                    (LegPosition::Net(sign * ask.quantity), self.clock.now())
                }
                None => return refused(502, format!(
                    "The position book could not be read, so nothing was sent for {}: {}. Try again in a moment.",
                    leg.symbol, why
                )),
            },
        };
        let net = held(leg, known.as_ref(), pos)?;
        if ask.is_some_and(|ask| (ask.action == "SELL") != (net > 0)) {
            let side = if net > 0 { "long" } else { "short" };
            return refused(409, format!(
                "The position in {} is now {} {}, on the other side of this Close. Nothing was sent. Refresh the positions and check it.",
                leg.symbol, net.abs(), side
            ));
        }
        self.none_in_doubt(leg, net).await?;
        let (quantity, anew) = match due(known.as_ref(), net, read_at) {
            Due::Send { quantity, anew } => (quantity, anew),
            Due::Covered => {
                self.ask_for_a_pass();
                return refused(409, covered(leg, known.as_ref()));
            }
            Due::Flat => return Err(NotClosed::Flat(nothing_open(leg))),
        };
        let quantity = ask.map_or(quantity, |ask| quantity.min(ask.quantity));
        let parts = self.close_parts(leg, quantity)?;
        let stop = self.inner.lock().states.get(&leg.key()).map(|l| l.gen);
        let sending = Sending {
            leg,
            by: SentBy::Close,
            stop,
            net,
        };
        // Pressed anew: a refusal told before may be told again.
        self.inner.lock().forget_told(&leg.key(), &["refused"]);
        let sent = self
            .send_exit(&sending, known.filter(|_| !anew), &parts)
            .await;
        if let Some(Halt::Refused(why)) = &sent.halt {
            self.tell_late_refusal(&leg.key(), why);
        }
        self.ask_for_a_pass();
        Ok(sent)
    }

    /// An order of the page the broker did not confirm may be the same sale
    /// as the Close of `net`, when it is on the same side. One that adds to
    /// the position cannot, and does not hold the Close back.
    async fn none_in_doubt(&self, leg: &ExitLeg, net: i64) -> Result<(), NotClosed> {
        let action = if net > 0 { "SELL" } else { "BUY" };
        let (store, asked) = (self.store.clone(), leg.clone());
        let read = tokio::task::spawn_blocking(move || store.order_in_doubt(&asked, action)).await;
        match read
            .map_err(|e| e.to_string())
            .and_then(|r| r.map_err(|e| e.to_string()))
        {
            Ok(false) => Ok(()),
            Ok(true) => refused(409, repeat_refusal(&leg.symbol)),
            Err(e) => {
                tracing::error!("Unconfirmed scalping orders could not be read: {}", e);
                refused(500, ORDERS_UNREAD)
            }
        }
    }

    /// Where the leg stands in the position book, and when that was read:
    /// `seen` while it is still good, else a read of its own.
    async fn position_now(
        &self,
        leg: &ExitLeg,
        known: Option<&ExitAttempt>,
        seen: Option<&mut Positions>,
    ) -> Result<(LegPosition, DateTime<Utc>), String> {
        let find = |p: &Positions| {
            let pos = leg_position(&p.body, &leg.symbol, &leg.exchange, &leg.product);
            (pos, p.at)
        };
        let now = self.clock.now();
        let Some(seen) = seen else {
            let read = self.read_leg(run_mode(&leg.mode), leg, known);
            return match tokio::time::timeout(BOOK_WAIT, read).await {
                Ok(read) => read.map(|(pos, _)| (pos, now)),
                Err(_) => Err("the broker did not answer in time".into()),
            };
        };
        // Only this Close's own claim since the read.
        let untouched = self.inner.lock().moves == seen.moves + 1;
        if !untouched || (now - seen.at).num_milliseconds() >= BOOK_GOOD_MS {
            *seen = self.positions(&leg.mode).await?;
            seen.moves -= 1;
        }
        Ok(find(seen))
    }

    /// Whether the page may place an entry on this leg: not while the broker
    /// has not confirmed a Close of it, as the two could be taken for each
    /// other in the order book.
    pub async fn entry_allowed(&self, leg: &ExitLeg) -> Result<(), NotClosed> {
        if !self.load_attempts().await {
            return refused(500, ORDERS_UNREAD);
        }
        let key = leg.key();
        let inner = self.inner.lock();
        let sending = inner.inflight.contains_key(&key);
        let lost = |e: &LegExit| e.attempt.unconfirmed(Some(SentBy::Close)).is_some();
        if !sending && inner.attempts.get(&key).is_some_and(lost) {
            return refused(409, repeat_refusal(&leg.symbol));
        }
        Ok(())
    }
}

/// The signed position to close, or that there is none.
fn held(leg: &ExitLeg, known: Option<&ExitAttempt>, pos: LegPosition) -> Result<i64, NotClosed> {
    match pos {
        LegPosition::Net(n) if n != 0 => Ok(n),
        _ if known.is_some_and(ExitAttempt::working) => refused(409, covered(leg, known)),
        LegPosition::Net(_) => Err(NotClosed::Flat(nothing_open(leg))),
        LegPosition::Missing if known.is_some_and(ExitAttempt::flattened) => {
            Err(NotClosed::Flat(nothing_open(leg)))
        }
        LegPosition::Missing => Err(NotClosed::Missing(format!(
            "The position book does not show a position in {}, so nothing was sent. Refresh the positions. If you still hold it, close it at the broker.",
            leg.symbol
        ))),
        LegPosition::Unreadable => refused(502, format!(
            "The broker did not return a readable position for {}, so nothing was sent. Check it at the broker.",
            leg.symbol
        )),
    }
}

fn nothing_open(leg: &ExitLeg) -> String {
    format!(
        "No position in {} is open any more, so nothing was sent.",
        leg.symbol
    )
}

/// What the trader is told when orders sent earlier cover the position.
fn covered(leg: &ExitLeg, known: Option<&ExitAttempt>) -> String {
    if known.is_some_and(ExitAttempt::working) {
        format!(
            "An exit for {} is already placed and not filled yet. Nothing was sent for this Close. Check the order book.",
            leg.symbol
        )
    } else {
        format!(
            "The exit for {} has filled and the position book has not caught up yet. Nothing was sent for this Close. If the position is still there in half a minute, press Close again.",
            leg.symbol
        )
    }
}
