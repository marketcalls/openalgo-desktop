//! The position books as they were read last, whoever read them: the page's
//! own list, this monitor, or the order reconciler's pass. An order of the
//! page takes the position before it from here, so that it does not have to
//! wait for the broker first (`placing`).
//!
//! A read is used only when it cannot be behind the orders known here:
//!
//! * it has ended. The order is not sent yet, so its own fill is not in it;
//! * it began after the last order of the contract ended, whoever placed
//!   that one. While orders of the leg are under way its record goes on, and
//!   the position before them is not asked for at all;
//! * it was read through the session the order goes through;
//! * it is not older than `RECENT_MS`: what the trader does in the broker's
//!   own app is seen by a new read only.

use super::{leg_position, LegPosition, RiskMonitor};
use crate::scalping::store::{ExitLeg, MODE_LIVE};
use crate::services::live_owner::LiveOwner;
use chrono::{DateTime, Utc};
use serde_json::{json, Value};
use std::collections::HashMap;

/// How old a read may be. The page reads its list again every 20 seconds
/// while it shows a contract.
const RECENT_MS: i64 = 30_000;
/// How long every read of a book has to fail before it counts as one that
/// cannot be read: a single read can fail at any time.
const UNREAD_MS: i64 = 10_000;

/// A read of a position book that has begun.
pub struct Reading {
    mode: String,
    owner: LiveOwner,
    at: DateTime<Utc>,
    /// Its place among the reads and the ends of orders.
    turn: u64,
}

/// The reads that ended last, and when orders ended.
#[derive(Default)]
pub(super) struct Reads {
    turn: u64,
    /// Reads that began before this say nothing any more.
    void: u64,
    /// The last read of each mode's book.
    last: HashMap<String, (Reading, Value)>,
    /// When an order of a contract (symbol, exchange) last ended.
    traded: HashMap<(String, String), (u64, DateTime<Utc>)>,
    /// The first and the last read of each mode's book that failed since one
    /// that did not.
    failed: HashMap<String, (DateTime<Utc>, DateTime<Utc>)>,
}

impl Reads {
    fn next(&mut self) -> u64 {
        self.turn += 1;
        self.turn
    }

    pub(super) fn begin(&mut self, mode: &str, owner: LiveOwner, at: DateTime<Utc>) -> Reading {
        Reading {
            mode: mode.to_string(),
            owner,
            at,
            turn: self.next(),
        }
    }

    /// The read has ended with `book`. One that began before the last one
    /// ended late, and says less.
    pub(super) fn end(&mut self, reading: Reading, book: Value) {
        self.failed.remove(&reading.mode);
        let last = self.last.get(&reading.mode);
        let since = last.map_or(self.void, |(last, _)| last.turn.max(self.void));
        if reading.turn > since {
            self.last.insert(reading.mode.clone(), (reading, book));
        }
    }

    /// The book of `mode` could not be read, or not in good time.
    pub(super) fn fail(&mut self, mode: &str, now: DateTime<Utc>) {
        let failed = self.failed.entry(mode.to_string()).or_insert((now, now));
        failed.1 = now;
    }

    /// No read of the book of `leg` has gone well for a while, or the last one
    /// did not say where the leg stands: every exit of it reads that first.
    pub(super) fn is_unread(&self, leg: &ExitLeg) -> bool {
        let for_long = |(from, to): &(DateTime<Utc>, DateTime<Utc>)| {
            (*to - *from).num_milliseconds() >= UNREAD_MS
        };
        let left_out = |(_, book): &(Reading, Value)| {
            let stands = leg_position(book, &leg.symbol, &leg.exchange, &leg.product);
            stands == LegPosition::Unreadable
        };
        self.failed.get(&leg.mode).is_some_and(for_long)
            || self.last.get(&leg.mode).is_some_and(left_out)
    }

    /// An order of the contract ended, or may have: a read that began before
    /// `now` can be behind it.
    pub(super) fn traded(&mut self, symbol: &str, exchange: &str, now: DateTime<Utc>) {
        let turn = self.next();
        let old = |at: DateTime<Utc>| (now - at).num_milliseconds() >= RECENT_MS;
        self.traded.retain(|_, (_, at)| !old(*at));
        let contract = (symbol.to_string(), exchange.to_string());
        self.traded.insert(contract, (turn, now));
    }

    /// An order of the contract of `leg` ended after `at`, not longer ago than
    /// `RECENT_MS`.
    pub(super) fn traded_since(&self, leg: &ExitLeg, at: DateTime<Utc>) -> bool {
        let contract = (leg.symbol.clone(), leg.exchange.clone());
        let ended = self.traded.get(&contract);
        ended.is_some_and(|(_, ended)| *ended > at)
    }

    /// The reads of `mode` (of both: `None`) say nothing from here on, nor
    /// does one that is under way.
    pub(super) fn forget(&mut self, mode: Option<&str>) {
        self.void = self.next();
        self.last.retain(|of, _| mode.is_some_and(|m| m != of));
        self.failed.retain(|of, _| mode.is_some_and(|m| m != of));
    }

    /// The net position of `leg` in the last read of its book, however long
    /// ago, 0 when that showed none; none without a read of its session, or
    /// one that did not say. What was sent since is not in it: the record of
    /// the orders is counted beside it (`ExitAttempt::free`).
    pub(super) fn shown(&self, leg: &ExitLeg) -> Option<i64> {
        let (read, book) = self.last.get(&leg.mode)?;
        let own = leg.mode != MODE_LIVE || leg.owner.refusal(Some(&read.owner)).is_none();
        match leg_position(book, &leg.symbol, &leg.exchange, &leg.product) {
            LegPosition::Net(net) if own => Some(net),
            LegPosition::Missing if own => Some(0),
            _ => None,
        }
    }

    /// Where `leg` stands by the last read; none when it says nothing.
    pub(super) fn says(&self, leg: &ExitLeg, now: DateTime<Utc>) -> Option<LegPosition> {
        let (read, book) = self.last.get(&leg.mode)?;
        let recent = now.signed_duration_since(read.at).num_milliseconds() < RECENT_MS;
        let contract = (leg.symbol.clone(), leg.exchange.clone());
        let ended = self.traded.get(&contract).map_or(0, |(turn, _)| *turn);
        let own = leg.mode != MODE_LIVE || leg.owner.refusal(Some(&read.owner)).is_none();
        (recent && ended < read.turn && own)
            .then(|| leg_position(book, &leg.symbol, &leg.exchange, &leg.product))
    }
}

impl RiskMonitor {
    /// A read of `mode`'s position book begins now.
    pub fn reading_positions(&self, mode: &str) -> Reading {
        let session = LiveOwner::active(self.gateway.as_ref());
        let owner = session.filter(|_| mode == MODE_LIVE).unwrap_or_default();
        let now = self.clock.now();
        self.inner.lock().reads.begin(mode, owner, now)
    }

    /// That read has ended, with `book` (the position book's reply) and the
    /// exchanges the broker did not return.
    pub fn positions_read(&self, reading: Reading, book: &Value, unread: &[&str]) {
        let book = json!({"data": book.get("data"), "unread": unread});
        self.inner.lock().reads.end(reading, book);
    }

    /// A read of `mode`'s position book failed, or took too long.
    pub(super) fn positions_unread(&self, mode: &str) {
        let now = self.clock.now();
        self.inner.lock().reads.fail(mode, now);
    }

    /// An order of the contract was placed or filled somewhere in OpenAlgo.
    pub fn contract_traded(&self, symbol: &str, exchange: &str) {
        let now = self.clock.now();
        self.inner.lock().reads.traded(symbol, exchange, now);
    }

    /// Positions of `mode` (`None`: of either) moved, and nothing says which.
    pub fn positions_moved(&self, mode: Option<&str>) {
        self.inner.lock().reads.forget(mode);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;
    use serde_json::json;

    const CALL: &str = "NIFTY06OCT2622000CE";
    const PUT: &str = "NIFTY06OCT2622000PE";

    fn leg(symbol: &str, account: &str) -> ExitLeg {
        ExitLeg {
            symbol: symbol.into(),
            exchange: "NFO".into(),
            product: "MIS".into(),
            mode: MODE_LIVE.into(),
            owner: session(account),
        }
    }

    fn session(account: &str) -> LiveOwner {
        LiveOwner::new("zerodha", account)
    }

    fn holding(quantity: i64) -> Value {
        json!({"data": [{"symbol": CALL, "exchange": "NFO", "product": "MIS", "quantity": quantity}]})
    }

    fn at(secs: i64) -> DateTime<Utc> {
        DateTime::<Utc>::UNIX_EPOCH + Duration::seconds(secs)
    }

    /// The last read says what is held, for half a minute.
    #[test]
    fn a_read_says_what_is_held_while_it_is_recent() {
        let mut r = Reads::default();
        let call = leg(CALL, "AB1");
        assert_eq!(r.says(&call, at(0)), None);
        let read = r.begin(MODE_LIVE, session("AB1"), at(0));
        assert_eq!(r.says(&call, at(0)), None, "not ended yet");
        r.end(read, holding(65));
        assert_eq!(r.says(&call, at(29)), Some(LegPosition::Net(65)));
        let put = leg(PUT, "AB1");
        assert_eq!(r.says(&put, at(29)), Some(LegPosition::Missing));
        assert_eq!(r.says(&call, at(30)), None);
        assert_eq!(r.says(&leg(CALL, "XY9"), at(1)), None, "another account's");
    }

    /// A read that began before the last order of a contract ended may be
    /// behind it, whenever it ends itself.
    #[test]
    fn a_read_from_before_an_order_ended_says_nothing_of_its_contract() {
        let mut r = Reads::default();
        let (call, put) = (leg(CALL, "AB1"), leg(PUT, "AB1"));
        let before = r.begin(MODE_LIVE, session("AB1"), at(0));
        r.traded(CALL, "NFO", at(1));
        r.end(before, holding(0));
        assert_eq!(r.says(&call, at(1)), None);
        assert_eq!(r.says(&put, at(1)), Some(LegPosition::Missing));
        let after = r.begin(MODE_LIVE, session("AB1"), at(1));
        r.end(after, holding(65));
        assert_eq!(r.says(&call, at(1)), Some(LegPosition::Net(65)));
    }

    /// Two reads that overlap: the later one counts, whichever ends last.
    #[test]
    fn a_read_that_ends_late_does_not_replace_a_later_one() {
        let mut r = Reads::default();
        let first = r.begin(MODE_LIVE, session("AB1"), at(0));
        let second = r.begin(MODE_LIVE, session("AB1"), at(1));
        r.end(second, holding(65));
        r.end(first, holding(0));
        assert_eq!(r.says(&leg(CALL, "AB1"), at(2)), Some(LegPosition::Net(65)));
    }

    /// One read that fails says nothing. A book that no read has got for ten
    /// seconds, or that leaves the leg out, cannot be read until one does.
    #[test]
    fn a_book_cannot_be_read_once_its_reads_have_failed_for_a_while() {
        let mut r = Reads::default();
        let call = leg(CALL, "AB1");
        r.fail(MODE_LIVE, at(0));
        assert!(!r.is_unread(&call), "one read");
        r.fail(MODE_LIVE, at(9));
        assert!(!r.is_unread(&call));
        r.fail(MODE_LIVE, at(10));
        assert!(r.is_unread(&call));
        let read = r.begin(MODE_LIVE, session("AB1"), at(11));
        r.end(read, holding(65));
        r.fail(MODE_LIVE, at(12));
        assert!(!r.is_unread(&call), "one has gone well since");
        let read = r.begin(MODE_LIVE, session("AB1"), at(13));
        r.end(read, json!({"data": [], "unread": ["NFO"]}));
        assert!(r.is_unread(&call), "its exchange was left out");
    }

    /// Nothing read in an earlier session is used in the next, and neither
    /// is a read that session began.
    #[test]
    fn a_session_that_ended_leaves_no_read() {
        let mut r = Reads::default();
        let read = r.begin(MODE_LIVE, session("AB1"), at(0));
        r.end(read, holding(65));
        let under_way = r.begin(MODE_LIVE, session("AB1"), at(0));
        r.forget(None);
        assert_eq!(r.says(&leg(CALL, "AB1"), at(0)), None);
        r.end(under_way, holding(65));
        assert_eq!(r.says(&leg(CALL, "AB1"), at(0)), None);
    }
}
