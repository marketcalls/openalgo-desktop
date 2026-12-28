//! The second rule of the generated sequences (`three_orders`): once a stop
//! has been hit for longer than the waits in docs/scalping.md, an exit was
//! sent, or the row or a message says which order the stop waits for. That
//! nobody knows why it is quiet is a failure of its own, whatever the reason.

use super::*;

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
}

impl Watch {
    /// `hit`: something is held, and the price is beyond the stop on it.
    pub(super) fn looks(&mut self, m: &M, hit: bool, exits: usize) -> Option<String> {
        let now = m.clock.now().timestamp();
        self.hit = hit.then(|| self.hit.unwrap_or(now));
        if exits > self.exits {
            (self.exits, self.sent) = (exits, now);
        }
        let told = m.alerts.lock().len();
        if told > self.told {
            (self.told, self.heard) = (told, now);
        }
        let leg = m.mon.exit_leg("live", OPT, "NFO", "MIS");
        if m.mon.waits_for(&leg.key()).is_some() {
            self.row = now;
        }
        let since = self.hit?;
        let sent = m.mon.exit_attempt("live", OPT, "NFO", "MIS");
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
}
