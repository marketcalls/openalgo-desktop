//! While the order book cannot be read, nothing says what became of the
//! orders of a leg, and a Close and a stop wait for those that may still
//! close the position. The position book can settle them alone: they have
//! filled once it has shown for `BOOK_LAG_GRACE_MS` just what is left when
//! all of them have, and they are over once the position they were to close
//! has been gone for as long. A row the broker leaves out proves neither.
//! Until then the trader is told what holds the position up. An order without
//! an answer is never settled like this.

use super::telling::{named, subject, taker};
use super::{
    child_key, leg_position, run_mode, ChildState, ExitAttempt, ExitChild, Inner, LegPosition,
    RiskMonitor, SentBy, BOOK_LAG_GRACE_MS,
};
use crate::scalping::store::{ExitLeg, MODE_LIVE};
use crate::scalping::unconfirmed::mode_word;
use crate::services::live_owner::LiveOwner;
use crate::strategy::dispatch::RunMode;
use chrono::{DateTime, Utc};
use std::collections::HashMap;

/// An order book that cannot be read.
pub(super) struct Blind {
    since: DateTime<Utc>,
    /// What the position book has shown of each leg since.
    shown: HashMap<String, Shown>,
}

/// One position of a leg, read again and again beside the same orders.
struct Shown {
    net: i64,
    orders: usize,
    since: DateTime<Utc>,
}

fn lasted(since: DateTime<Utc>, now: DateTime<Utc>) -> bool {
    (now - since).num_milliseconds() >= BOOK_LAG_GRACE_MS
}

/// What the open orders of `a` came to, when the position book has shown
/// `net` long enough. None: it does not say.
fn come_to(a: &ExitAttempt, net: i64, now: DateTime<Utc>) -> Option<ChildState> {
    let open: Vec<&ExitChild> = a.children.iter().filter(|c| !c.terminal()).collect();
    let accepted = |c: &&ExitChild| c.state == ChildState::Working && lasted(c.placed_at, now);
    if open.is_empty() || !open.iter().all(accepted) || !a.had_time(now) {
        return None;
    }
    // On one side no other fills of them leave the same.
    let one_side = |side: i64| open.iter().all(|c| c.signed(side) > 0);
    let filled: i64 = open.iter().map(|c| c.signed(c.open_qty())).sum();
    let left = a.expected().map(|n| n + filled);
    let side = a.side();
    if left == Some(net) && (one_side(1) || one_side(-1)) {
        Some(ChildState::Filled)
    } else if side != 0 && one_side(-side) && net * side <= 0 {
        Some(ChildState::Dead)
    } else {
        None
    }
}

impl Inner {
    /// Whether the order book of `mode` could not be read last time.
    pub(super) fn is_blind(&self, mode: &str) -> bool {
        self.blind.contains_key(mode)
    }

    /// The position book shows `net` for the leg: whether it has for
    /// `BOOK_LAG_GRACE_MS`, beside the same orders.
    fn shown_long(
        &mut self,
        key: &str,
        leg: &ExitLeg,
        seen: (i64, usize),
        now: DateTime<Utc>,
    ) -> bool {
        let Some(blind) = self.blind.get_mut(leg.mode.as_str()) else {
            return false;
        };
        let (net, orders) = seen;
        let same = |s: &&Shown| (s.net, s.orders) == seen;
        let since = blind.shown.get(key).filter(same).map_or(now, |s| s.since);
        let shown = Shown { net, orders, since };
        blind.shown.insert(key.to_string(), shown);
        lasted(since, now)
    }
}

impl RiskMonitor {
    /// The order book of `mode` could not be read in a pass of the order
    /// reconciler: the legs are held against the position book alone, read
    /// once for all of them.
    pub async fn order_book_unread(&self, mode: RunMode) {
        let word = mode_word(mode);
        let session = LiveOwner::active(self.gateway.as_ref());
        let legs: Vec<(String, ExitLeg)> = {
            let now = self.clock.now();
            let mut inner = self.inner.lock();
            let blind = Blind {
                since: now,
                shown: HashMap::new(),
            };
            inner.blind.entry(word).or_insert(blind);
            // The books of this session say nothing about another's orders.
            let own = |leg: &ExitLeg| {
                mode == RunMode::Sandbox || leg.owner.refusal(session.as_ref()).is_none()
            };
            let of_mode = inner
                .attempts
                .iter()
                .filter(|(_, e)| run_mode(&e.leg.mode) == mode && own(&e.leg));
            of_mode.map(|(k, e)| (k.clone(), e.leg.clone())).collect()
        };
        if legs.is_empty() {
            return;
        }
        let book = self.positions(word).await.ok();
        let book = book.as_ref().map(|b| &b.body);
        for (key, leg) in legs {
            let find = |b| leg_position(b, &leg.symbol, &leg.exchange, &leg.product);
            if let Some(LegPosition::Net(net)) = book.map(find) {
                self.settle_blind(&key, &leg, net).await;
            }
            self.settle(&key, &leg, book).await;
            self.tell_blind(&key);
        }
    }

    /// The open orders of a leg ended, by the position book alone, which
    /// shows `net`.
    async fn settle_blind(&self, key: &str, leg: &ExitLeg, net: i64) {
        let now = self.clock.now();
        let (a, state) = {
            let mut inner = self.inner.lock();
            let Some(a) = inner.attempts.get(key).map(|e| e.attempt.clone()) else {
                return;
            };
            let seen = (net, a.children.len());
            let long = inner.shown_long(key, leg, seen, now);
            // Nobody is sending for it now.
            if !long || inner.inflight.contains_key(key) {
                return;
            }
            let Some(state) = come_to(&a, net, now) else {
                return;
            };
            (a, state)
        };
        let mut over = Vec::new();
        self.update_attempt(leg, None, |slot| {
            let Some(there) = slot.as_mut().filter(|there| **there == a) else {
                return;
            };
            let open = there.children.iter_mut().enumerate();
            for (i, c) in open.filter(|(_, c)| !c.terminal()) {
                if state == ChildState::Filled {
                    c.filled = c.qty;
                }
                c.state = state;
                over.push(child_key(key, &a.id, i));
            }
        })
        .await;
        for akey in &over {
            self.absence.forget(akey);
            tracing::warn!(
                "Scalping order {} for {}: the order book cannot be read; by the position book it is {:?}",
                akey,
                leg.symbol,
                state
            );
        }
    }

    /// The trader is told, once per order, of one that holds a Close and the
    /// stop back because the order book has not been read for a while.
    fn tell_blind(&self, key: &str) {
        let now = self.clock.now();
        let alert = {
            let inner = self.inner.lock();
            let Some(e) = inner.attempts.get(key) else {
                return;
            };
            let blind = inner.blind.get(e.leg.mode.as_str());
            if !blind.is_some_and(|b| lasted(b.since, now)) {
                return;
            }
            // One behind a refused cancel is told of on its own.
            let holds_up = |c: &&ExitChild| {
                c.state == ChildState::Working && !c.change_refused && lasted(c.placed_at, now)
            };
            let resting = || e.attempt.taking(e.attempt.side()).filter(holds_up);
            let Some(first) = resting().next() else {
                return;
            };
            let id = first.order_id.as_deref().unwrap_or_default();
            let open: i64 = resting().map(ExitChild::open_qty).sum();
            let message = format!(
                "{}: {} accepted {} for {}, but the order book cannot be read, so OpenAlgo does not know whether it has filled. No Close and no stop sends anything beside it. {}",
                subject(key, first.by), taker(key), named(resting()), open, what_to_check(key)
            );
            (format!("resting {}", id), message)
        };
        self.alert_once(key, &alert.0, alert.1);
    }
}

/// What the trader can do about an order while the order book cannot be read.
pub(super) fn what_to_check(key: &str) -> &'static str {
    if key.starts_with(MODE_LIVE) {
        "Check the order in your broker's app. If it has ended and the position is still open, close the position there."
    } else {
        "Look at the order book in a minute. If it stays empty, restart OpenAlgo."
    }
}

/// What a Close is told of the order `c` while the order book cannot be read.
pub(super) fn may_have_filled(leg: &ExitLeg, c: &ExitChild) -> String {
    let what = match c.by {
        SentBy::Entry => "your order",
        SentBy::Close => "your Close",
        SentBy::Stop => "the exit of the stop",
    };
    format!(
        "Nothing was sent for this Close. {} already closes the position in {}, and the order book cannot be read, so OpenAlgo does not know whether it has filled. {}",
        match c.order_id.as_deref() {
            Some(id) => format!("Order {} ({})", id, what),
            None => "An earlier order".to_string(),
        },
        leg.symbol,
        what_to_check(&leg.key())
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, TimeZone};

    fn at(secs: i64) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 10, 5, 5, 0, 0).unwrap() + Duration::seconds(secs)
    }

    fn order(action: &str, qty: i64, state: ChildState) -> ExitChild {
        ExitChild {
            order_id: Some("X1".into()),
            client_tag: None,
            action: action.into(),
            qty,
            filled: 0,
            state,
            placed_at: at(0),
            net_before: None,
            by: SentBy::Close,
            change_refused: false,
            levels: None,
        }
    }

    fn sent(net0: i64, children: Vec<ExitChild>) -> ExitAttempt {
        ExitAttempt {
            children,
            ..ExitAttempt::new(net0, LiveOwner::default())
        }
    }

    /// Filled when the book shows what all of them leave, over when the
    /// position is gone otherwise, and nothing before half a minute.
    #[test]
    fn the_position_book_alone_settles_accepted_orders_after_half_a_minute() {
        use ChildState::{Dead, Filled, Working};
        let part = sent(130, vec![order("SELL", 65, Working)]);
        for (net, secs, want) in [
            (65, 30, Some(Filled)),
            (65, 29, None),
            (130, 60, None),
            (0, 60, Some(Dead)),
            (-65, 60, Some(Dead)),
        ] {
            assert_eq!(come_to(&part, net, at(secs)), want, "{net} after {secs} s");
        }
        let entry = sent(0, vec![order("BUY", 65, Working)]);
        assert_eq!(come_to(&entry, 65, at(30)), Some(Filled));
        assert_eq!(come_to(&entry, 0, at(60)), None, "it may still open one");
    }

    /// Orders on both sides can leave the same in several ways; one without
    /// an answer may not be at the broker at all.
    #[test]
    fn orders_on_both_sides_or_without_an_answer_stay() {
        use ChildState::{Unconfirmed, Working};
        let both = vec![order("BUY", 65, Working), order("SELL", 65, Working)];
        assert_eq!(come_to(&sent(65, both), 65, at(60)), None);
        let lost = sent(65, vec![order("SELL", 65, Unconfirmed)]);
        assert_eq!(come_to(&lost, 0, at(60)), None);
    }

    /// The position before the orders is not known: what they left is not
    /// either.
    #[test]
    fn an_unknown_position_before_them_settles_nothing() {
        let mut a = sent(0, vec![order("SELL", 65, ChildState::Working)]);
        a.net0_unknown = true;
        assert_eq!(come_to(&a, 0, at(60)), None);
    }
}
