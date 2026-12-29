//! The second and the third rule of the generated sequences (`three_orders`).
//! Once a stop has been hit for longer than the waits in docs/scalping.md, an
//! exit was sent, or the row or a message says which order the stop waits for:
//! that nobody knows why it is quiet is a failure of its own, whatever the
//! reason. And whatever the last message says of the position and of what is
//! sent for it is what the position book shows and what the stop would send:
//! whether the stop is hit or not, also for a position that an order has turned,
//! which its stop is not for, and for one without a stop.

use super::*;
use openalgo_desktop_lib::scalping::monitor::{due, Due};

#[path = "../../../src/scalping/monitor/sequence_tests/left_by.rs"]
mod left_by;
use left_by::{said, Said, Truth};

/// The half minute the position book has to catch up with the last order, the
/// longest pause between two tries, and the passes in between.
const SAID: i64 = 70;
/// What the position book has to show the last order that ended.
const BOOK_BEHIND: i64 = 30;

/// Since when a stop is hit, and what came of it. In seconds.
#[derive(Default)]
pub(super) struct Watch {
    hit: Option<i64>,
    /// How many exits were sent and messages heard, and when the last came.
    exits: usize,
    sent: i64,
    told: usize,
    over: usize,
    heard: i64,
    /// When the row last said what the stop waits for.
    row: i64,
    /// What the last message about the position said of what is sent for it, when,
    /// and whether an order that may take from the position was open then; and
    /// since when that is not so.
    word: Option<(i64, Vec<Said>, bool)>,
    untrue: Option<i64>,
    /// When OpenAlgo was started last: it tells of the orders anew, but not of
    /// each that was told of before.
    started: i64,
}

/// The order may still take from a position on `side`.
fn takes(c: &ExitChild, side: i64) -> bool {
    !c.terminal() && (c.action == "SELL") == (side > 0)
}

impl Watch {
    pub(super) fn starts_again(&mut self, m: &M) {
        self.started = m.clock.now().timestamp();
    }

    /// The first message of these that says something of the position.
    fn first_word<'a>(mut texts: impl Iterator<Item = &'a String>) -> Option<Vec<Said>> {
        // What was so when the position book was read last says nothing of now.
        let is_of_now = |text: &&String| !text.contains("when OpenAlgo tried last");
        texts.find_map(|text| {
            let says = said(text);
            let says_something = !says.is_empty() || !is_of_now(&text);
            says_something.then(|| if is_of_now(&text) { says } else { Vec::new() })
        })
    }

    /// `stop`: the side of the position the stop is for, when there is one.
    /// `hit`: something is held, and the price is beyond the stop on it.
    /// `shown`: what a position book that can be read shows of it.
    pub(super) fn looks(
        &mut self,
        m: &M,
        (stop, hit): (Option<i64>, bool),
        exits: usize,
        shown: Option<i64>,
    ) -> Option<String> {
        let now = m.clock.now().timestamp();
        self.hit = hit.then(|| self.hit.unwrap_or(now));
        if exits > self.exits {
            (self.exits, self.sent) = (exits, now);
        }
        let (told, over) = (m.alerts.lock().clone(), m.over.lock().clone());
        // What is over is said before what is left.
        let latest = told[self.told..].iter().rev();
        let latest = latest.chain(over[self.over..].iter().rev());
        if let Some(says) = Self::first_word(latest) {
            let takes = |c: &ExitChild| shown.is_some_and(|net| takes(c, net.signum()));
            let taking = m.mon.exit_attempt("live", OPT, "NFO", "MIS");
            let taking = taking.is_some_and(|a| a.children.iter().any(takes));
            self.word = Some((now, says, taking));
        }
        if told.len() > self.told {
            self.heard = now;
        }
        (self.told, self.over) = (told.len(), over.len());
        let leg = m.mon.exit_leg("live", OPT, "NFO", "MIS");
        if m.mon.waits_for(&leg.key()).is_some() {
            self.row = now;
        }
        let sent = m.mon.exit_attempt("live", OPT, "NFO", "MIS");
        let untrue = self.is_untrue(sent.as_ref(), (shown.unwrap_or_default(), stop), m);
        if untrue.is_some() {
            return untrue;
        }
        let since = self.hit?;
        let ended = sent.as_ref().and_then(|a| a.settled_at);
        let ended = ended.map_or(0, |t| t.timestamp());
        let quiet = since.max(self.sent).max(self.row).max(ended);
        // Told of the order it waits for before it was hit: that will do.
        let open = sent
            .iter()
            .flat_map(|a| &a.children)
            .filter(|c| !c.terminal());
        let from = open.map(|c| c.placed_at.timestamp()).fold(since, i64::min);
        (now - quiet >= SAID && self.heard < from).then(|| {
            format!(
                "hit for {} s, and for {} s no word",
                now - since,
                now - quiet
            )
        })
    }

    /// The last word about the position has not been what the `stop` for that
    /// side would send for a while, or a Close, with the position book at `net`
    /// (0: it says nothing).
    fn is_untrue(
        &mut self,
        sent: Option<&ExitAttempt>,
        (net, stop): (i64, Option<i64>),
        m: &M,
    ) -> Option<String> {
        let now = m.clock.now();
        let sends = match due(sent, net, now) {
            Due::Send { quantity, .. } => quantity,
            _ => 0,
        };
        let now = now.timestamp();
        let orders = || sent.iter().flat_map(|a| &a.children);
        let is_waiting = orders().any(|c| takes(c, net.signum()));
        let ended = sent.and_then(|a| a.settled_at);
        let had_time = ended.is_none_or(|at| now - at.timestamp() >= BOOK_BEHIND);
        // It is over with the orders it was about.
        let stands = |at: i64, taking: bool| {
            let by_then = |c: &ExitChild| !c.terminal() && c.placed_at.timestamp() <= at;
            orders().any(|c| by_then(c) && (!taking || takes(c, net.signum())))
        };
        let word = self.word.as_ref();
        let word = word.filter(|(at, _, taking)| stands(*at, *taking));
        let word = word.filter(|(at, _, _)| self.hit.is_some() || *at > self.started);
        let word = word.filter(|_| net != 0 && (is_waiting || had_time));
        let untrue = word.and_then(|(_, says, _)| {
            let truth = Truth {
                side: net.signum(),
                held: net.abs(),
                stop: stop.map(|side| if side == net.signum() { sends } else { 0 }),
                target: None,
                close: sends,
            };
            let is_wrong = |says: &&Said| says.says_too_much(truth).is_some();
            says.iter().find(is_wrong).copied()
        });
        self.untrue = untrue.map(|_| self.untrue.unwrap_or(now));
        let since = self.untrue.filter(|since| now - since >= SAID)?;
        Some(format!(
            "told of {:?}, but for {} s {} have been held and {} would be sent",
            untrue?,
            now - since,
            net,
            sends
        ))
    }
}
