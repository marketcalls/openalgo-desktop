//! One sender per position: the claim a stop's exit or a Close holds on its
//! leg while it reads the position and sends, and the trader's Close.
//!
//! A Close is an exit like a stop's: it holds the same claim, writes the
//! same record before it sends, and sends only what no earlier order covers
//! ([`due`]). It covers legs without a stop too. It never waits for another
//! sender: a stop that has sent nothing yet gives way to it, and of any other
//! the trader is told who is at work, and nothing is sent.

use super::blind::may_have_filled;
use super::exits::protected_side;
use super::sending::{Halt, Sending, Sent};
use super::telling::{more_may_be_open, named, order_words, sentence, taker, Alert};
use super::{
    child_key, chunks, due, exit_chunk, flatness, leg_position, read_error, run_mode, ChildState,
    Due, ExitAttempt, ExitChild, Flatness, Inner, LegExit, LegPosition, RiskMonitor, SentBy,
    BOOK_LAG_GRACE_MS, POSITION_REREADS, POSITION_REREAD_MS,
};
use crate::scalping::store::{ExitLeg, SlState, MODE_LIVE};
use crate::scalping::unconfirmed::{
    mode_word, repeat_refusal, way_out, ORDERS_UNREAD, REMOVE_IT_FIRST,
};
use crate::services::live_owner::LiveOwner;
use crate::services::order_reconciler::Corroboration;
use crate::strategy::dispatch::{Book, RunMode};
use chrono::{DateTime, Utc};
use serde_json::Value;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;
use tokio_util::task::task_tracker::TaskTrackerToken;

/// What a second Close is told while the first is being sent (web #2909).
pub const CLOSE_UNDER_WAY: &str = "Your Close is already under way. Nothing was sent for this one.";
/// How long Close All goes by one read of the position book.
const BOOK_GOOD_MS: i64 = 3_000;
/// How long the broker's answer to a Close may take before a stop hit
/// meanwhile tells the trader.
pub(super) const ANSWER_WAIT_MS: i64 = 5_000;
/// The longest anyone waits for the position book.
const BOOK_WAIT: Duration = Duration::from_secs(5);
/// How long after a position was closed the page may still show its row.
const ROW_OLD_MS: i64 = 60_000;

/// A read of the position book, in good time or not at all.
async fn in_good_time<T>(read: impl Future<Output = Result<T, String>>) -> Result<T, String> {
    let read = tokio::time::timeout(BOOK_WAIT, read).await;
    read.unwrap_or_else(|_| Err("the broker did not answer in time".into()))
}

/// Who has the right to send for a leg, and whether they began to.
pub(super) struct Holder {
    by: SentBy,
    /// Tells one claim of the leg from the next.
    turn: u64,
    sending: bool,
}

/// The right to send exit orders for one leg. Given back when dropped,
/// however its holder ends; a quit waits for it.
pub(super) struct Claim {
    monitor: Arc<RiskMonitor>,
    key: String,
    turn: u64,
    _sending: TaskTrackerToken,
}

impl Claim {
    /// Takes the leg for `by`, in the hold of the lock that found it free,
    /// or held by a stop that has sent nothing yet.
    fn take(monitor: &Arc<RiskMonitor>, inner: &mut Inner, key: &str, by: SentBy) -> Self {
        inner.moves += 1;
        let turn = inner.moves;
        let sending = false;
        inner
            .inflight
            .insert(key.to_string(), Holder { by, turn, sending });
        Self {
            monitor: monitor.clone(),
            key: key.to_string(),
            turn,
            _sending: monitor.exiting.token(),
        }
    }

    pub(super) fn key(&self) -> &str {
        &self.key
    }

    /// Whether the leg is still this claim's: a Close takes it from a stop
    /// that has sent nothing yet.
    pub(super) fn holds(&self) -> bool {
        let inner = self.monitor.inner.lock();
        let holder = inner.inflight.get(&self.key);
        holder.is_some_and(|h| h.turn == self.turn)
    }

    /// The first order is written and sent next: from here on nobody takes
    /// the leg over. False when somebody has.
    pub(super) fn begin(&self) -> bool {
        let mut inner = self.monitor.inner.lock();
        let holder = inner.inflight.get_mut(&self.key);
        let Some(own) = holder.filter(|h| h.turn == self.turn) else {
            return false;
        };
        own.sending = true;
        true
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        let mut inner = self.monitor.inner.lock();
        let holder = inner.inflight.get(&self.key);
        if holder.is_some_and(|h| h.turn == self.turn) {
            inner.inflight.remove(&self.key);
            inner.moves += 1;
            // What was kept for the leg while it was held.
            inner.prune(self.monitor.clock.now());
        }
        drop(inner);
        self.monitor.ended.notify_waiters();
    }
}

impl Inner {
    /// Orders followed here closed the position of a leg, or part of it.
    pub(super) fn note_closed(&mut self, key: &str, now: DateTime<Utc>) {
        self.last_closed.insert(key.to_string(), now);
    }

    /// Forgets the closed positions no page shows any more.
    pub(super) fn forget_closed(&mut self, now: DateTime<Utc>) {
        self.last_closed
            .retain(|_, at| (now - *at).num_milliseconds() < ROW_OLD_MS);
    }

    /// The orders sent for the leg of the stop `sl`. Orders of another session
    /// say nothing of its position. A stop saved before sessions were recorded
    /// is any session's.
    pub(super) fn sent_for(&self, key: &str, sl: &SlState) -> Option<&LegExit> {
        let own = |e: &&LegExit| sl.owner.refusal(Some(&e.leg.owner)).is_none();
        self.attempts.get(key).filter(own)
    }

    /// Orders under way leave nothing of the position the stop `sl` protects,
    /// by what is known of it now, so it sends nothing beside them.
    pub(super) fn covered(&self, key: &str, sl: &SlState) -> bool {
        self.sent_for(key, sl).is_some_and(|e| {
            let shown = self.reads.shown(&e.leg);
            e.attempt.covers(protected_side(sl), shown)
        })
    }

    /// The same whatever the position book shows, so it need not be asked.
    fn covered_anyway(&self, key: &str, sl: &SlState) -> bool {
        let sent = self.sent_for(key, sl).map(|e| &e.attempt);
        sent.is_some_and(|a| a.expected().is_some() && a.covers(protected_side(sl), None))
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
        let e = self.attempts.get(key)?;
        let close = e.attempt.close_in_doubt()?;
        let answered = !self.inflight.contains_key(key);
        if !answered && (now - close.placed_at).num_milliseconds() < ANSWER_WAIT_MS {
            return None;
        }
        let side = protected_side(sl);
        let order = format!("your Close of {}", close.qty);
        let rest = self.rest(key, side, now);
        let message = self.reached_beside(key, e, (side, &order), &rest);
        // Which order it is about, for the word at its end.
        let mut orders = e.attempt.children.iter();
        let place = orders.position(|c| std::ptr::eq(c, close))?;
        let akey = child_key(key, &e.attempt.id, place);
        let reason = format!("close_unconfirmed {}", akey);
        Some(Alert::new(key, reason, message).leaves(side, rest))
    }

    /// Who is sending for the leg now.
    pub(super) fn sender(&self, key: &str) -> Option<SentBy> {
        self.inflight.get(key).map(|holder| holder.by)
    }

    /// Whether the exit of a stop that was hit is decided now, which starts
    /// its retry clock.
    pub(super) fn tries_now(&mut self, key: &str, sl: &SlState, now: DateTime<Utc>) -> bool {
        let gen = (sl.id, sl.version);
        let tries = !self.inflight.contains_key(key)
            && !self.broken.contains(key)
            && !self.covered_anyway(key, sl)
            && self.may_try(key, gen, now);
        if tries {
            self.begin_try(key, gen, now);
        }
        tries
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
        if self.exiting.is_closed() || !inner.tries_now(key, sl, now) {
            return None;
        }
        Some(Claim::take(self, inner, key, SentBy::Stop))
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
    /// What is held could not be read. A read a moment later may do better.
    Unread(String),
    /// Refused, with the HTTP status it is answered with.
    Refused(u16, String),
}

/// A position book read once for several legs (Close All), and what the
/// monitor had done when it was read.
pub struct Positions {
    pub(super) body: Value,
    at: DateTime<Utc>,
    moves: u64,
}

fn refused<T>(status: u16, why: impl Into<String>) -> Result<T, NotClosed> {
    Err(NotClosed::Refused(status, why.into()))
}

impl RiskMonitor {
    /// The legs of `mode` that have a stop here or exit orders on their way
    /// (`manages`): each has one sender, so nobody else closes them. `Err`:
    /// the orders sent earlier could not be read.
    pub async fn managed(&self, mode: &str) -> Result<Vec<ExitLeg>, String> {
        if !self.load_attempts().await {
            return Err(ORDERS_UNREAD.into());
        }
        let legs: Vec<(String, String, String)> = {
            let inner = self.inner.lock();
            let stops = inner.states.values().map(|l| ExitLeg::of(&l.sl));
            let sent = inner.attempts.values().map(|e| e.leg.clone());
            let own = stops.chain(sent).filter(|leg| leg.mode == mode);
            own.map(|l| (l.symbol, l.exchange, l.product)).collect()
        };
        let legs: std::collections::BTreeSet<_> = legs.into_iter().collect();
        let leg = |(symbol, exchange, product): &(String, String, String)| {
            self.exit_leg(mode, symbol, exchange, product)
        };
        Ok(legs.iter().map(leg).collect())
    }

    /// The leg an exit from the page is for, by the one word for its product:
    /// a page may name it as the broker does, or as the order was sent. A Live
    /// one goes through the session signed in now.
    pub fn exit_leg(&self, mode: &str, symbol: &str, exchange: &str, product: &str) -> ExitLeg {
        let live = mode == MODE_LIVE;
        let owner = live.then(|| LiveOwner::active(self.gateway.as_ref()));
        let owner = owner.flatten().unwrap_or_default();
        ExitLeg {
            symbol: symbol.to_string(),
            exchange: exchange.to_string(),
            product: self.leg_product(mode, exchange, product),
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

    /// `mode`'s position book.
    async fn position_book(&self, mode: RunMode) -> Result<Value, String> {
        let reading = self.reading_positions(mode_word(mode));
        let read = self.gateway.book(mode, Book::Positions).await;
        if let Ok(book) = &read {
            let left_out = book.get("unread").and_then(Value::as_array);
            let unread = left_out.into_iter().flatten().filter_map(Value::as_str);
            self.positions_read(reading, book, &unread.collect::<Vec<_>>());
        }
        read.map_err(|reply| read_error(&reply))
    }

    /// The position book for several legs, read in good time or not at all.
    pub async fn positions(&self, mode: &str) -> Result<Positions, String> {
        let (at, moves) = (self.clock.now(), self.inner.lock().moves);
        let read = in_good_time(self.position_book(run_mode(mode))).await;
        let body = read.inspect_err(|_| self.positions_unread(mode))?;
        Ok(Positions { body, at, moves })
    }

    /// What a Close All says of a leg whose position the book, read at
    /// `read_at`, shows as closed or not at all: an order of the page may have
    /// opened one that the book does not have yet. It has filled, was sent a
    /// moment ago or has no answer. One that has been at the broker for longer
    /// is an order, and no position. With an exit on its way too, the book may
    /// have both, and nothing is open, or neither: that is said, and what the
    /// exit leaves.
    pub fn may_be_unseen(&self, leg: &ExitLeg, read_at: DateTime<Utc>) -> Option<String> {
        let known = self.record_of(leg).ok().flatten()?;
        let is_exit = |c: &ExitChild| c.by != SentBy::Entry;
        let is_new = |c: &ExitChild| {
            let sent = (read_at - c.placed_at).num_milliseconds();
            sent < BOOK_LAG_GRACE_MS || c.state == ChildState::Unconfirmed
        };
        let opened = known.unshown(0, read_at, |c| !is_exit(c) && is_new(c));
        let mut entries = known.children.iter().filter(|c| !is_exit(c));
        let may_be = known.may_have_opened(read_at) && entries.any(|c| c.filled > 0 || is_new(c));
        if opened == 0 && !may_be {
            return None;
        }
        if known.working() {
            let blind = self.inner.lock().is_blind(&leg.mode);
            let exit = under_way(leg, Some(&known), 0, blind);
            let left = known.unshown(0, read_at, |c| is_exit(c) || is_new(c));
            return Some(match left.abs() {
                0 => exit,
                left => format!("{exit} {}", not_in_the_book(left)),
            });
        }
        Some(if opened == 0 {
            opened_maybe(leg)
        } else {
            not_shown_yet(leg, &known, opened)
        })
    }

    /// `mode`'s trade book, read in good time or not at all.
    pub(super) async fn trades(&self, mode: RunMode) -> Result<Corroboration, String> {
        let read = in_good_time(async {
            let read = self.gateway.trades(mode).await;
            read.map_err(|reply| read_error(&reply))
        });
        Ok(Corroboration::from_books(&read.await?, &Value::Null))
    }

    /// Where one leg stands in the position book, read again (bounded) while
    /// it does not prove the leg either open or flat, in good time or not at
    /// all. A failed read is never treated as flat: an unreadable book is
    /// not a closed position.
    pub(super) async fn read_leg(
        &self,
        leg: &ExitLeg,
        attempt: Option<&ExitAttempt>,
    ) -> Result<(LegPosition, Flatness), String> {
        let read = in_good_time(async {
            let mut reads = 0;
            loop {
                let book = self.position_book(run_mode(&leg.mode)).await?;
                let pos = leg_position(&book, &leg.symbol, &leg.exchange, &leg.product);
                let f = flatness(pos, attempt);
                if f != Flatness::Unknown || reads >= POSITION_REREADS {
                    return Ok((pos, f));
                }
                reads += 1;
                tokio::time::sleep(Duration::from_millis(POSITION_REREAD_MS)).await;
            }
        });
        read.await.inspect_err(|_| self.positions_unread(&leg.mode))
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
            return self.close_claimed(&claim, leg, ask, None).await;
        };
        let closed = self.close_claimed(&claim, leg, ask, Some(&mut *seen)).await;
        drop(claim);
        // Its own claim and release are no reason to read the book again.
        seen.moves += 2;
        closed
    }

    /// Takes the leg for a Close, unless someone is sending for it. From a
    /// stop that has sent nothing yet it is taken over: that one still reads
    /// the position book, for as long as the broker takes. An order without
    /// a definite answer does not refuse the Close: it takes its own part off
    /// (`due`), and the trader is told of that part.
    fn claim_close(self: &Arc<Self>, leg: &ExitLeg) -> Result<Claim, NotClosed> {
        let key = leg.key();
        let mut inner = self.inner.lock();
        if self.exiting.is_closed() {
            return refused(503, "OpenAlgo is closing, so nothing was sent.");
        }
        match inner.inflight.get(&key) {
            None => {}
            Some(h) if h.by == SentBy::Stop && !h.sending => {}
            Some(h) if h.by == SentBy::Stop => {
                let stop = inner.states.get(&key);
                let level = stop.map_or("its level", |l| inner.level_reached(&key, &l.sl));
                return refused(409, format!(
                    "{} for {} was hit and its exit is being sent now. Nothing was sent for this Close.",
                    sentence(level), leg.symbol
                ));
            }
            Some(_) => return refused(409, CLOSE_UNDER_WAY),
        }
        if inner.broken.contains(&key) {
            return refused(409, unreadable_orders(leg));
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

    /// The Close of a leg this caller holds `claim` of.
    async fn close_claimed(
        &self,
        claim: &Claim,
        leg: &ExitLeg,
        ask: Option<&Ask>,
        seen: Option<&mut Positions>,
    ) -> Result<Sent, NotClosed> {
        let known = self.record_of(leg).or_else(|why| refused(409, why))?;
        let (pos, read_at) = match self.position_now(leg, known.as_ref(), seen).await {
            Ok(read) => {
                // What the Close leaves open keeps the levels it came with.
                self.decide_levels(leg, Some(read.0)).await;
                read
            }
            Err(why) => {
                let row = self.by_the_row(leg, ask, known.as_ref(), &why)?;
                (row, self.clock.now())
            }
        };
        let known = self.record_since(leg, known);
        let known = known.or_else(|why| refused(409, why))?;
        let blind = self.inner.lock().is_blind(&leg.mode);
        let net = held(leg, known.as_ref(), pos, (blind, read_at))?;
        if ask.is_some_and(|ask| (ask.action == "SELL") != (net > 0)) {
            let side = if net > 0 { "long" } else { "short" };
            return refused(409, format!(
                "The position in {} is now {} {}, on the other side of this Close. Nothing was sent. Refresh the positions and check it.",
                leg.symbol, pos.amount(), side
            ));
        }
        self.none_in_doubt(leg, net).await?;
        // The trader knows of one that was not confirmed: it says nothing here,
        // but it may be why the book shows less than the row.
        let counts = |c: &ExitChild| {
            c.state != ChildState::Unconfirmed || (ask.is_some() && c.signed(net) < 0)
        };
        let unshown = known.as_ref();
        let unshown = unshown.map_or(0, |a| a.unshown(net, read_at, counts));
        let (quantity, anew) = match due(known.as_ref(), net, read_at) {
            Due::Send { quantity, anew } => (quantity, anew),
            Due::Covered => {
                self.ask_for_a_pass();
                return refused(409, covered(leg, known.as_ref(), net, blind));
            }
            Due::Flat => return Err(NotClosed::Flat(nothing_open(leg))),
        };
        let wanted = ask.map_or(net.abs(), |ask| ask.quantity.min(net.abs()));
        let sent_before = known.as_ref().filter(|_| !anew);
        let whole = wanted >= quantity && self.closes_all((leg, pos), sent_before, quantity);
        let quantity = quantity.min(wanted);
        // A row asks for no more than it shows: of what the book does not show
        // yet it says the part that the row does.
        let beyond = |ask: &Ask| (ask.quantity - net.abs()).max(0);
        let unshown = ask.map_or(unshown.abs(), |ask| unshown.abs().min(beyond(ask)));
        let rest = HeldBack {
            orders: sent_before,
            held: pos,
            closed: quantity + unshown,
            quantity: wanted - quantity,
            blind,
        };
        let in_doubt = rest.may_be_open(leg);
        let parts = self.close_parts(leg, quantity)?;
        let stop = self.inner.lock().states.get(&leg.key()).map(|l| l.gen);
        let sending = Sending {
            claim,
            leg,
            by: SentBy::Close,
            stop,
            held: pos,
            known,
            anew,
            whole,
        };
        // Pressed anew: a refusal told before may be told again.
        self.inner.lock().forget_told(&leg.key(), &["refused"]);
        let mut sent = self.send_exit(&sending, &parts).await;
        if let Some(Halt::Refused(why)) = &sent.halt {
            self.tell_late_refusal(&leg.key(), why);
        }
        sent.unshown = unshown;
        sent.in_doubt = in_doubt;
        self.ask_for_a_pass();
        Ok(sent)
    }

    /// The position book cannot be read (`why`): the row the trader pressed
    /// says what to close, unless something of the position was sold since,
    /// or may be: the row may be from before it. No record is no proof of
    /// that just after one has ended.
    fn by_the_row(
        &self,
        leg: &ExitLeg,
        ask: Option<&Ask>,
        known: Option<&ExitAttempt>,
        why: &str,
    ) -> Result<LegPosition, NotClosed> {
        let side = |ask: &Ask| if ask.action == "SELL" { 1 } else { -1 };
        let sold = |ask: &&Ask| known.is_some_and(|a| a.takes(side(ask)));
        let Some(ask) = ask.filter(|ask| !sold(ask)) else {
            return Err(NotClosed::Unread(format!(
                "The position book could not be read, so nothing was sent for {}: {}. Try again in a moment.",
                leg.symbol, why
            )));
        };
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        inner.forget_closed(now);
        let since = if inner.last_closed.contains_key(&leg.key()) {
            "a position in it was closed less than a minute ago, so this one may be closed already"
        } else if (now - self.opened).num_milliseconds() < ROW_OLD_MS {
            "OpenAlgo was started less than a minute ago, so it does not know whether this position was closed just before"
        } else {
            return Ok(LegPosition::Net(side(ask) * ask.quantity));
        };
        refused(502, format!(
            "Nothing was sent for {}: the position book could not be read ({}), and {}. Refresh the positions and try again in a moment.",
            leg.symbol, why, since
        ))
    }

    /// An order of the page that an earlier version recorded, and the broker
    /// did not confirm, may be the same sale as the Close of `net`, when it is
    /// on the same side. It is not in the leg's record, so it holds back all
    /// of the Close.
    async fn none_in_doubt(&self, leg: &ExitLeg, net: i64) -> Result<(), NotClosed> {
        let action = if net > 0 { "SELL" } else { "BUY" };
        let (store, asked) = (self.store.clone(), leg.clone());
        let read = tokio::task::spawn_blocking(move || store.order_in_doubt(&asked, action)).await;
        match read
            .map_err(|e| e.to_string())
            .and_then(|r| r.map_err(|e| e.to_string()))
        {
            Ok(false) => Ok(()),
            Ok(true) => refused(409, repeat_refusal(leg)),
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
            let read = self.read_leg(leg, known).await;
            return read.map(|(pos, _)| (pos, now));
        };
        // Only this Close's own claim since the read.
        let untouched = self.inner.lock().moves == seen.moves + 1;
        if !untouched || (now - seen.at).num_milliseconds() >= BOOK_GOOD_MS {
            *seen = self.positions(&leg.mode).await?;
            seen.moves -= 1;
        }
        Ok(find(seen))
    }
}

/// The signed position to close, or that there is none. `blind`: the order
/// book cannot be read; `read_at`: when the position book was.
pub(super) fn held(
    leg: &ExitLeg,
    known: Option<&ExitAttempt>,
    pos: LegPosition,
    (blind, read_at): (bool, DateTime<Utc>),
) -> Result<i64, NotClosed> {
    let unshown = known.map(|a| (a, a.unshown(0, read_at, |_| true)));
    let unshown = unshown.filter(|(_, quantity)| *quantity != 0);
    match (pos, unshown) {
        (LegPosition::Net(n) | LegPosition::AtLeast(n), _) if n != 0 => Ok(n),
        _ if known.is_some_and(ExitAttempt::working) => {
            refused(409, under_way(leg, known, 0, blind))
        }
        (LegPosition::Net(_) | LegPosition::Missing, Some((a, quantity))) => {
            refused(409, not_shown_yet(leg, a, quantity))
        }
        (LegPosition::Net(_), _) if known.is_some_and(|a| a.may_have_opened(read_at)) => {
            refused(409, opened_maybe(leg))
        }
        (LegPosition::Net(_) | LegPosition::AtLeast(_), _) => {
            Err(NotClosed::Flat(nothing_open(leg)))
        }
        (LegPosition::Missing, _) if known.is_some_and(ExitAttempt::flattened) => {
            Err(NotClosed::Flat(nothing_open(leg)))
        }
        (LegPosition::Missing, _) => Err(NotClosed::Missing(format!(
            "The position book does not show a position in {}, so nothing was sent. Refresh the positions. If you still hold it, close it at the broker. {}",
            leg.symbol, REMOVE_IT_FIRST
        ))),
        (LegPosition::Unreadable, _) => Err(NotClosed::Unread(format!(
            "The broker did not return a readable position for {}, so nothing was sent. Check it at the broker.",
            leg.symbol
        ))),
    }
}

/// What a Close or an order of the page is told while the orders of its leg
/// cannot be read back.
pub(super) fn unreadable_orders(leg: &ExitLeg) -> String {
    format!(
        "The exit orders sent earlier for {} could not be read back, so nothing was sent. Check the position and the order book at the broker, then remove its stop or its target and set it again.",
        leg.symbol
    )
}

/// What a Close is told when the position book shows nothing, what was held
/// before is not known, and an order of the page may have opened a position.
fn opened_maybe(leg: &ExitLeg) -> String {
    format!(
        "The position book shows no position in {}, but it may not show your last order yet. Nothing was sent. Press Close again in half a minute.",
        leg.symbol
    )
}

/// What is said of `quantity` of a position that the page's orders have added,
/// and that the position book does not show yet.
pub(crate) fn not_in_the_book(quantity: i64) -> String {
    format!(
        "{quantity} more from your last order is not in the position book yet, so it was not closed. Refresh the positions and close it again in a few seconds."
    )
}

/// What a Close is told when the position book shows nothing, and the page's
/// orders, of `known`, have just opened a position of `unshown`, or, when not
/// all are known to have ended, still may.
fn not_shown_yet(leg: &ExitLeg, known: &ExitAttempt, unshown: i64) -> String {
    let quantity = unshown.abs();
    let order = if known.is_one_order(unshown) {
        let side = if unshown > 0 { "Buy" } else { "Sell" };
        format!("Your {side} of {quantity}")
    } else {
        format!("{quantity} from your last orders")
    };
    let (what, next) = if known.ended() {
        (
            "has just filled and the position book does not show it yet",
            "Refresh the positions and close it again in a few seconds.",
        )
    } else {
        (
            "may not have filled yet: the position book does not show it",
            "Look at the order book. Close the position once it is there, or cancel the order if it is still open.",
        )
    };
    format!(
        "{order} in {} {what}, so nothing was sent for it. {next}",
        leg.symbol
    )
}

/// The part of a position that a Close of it does not send for.
struct HeldBack<'a> {
    /// The orders sent before, while they have a say.
    orders: Option<&'a ExitAttempt>,
    held: LegPosition,
    /// What the Close sends, and what it says is not in the position book yet.
    closed: i64,
    /// What it does not send, for an order nobody has confirmed or because the
    /// position book may be ahead of an order or behind it.
    quantity: i64,
    /// The order book cannot be read.
    blind: bool,
}

impl HeldBack<'_> {
    /// What the trader may take for closed, and may not be; none when all of
    /// it was sent, or the orders under way close it.
    fn may_be_open(&self, leg: &ExitLeg) -> Option<String> {
        let unconfirmed = self.orders.and_then(|a| self.unconfirmed(leg, a));
        let (told, unconfirmed) = unconfirmed.map_or((0, None), |(n, said)| (n, Some(said)));
        let more = if matches!(self.held, LegPosition::AtLeast(_)) {
            Some(more_may_be_open(leg))
        } else {
            self.orders.and_then(|a| self.unseen(a, told))
        };
        let said: Vec<String> = [unconfirmed, more].into_iter().flatten().collect();
        (!said.is_empty()).then(|| said.join(" "))
    }

    /// The part that was held back for orders of `a` nobody has confirmed, and
    /// what is said of it; none when no such order holds it.
    fn unconfirmed(&self, leg: &ExitLeg, a: &ExitAttempt) -> Option<(i64, String)> {
        let in_doubt = || {
            let taking = a.taking(self.held.shown().unwrap_or_default().signum());
            taking.filter(|c| c.state == ChildState::Unconfirmed)
        };
        let first = in_doubt().next().filter(|_| self.quantity > 0)?;
        let open: i64 = in_doubt().map(ExitChild::open_qty).sum();
        let quantity = open.min(self.quantity);
        let said = format!(
            "{} more may be closed by {}, which {} has not confirmed, so that part was not sent again. {}",
            quantity, order_words(first), taker(&leg.key()), way_out(leg, "press Close again")
        );
        Some((quantity, said))
    }

    /// What is said of the part, less `told` of it, that stays open when the
    /// position book shows the orders of `a` already; none when they close it.
    fn unseen(&self, a: &ExitAttempt, told: i64) -> Option<String> {
        let net = self.held.shown().unwrap_or_default();
        let stays = a.may_stay_open(net, self.closed, self.quantity - told);
        let open = open_words(a).filter(|_| self.blind || a.explains(net));
        let why = match open {
            Some(orders) if self.blind => format!(
                "the order book cannot be read, so OpenAlgo does not know whether {orders} filled. Press Close again in half a minute."
            ),
            Some(orders) => format!(
                "OpenAlgo has not seen {orders} fill yet, and the position book may show that already. Press Close again in a few seconds."
            ),
            None => "the position book may not show your last order yet. Press Close again in half a minute.".into(),
        };
        (stays > 0).then(|| format!("{stays} more may still be open: {why}"))
    }
}

/// The orders of `a` that may still fill, as a sentence names them; none when
/// all have ended.
fn open_words(a: &ExitAttempt) -> Option<String> {
    let open = || a.children.iter().filter(|c| !c.terminal());
    let first = open().next()?;
    let has_number = |c: &ExitChild| c.order_id.is_some();
    Some(if open().any(has_number) {
        named(open())
    } else {
        order_words(first)
    })
}

fn nothing_open(leg: &ExitLeg) -> String {
    format!(
        "No position in {} is open any more, so nothing was sent.",
        leg.symbol
    )
}

/// What a Close is told of the orders that may still close the position of
/// `net` (0: none is shown); `blind`: the order book cannot be read.
fn under_way(leg: &ExitLeg, known: Option<&ExitAttempt>, net: i64, blind: bool) -> String {
    // Those that take from it, not one that opened it or adds to it. With no
    // position to tell by, the exits.
    let closes = |a: &ExitAttempt, c: &ExitChild| match net {
        0 => c.by != SentBy::Entry || c.signed(a.side()) < 0,
        net => c.signed(net) < 0,
    };
    let open: Vec<&ExitChild> = known.map_or_else(Vec::new, |a| {
        let orders = a.children.iter();
        orders.filter(|c| !c.terminal() && closes(a, c)).collect()
    });
    let hidden = open.iter().find(|c| c.change_refused);
    if let Some(id) = hidden.and_then(|c| c.order_id.as_deref()) {
        return format!(
            "Order {} for {} may still close this position: the broker refused a cancel or a change of it and shows it as rejected. Nothing was sent for this Close. Check the order at your broker. If it has ended, mark it as not placed on the Health page, then press Close again.",
            id, leg.symbol
        );
    }
    if let Some(c) = open.first().filter(|_| blind) {
        return may_have_filled(leg, c);
    }
    let unconfirmed = |c: &&&ExitChild| c.state == ChildState::Unconfirmed;
    if let Some(c) = open.iter().find(unconfirmed) {
        return format!(
            "{} was not confirmed by {} and may have closed this position. Nothing was sent for this Close. {}",
            sentence(&order_words(c)), taker(&leg.key()), way_out(leg, "press Close again")
        );
    }
    // The position book may show their fills already: then they do not close
    // what it shows now.
    let by_them = |a: &&ExitAttempt| a.expected().is_none() || a.explains(net);
    let stays = known.filter(by_them);
    let stays = stays.map_or(0, |a| a.may_stay_open(net, 0, net.abs()));
    if let Some(orders) = known.and_then(open_words).filter(|_| stays > 0) {
        return format!(
            "Nothing was sent for this Close of {}: OpenAlgo has not seen {} fill yet. The position book may show that already, and then {} stays open. Press Close again in a few seconds.",
            leg.symbol, orders, stays
        );
    }
    format!(
        "An exit for {} is already placed and not filled yet. Nothing was sent for this Close. Check the order book.",
        leg.symbol
    )
}

/// What the trader is told when orders sent earlier cover the position of
/// `net`.
fn covered(leg: &ExitLeg, known: Option<&ExitAttempt>, net: i64, blind: bool) -> String {
    if known.is_some_and(|a| a.taking(net.signum()).next().is_some()) {
        under_way(leg, known, net, blind)
    } else {
        // Without the position before the orders the book may be right.
        let is_behind = known.is_some_and(|a| a.expected().is_some());
        format!(
            "The exit for {} has filled and the position book {} yet. Nothing was sent for this Close. If the position is still there in half a minute, press Close again.",
            leg.symbol,
            if is_behind { "has not caught up" } else { "may not show it" }
        )
    }
}
