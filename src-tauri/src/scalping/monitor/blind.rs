//! While the order book cannot be read, nothing says what became of the
//! orders of a leg, and a Close and a stop wait for those that may still
//! close the position. The position book can settle them alone: they have
//! filled once it has shown for `BOOK_LAG_GRACE_MS` just what is left when
//! all of them have, and they are over once the position they were to close
//! has been gone for as long. A row the broker leaves out proves neither.
//!
//! Orders on both sides may leave the position where it was when all of them
//! have filled and when none has. For them alone the trade book is read: each
//! that its own trades add up to has filled (`Corroboration::shows_filled`).
//! Without it, a position that only one side's fills explain settles that
//! side.
//!
//! Until then the trader is told what holds the position up. An order without
//! an answer is never settled like this: a Live one is put on the Health page
//! from here, so that the trader can mark it once the order book is back.

use super::held_orders::not_looked_for;
use super::reconcile::exit_unconfirmed;
use super::rest::Rest;
use super::telling::{late, named, notice, resting_reason, taker, Alert};
use super::{
    child_key, leg_position, run_mode, ChildState, ExitAttempt, ExitChild, Inner, LegPosition,
    RiskMonitor, SentBy, BOOK_LAG_GRACE_MS,
};
use crate::scalping::store::{ExitLeg, MODE_LIVE};
use crate::scalping::unconfirmed::{mode_word, REMOVE_IT_FIRST};
use crate::services::live_owner::LiveOwner;
use crate::services::order_reconciler::Corroboration;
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

/// Orders of an attempt that have ended, each by its place, and how.
type Ended = Vec<(usize, ChildState)>;

/// The orders of `a` that may still fill.
fn open_orders(a: &ExitAttempt) -> impl Iterator<Item = (usize, &ExitChild)> {
    a.children.iter().enumerate().filter(|(_, c)| !c.terminal())
}

/// Orders of `a` on both sides may still fill.
fn on_both_sides(a: &ExitAttempt) -> bool {
    [1, -1].iter().all(|side| a.taking(*side).next().is_some())
}

/// What the open orders of `a` came to, when the position book has shown
/// `net` long enough. Empty: it does not say.
fn by_position(a: &ExitAttempt, net: i64, now: DateTime<Utc>) -> Ended {
    let accepted = |c: &ExitChild| c.state == ChildState::Working && lasted(c.placed_at, now);
    let all_accepted = open_orders(a).all(|(_, c)| accepted(c));
    let Some(held) = a.expected().filter(|_| all_accepted && a.had_time(now)) else {
        return Ended::new();
    };
    let ended = |state: ChildState, which: &dyn Fn(&ExitChild) -> bool| -> Ended {
        let those = open_orders(a).filter(|(_, c)| which(c));
        those.map(|(i, _)| (i, state)).collect()
    };
    // What the orders of one side bring, sells negative.
    let brings = |side: i64| -> i64 {
        let those = open_orders(a).filter(|(_, c)| c.signed(side) > 0);
        those.map(|(_, c)| c.signed(c.open_qty())).sum()
    };
    if on_both_sides(a) {
        // Only all of one side, and nothing of the other, takes it that far.
        let alone = [1, -1].into_iter().find(|side| held + brings(*side) == net);
        return alone.map_or_else(Ended::new, |side| {
            ended(ChildState::Filled, &|c: &ExitChild| c.signed(side) > 0)
        });
    }
    let coming = brings(1) + brings(-1);
    if held + coming == net {
        return ended(ChildState::Filled, &|_| true);
    }
    // They were to close what the orders before them left, and cannot turn
    // it. From nothing held they open a position: none shown says only that
    // they have not filled yet.
    let closes = coming * held.signum() < 0 && coming.abs() <= held.abs();
    if closes && net * held.signum() <= 0 {
        return ended(ChildState::Dead, &|_| true);
    }
    Ended::new()
}

/// The open orders of `a`, on both sides, that have filled by their own
/// `trades`.
pub(super) fn by_trades(leg: &ExitLeg, a: &ExitAttempt, trades: &Corroboration) -> Ended {
    if !on_both_sides(a) {
        return Ended::new();
    }
    let accepted = open_orders(a).filter(|(_, c)| c.state == ChildState::Working);
    let filled = accepted.filter(|(_, c)| trades.shows_filled(&exit_unconfirmed(leg, c)));
    filled.map(|(i, _)| (i, ChildState::Filled)).collect()
}

impl Inner {
    /// Whether the order book of `mode` could not be read last time.
    pub(super) fn is_blind(&self, mode: &str) -> bool {
        self.blind.contains_key(mode)
    }

    /// The order book of `mode` cannot be read, since `now` or longer.
    pub(super) fn goes_blind(&mut self, mode: &'static str, now: DateTime<Utc>) {
        self.blind.entry(mode).or_insert_with(|| Blind {
            since: now,
            shown: HashMap::new(),
        });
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

    /// What the open orders of `a` came to by the position book, which shows
    /// `net` of the leg now (none: not this leg).
    pub(super) fn by_the_book(
        &mut self,
        (key, leg): (&str, &ExitLeg),
        a: &ExitAttempt,
        net: Option<i64>,
        now: DateTime<Utc>,
    ) -> Ended {
        let seen = |net: i64| (net, a.children.len());
        let long = net.filter(|net| self.shown_long(key, leg, seen(*net), now));
        long.map_or_else(Ended::new, |net| by_position(a, net, now))
    }

    /// The side the leg `key` is on (1 long, -1 short): what the position
    /// book shows says better than its orders `a` which of them may close it.
    fn shown_side(&self, key: &str, a: &ExitAttempt, net: Option<i64>) -> i64 {
        let shown = net.map(i64::signum).filter(|side| *side != 0);
        shown.unwrap_or_else(|| self.held_side(key, a))
    }

    /// The first order that holds a Close and the stop back because the order
    /// book has not been read for a while: told once per order, and once more
    /// when the trader has bought again since (`resting_reason`).
    pub(super) fn blind_rests(&self, key: &str, now: DateTime<Utc>) -> Option<Alert> {
        let e = self.attempts.get(key)?;
        let blind = self.blind.get(e.leg.mode.as_str())?;
        if !lasted(blind.since, now) {
            return None;
        }
        // One behind a refused cancel is told of on its own.
        let holds_up = |c: &&ExitChild| {
            c.state == ChildState::Working && !c.change_refused && lasted(c.placed_at, now)
        };
        let was = self.held_side(key, &e.attempt);
        let rest = self.rest(key, was, now);
        let side = match &rest {
            Rest::Open(open) => open.side,
            _ => was,
        };
        let resting = || e.attempt.taking(side).filter(holds_up);
        let first = resting().next()?;
        let open: i64 = resting().map(ExitChild::open_qty).sum();
        let beside = match &rest {
            Rest::Open(_) if rest.is_nothing() && !rest.is_turned() => {
                "No Close, no stop and no target sends anything beside it.".to_string()
            }
            Rest::Open(_) => format!("That part is not sent again.{}", rest.says()),
            _ => rest.says().trim_start().to_string(),
        };
        let message = format!(
            "{}: {} accepted {} for {}, but the order book cannot be read, so OpenAlgo does not know whether it has filled. {} {}",
            self.subject(key, first.by), taker(key), named(resting()), open, beside, what_to_check(key)
        );
        let reason = resting_reason(&e.attempt, side, first);
        Some(Alert::new(key, reason, message).leaves(was, rest))
    }
}

impl RiskMonitor {
    /// The order book of `mode` could not be read in a pass of the order
    /// reconciler: the legs are held against the position book, and those
    /// with orders on both sides against the trade book, each read once for
    /// all of them.
    pub async fn order_book_unread(&self, mode: RunMode) {
        let word = mode_word(mode);
        let session = LiveOwner::active(self.gateway.as_ref());
        let (legs, both_sides): (Vec<(String, ExitLeg)>, bool) = {
            let now = self.clock.now();
            let mut inner = self.inner.lock();
            inner.goes_blind(word, now);
            // The books of this session say nothing about another's orders.
            let own = |leg: &ExitLeg| {
                mode == RunMode::Sandbox || leg.owner.refusal(session.as_ref()).is_none()
            };
            let attempts = inner.attempts.iter();
            let of_mode = attempts.filter(|(_, e)| run_mode(&e.leg.mode) == mode && own(&e.leg));
            let both_sides = of_mode.clone().any(|(_, e)| on_both_sides(&e.attempt));
            let legs = of_mode.map(|(k, e)| (k.clone(), e.leg.clone())).collect();
            (legs, both_sides)
        };
        if legs.is_empty() {
            return;
        }
        // What is said of a position from here on depends on it.
        self.ask_who().await;
        let book = self.positions(word).await.ok();
        let book = book.as_ref().map(|b| &b.body);
        let trades = if both_sides {
            self.trades(mode).await.ok()
        } else {
            None
        };
        for (key, leg) in legs {
            let find = |b| leg_position(b, &leg.symbol, &leg.exchange, &leg.product);
            let net = match book.map(find) {
                Some(LegPosition::Net(net)) => Some(net),
                _ => None,
            };
            self.settle_blind(&key, &leg, net, trades.as_ref()).await;
            self.settle(&key, &leg, book).await;
            self.tell_blind(&key);
            if mode == RunMode::Live {
                self.list_unanswered(&key, &leg);
            }
        }
        self.tell_unanswered();
        self.remind(mode).await;
    }

    /// Open orders of a leg ended, by the trade book or else by the position
    /// book, which shows `net` (none: not this leg).
    async fn settle_blind(
        &self,
        key: &str,
        leg: &ExitLeg,
        net: Option<i64>,
        trades: Option<&Corroboration>,
    ) {
        let sent = {
            let inner = self.inner.lock();
            inner.attempts.get(key).map(|e| e.attempt.clone())
        };
        let Some(a) = sent else {
            return;
        };
        let by_its_trades = trades.map_or_else(Ended::new, |t| by_trades(leg, &a, t));
        let (book, ended) = {
            let now = self.clock.now();
            let mut inner = self.inner.lock();
            let by_the_book = inner.by_the_book((key, leg), &a, net, now);
            // Nobody is sending for it now.
            if inner.inflight.contains_key(key) {
                return;
            }
            if by_its_trades.is_empty() {
                ("position book", by_the_book)
            } else {
                ("trade book", by_its_trades)
            }
        };
        if ended.is_empty() {
            return;
        }
        let mut over = Vec::new();
        let change = |slot: &mut Option<ExitAttempt>| {
            let Some(there) = slot.as_mut().filter(|there| **there == a) else {
                return;
            };
            for (i, state) in ended {
                let Some(c) = there.children.get_mut(i) else {
                    continue;
                };
                if state == ChildState::Filled {
                    c.filled = c.qty;
                }
                c.state = state;
                over.push((child_key(key, &a.id, i), state));
            }
        };
        let (left, _) = self.update_attempt(leg, None, change).await;
        for (akey, state) in &over {
            self.absence.forget(akey);
            tracing::warn!(
                "Scalping order {} for {}: the order book cannot be read; by the {} it is {:?}",
                akey,
                leg.symbol,
                book,
                state
            );
        }
        let left = left.as_ref();
        let side = {
            let inner = self.inner.lock();
            inner.shown_side(key, left.unwrap_or(&a), net)
        };
        let holds_up = left.is_some_and(|a| a.taking(side).next().is_some());
        if !over.is_empty() && !holds_up {
            self.tell_no_longer_held_up(key, side, book);
        }
    }

    /// The trader was told that an order holds a Close and the stop of a
    /// position on `side` back, and `book` has settled it since.
    fn tell_no_longer_held_up(&self, key: &str, side: i64, book: &str) {
        let next = {
            let now = self.clock.now();
            let mut inner = self.inner.lock();
            let told = inner.forget_told(key, &["resting"]);
            if !told || !inner.troubled.remove(key) {
                return;
            }
            let rest = inner.rest(key, side, now);
            match &rest {
                Rest::Gone { .. } => "No position is open any more.".to_string(),
                Rest::Open(open) if open.acts() => match inner.guard_for(key, side) {
                    Some(guard) => {
                        format!("A Close and {} send orders for it again.", guard.either())
                    }
                    None => "A Close sends orders for it again.".to_string(),
                },
                _ => rest.says().trim_start().to_string(),
            }
        };
        let leg = notice(key, String::new(), false);
        let text = format!(
            "Scalping position in {} {}: by the {}, the orders OpenAlgo waited for are over. {}",
            leg.symbol, leg.exchange, book, next
        );
        self.tell(notice(key, text, false));
    }

    /// The Live orders of a leg without an answer are on the Health page while
    /// the order book cannot be read, too. Once a book that can be read has
    /// missed one for long enough the trader is asked about it there.
    fn list_unanswered(&self, key: &str, leg: &ExitLeg) {
        let now = self.clock.now();
        let waiting: Vec<(String, ExitChild)> = {
            let inner = self.inner.lock();
            let sent = inner.attempts.get(key).map(|e| &e.attempt);
            let each = sent.into_iter().flat_map(|a| {
                let orders = a.children.iter().enumerate();
                orders.map(move |(i, c)| (child_key(key, &a.id, i), c))
            });
            let lost = |c: &ExitChild| c.state == ChildState::Unconfirmed && late(c, now);
            each.filter(|(_, c)| lost(c))
                .map(|(akey, c)| (akey, c.clone()))
                .collect()
        };
        for (akey, c) in waiting {
            let u = exit_unconfirmed(leg, &c);
            if self.absence.hold_unread(&akey, &u, now) {
                self.absence.describe(&akey, &not_looked_for(leg, &c));
            }
        }
    }

    /// The trader is told of an order that holds a Close and the stop back
    /// (`Inner::blind_rests`).
    fn tell_blind(&self, key: &str) {
        let now = self.clock.now();
        let alert = self.inner.lock().blind_rests(key, now);
        self.raise(alert);
    }
}

/// What the trader can do about an order while the order book cannot be read.
pub(super) fn what_to_check(key: &str) -> String {
    if key.starts_with(MODE_LIVE) {
        format!(
            "Check the order in your broker's app. If it is still open there, cancel it before you close the position yourself. If it has ended and the position is still open, close the position there. {}",
            REMOVE_IT_FIRST
        )
    } else {
        "Look at the order book in a minute. If it stays empty, restart OpenAlgo.".to_string()
    }
}

/// What a Close is told of the order `c` while the order book cannot be read.
pub(super) fn may_have_filled(leg: &ExitLeg, c: &ExitChild) -> String {
    let what = match c.by {
        SentBy::Entry => "your order",
        SentBy::Close => "your Close",
        SentBy::Stop => "an exit OpenAlgo sent",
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
    use serde_json::json;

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

    /// What the last order came to with the position book at `net` for long,
    /// `secs` after it was placed.
    fn come_to(a: &ExitAttempt, net: i64, secs: i64) -> Option<ChildState> {
        by_position(a, net, at(secs))
            .last()
            .map(|(_, state)| *state)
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
            assert_eq!(come_to(&part, net, secs), want, "{net} after {secs} s");
        }
        let entry = sent(0, vec![order("BUY", 65, Working)]);
        assert_eq!(come_to(&entry, 65, 30), Some(Filled));
        assert_eq!(come_to(&entry, 0, 60), None, "it may still open one");
    }

    /// Out and in again: the book shows the same when both have filled and
    /// when neither has, so it settles neither. What only one side's fills
    /// explain settles that side, and nothing between the two does.
    #[test]
    fn orders_on_both_sides_are_settled_only_by_what_one_side_explains() {
        use ChildState::{Filled, Working};
        let sale = || order("SELL", 65, Working);
        let both = sent(65, vec![sale(), order("BUY", 65, Working)]);
        for (net, secs, want) in [
            (65, 600, vec![]),
            (0, 30, vec![(0, Filled)]),
            (0, 29, vec![]),
            (130, 30, vec![(1, Filled)]),
            (-65, 60, vec![]),
        ] {
            let ended = by_position(&both, net, at(secs));
            assert_eq!(ended, want, "{net} after {secs} s");
        }
        // Two sales and a Buy: 65 is one of the sales, or both and the Buy.
        let three = sent(130, vec![sale(), order("BUY", 65, Working), sale()]);
        assert_eq!(by_position(&three, 65, at(60)), vec![]);
        let sold = vec![(0, Filled), (2, Filled)];
        assert_eq!(by_position(&three, 0, at(60)), sold);
    }

    /// One without an answer may not be at the broker at all.
    #[test]
    fn an_order_without_an_answer_is_settled_by_no_position() {
        let lost = sent(65, vec![order("SELL", 65, ChildState::Unconfirmed)]);
        assert_eq!(come_to(&lost, 0, 60), None);
    }

    /// Orders on both sides are settled one by one, each by its own trades;
    /// those of one side alone are left to the position book.
    #[test]
    fn each_order_on_both_sides_is_settled_by_its_own_trades() {
        use ChildState::{Filled, Unconfirmed, Working};
        let named = |id: &str, c: ExitChild| ExitChild {
            order_id: Some(id.into()),
            ..c
        };
        let leg = ExitLeg {
            symbol: "NIFTY06OCT2622000CE".into(),
            exchange: "NFO".into(),
            product: "MIS".into(),
            mode: MODE_LIVE.into(),
            owner: LiveOwner::default(),
        };
        let trade = |order: &str, id: &str, action: &str, quantity: i64| {
            json!({"symbol": leg.symbol, "exchange": "NFO", "action": action,
                "quantity": quantity, "fill": quantity, "orderid": order, "tradeid": id})
        };
        let book = |rows: Vec<serde_json::Value>| {
            Corroboration::from_books(&json!({ "data": rows }), &json!(null))
        };
        let all = || {
            book(vec![
                trade("X3", "T1", "BUY", 65),
                trade("X1", "T2", "SELL", 65),
                trade("X3", "T3", "BUY", 65),
            ])
        };
        let sales = vec![
            named("X1", order("SELL", 65, Working)),
            named("X2", order("SELL", 65, Working)),
        ];
        let three = [sales.clone(), vec![named("X3", order("BUY", 130, Working))]];
        let three = sent(130, three.concat());
        let ended = by_trades(&leg, &three, &all());
        assert_eq!(ended, vec![(0, Filled), (2, Filled)]);
        assert_eq!(by_trades(&leg, &three, &book(vec![])), vec![]);
        assert_eq!(by_trades(&leg, &sent(130, sales), &all()), vec![]);
        // The Buy has no answer yet: it is not known by its number.
        let lost = vec![
            named("X1", order("SELL", 65, Working)),
            named("X3", order("BUY", 130, Unconfirmed)),
        ];
        let ended = by_trades(&leg, &sent(130, lost), &all());
        assert_eq!(ended, vec![(0, Filled)]);
    }

    /// Orders are over with their position only when they were to close it:
    /// not when nothing was held, and not when they can turn it.
    #[test]
    fn an_order_that_opens_or_turns_a_position_is_not_over_at_zero() {
        use ChildState::{Filled, Working};
        let mut sold = order("SELL", 65, Filled);
        sold.filled = 65;
        let opens = sent(65, vec![sold, order("SELL", 65, Working)]);
        assert_eq!(come_to(&opens, 0, 60), None);
        assert_eq!(come_to(&opens, -65, 60), Some(Filled));
        let turns = sent(65, vec![order("SELL", 130, Working)]);
        assert_eq!(come_to(&turns, 0, 60), None);
        assert_eq!(come_to(&turns, -65, 60), Some(Filled));
    }

    /// The position before the orders is not known: what they left is not
    /// either.
    #[test]
    fn an_unknown_position_before_them_settles_nothing() {
        let mut a = sent(0, vec![order("SELL", 65, ChildState::Working)]);
        a.net0_unknown = true;
        assert_eq!(come_to(&a, 0, 60), None);
    }
}
