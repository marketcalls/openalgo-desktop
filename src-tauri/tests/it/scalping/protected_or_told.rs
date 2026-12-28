//! The second and the third rule of the generated sequences (`three_orders`).
//! Once a stop has been hit for longer than the waits in docs/scalping.md, an
//! exit was sent, or the row or a message says which order the stop waits for:
//! that nobody knows why it is quiet is a failure of its own, whatever the
//! reason. And the last message about the rest of the position is true: it
//! says what the stop would send.

use super::*;
use openalgo_desktop_lib::scalping::monitor::{due, Due};

#[path = "../../../src/scalping/monitor/sequence_tests/left_by.rs"]
mod left_by;

/// The half minute the position book has to catch up with the last order, the
/// longest pause between two tries, and the passes in between.
const SAID: i64 = 70;

/// Since when a stop is hit, and what came of it. In seconds.
#[derive(Default)]
pub(super) struct Watch {
    hit: Option<i64>,
    /// How many exits were sent and messages heard, and when the last came.
    exits: usize,
    sent: i64,
    told: usize,
    heard: i64,
    /// When the row last said what the stop waits for.
    row: i64,
    /// What the last message about the rest of the position said is still sent
    /// for it, and when; and since when that is not so.
    word: Option<(i64, i64)>,
    untrue: Option<i64>,
}

/// The order was placed by `at` and may still take from a position on `side`.
fn takes(c: &ExitChild, side: i64, at: i64) -> bool {
    let sells = c.action == "SELL";
    !c.terminal() && sells == (side > 0) && c.placed_at.timestamp() <= at
}

impl Watch {
    /// `hit`: something is held, and the price is beyond the stop on it.
    /// `shown`: what a position book that can be read shows of it.
    pub(super) fn looks(
        &mut self,
        m: &M,
        hit: bool,
        exits: usize,
        shown: Option<i64>,
    ) -> Option<String> {
        let now = m.clock.now().timestamp();
        self.hit = hit.then(|| self.hit.unwrap_or(now));
        if exits > self.exits {
            (self.exits, self.sent) = (exits, now);
        }
        let told = m.alerts.lock().clone();
        if told.len() > self.told {
            let mut latest = told[self.told..].iter().rev();
            let left = latest.find_map(|t| left_by::left_by(t));
            self.word = left.map(|left| (now, left)).or(self.word);
            (self.told, self.heard) = (told.len(), now);
        }
        let leg = m.mon.exit_leg("live", OPT, "NFO", "MIS");
        if m.mon.waits_for(&leg.key()).is_some() {
            self.row = now;
        }
        let sent = m.mon.exit_attempt("live", OPT, "NFO", "MIS");
        let Some(since) = self.hit else {
            self.untrue = None;
            return None;
        };
        let untrue = self.is_untrue(sent.as_ref(), shown.unwrap_or_default(), m);
        if untrue.is_some() {
            return untrue;
        }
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

    /// The last word about the rest of the position has not been what the stop
    /// would send for a while, with the position book at `net` (0: it says
    /// nothing). It is over with the orders it was about.
    fn is_untrue(&mut self, sent: Option<&ExitAttempt>, net: i64, m: &M) -> Option<String> {
        let now = m.clock.now();
        let holds = |at: i64| {
            let mut orders = sent.iter().flat_map(|a| &a.children);
            orders.any(|c| takes(c, net.signum(), at))
        };
        let sends = match due(sent, net, now) {
            Due::Send { quantity, .. } => quantity,
            _ => 0,
        };
        let word = self.word.filter(|(at, _)| net != 0 && holds(*at));
        let said = word.map(|(_, said)| said).filter(|said| *said != sends);
        let now = now.timestamp();
        self.untrue = said.map(|_| self.untrue.unwrap_or(now));
        let since = self.untrue.filter(|since| now - since >= SAID)?;
        Some(format!(
            "told that {} is still sent, but for {} s it has been {}",
            said?,
            now - since,
            sends
        ))
    }
}
