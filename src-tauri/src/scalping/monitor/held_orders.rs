//! Orders of a leg that OpenAlgo cannot follow to their end: two orders in the
//! order book that one without an answer could be, one that the book does not
//! show, and one behind a refused cancel or change. The trader is told, and a
//! Live one is on the Health page until it is settled.
//!
//! What happened to the order does not change, and is said once. How the
//! position stands beside it does: that sentence is made from what the position
//! book shows and from the rule that decides what is sent (`Inner::rest`), for
//! the message, which is followed by another when it is not true any more, and
//! for the Health page at each look.

use super::rest::Rest;
use super::telling::{begins, taker, Alert};
use super::{parse_child_key, ExitChild, Inner, RiskMonitor, SentBy};
use crate::scalping::store::{ExitLeg, MODE_LIVE};
use crate::scalping::unconfirmed::REMOVE_IT_FIRST;
use crate::services::order_reconciler::{part_unread, BookSnapshot, HeldOrder};
use chrono::{DateTime, Utc};

/// What kind of alert tells of an order of `by` held without an answer: what
/// `tell_answered` says at the end is about exits. That its part of the book is
/// `unread` is told on its own, so that what the whole book says is told too.
pub(super) fn held_kind(by: SentBy, unread: bool) -> &'static str {
    match (by, unread) {
        (SentBy::Entry, false) => "page_order",
        (SentBy::Entry, true) => "page_unread",
        (_, false) => "held",
        (_, true) => "unread",
    }
}

/// The order `child` of `leg`, which `n` orders in the order book could be.
pub(super) fn unclear(key: &str, leg: &ExitLeg, child: &ExitChild, n: usize) -> String {
    format!(
        "{} {}: {} orders in the order book match an order {} did not confirm, and nothing tells them apart. It is not sent again. Check the order book. It is settled once all of them have filled, or when you sign in to your broker on the next trading day.",
        begins(child.by), leg.symbol, n, taker(key)
    )
}

/// The order `child` of `leg` has no answer, and `book` does not show it, or
/// leaves out the part it would be in.
pub(super) fn not_found(leg: &ExitLeg, child: &ExitChild, book: &BookSnapshot) -> String {
    let what = if book.leaves_out(&leg.exchange) {
        part_unread(&leg.exchange, "was placed")
    } else {
        "OpenAlgo did not find it in the order book. It may still be at the broker, so it is not sent again. Check the broker's order book and trade book. If the order is not there, mark it as not placed on the Health page. If it is there, OpenAlgo cannot tell that it is this one: manage that order in your broker's app.".to_string()
    };
    format!("{}, and {}", not_confirmed(leg, child), what)
}

/// The order `child` of `leg` has no answer, and the order book cannot be read.
pub(super) fn not_looked_for(leg: &ExitLeg, child: &ExitChild) -> String {
    let what = "its order book cannot be read, so OpenAlgo does not know whether it was placed. It is not sent again. Check it in your broker's app. Once the order book can be read again, OpenAlgo looks for the order there, and you can mark it as not placed here if it is not in it.";
    format!("{}, and {}", not_confirmed(leg, child), what)
}

fn not_confirmed(leg: &ExitLeg, child: &ExitChild) -> String {
    format!(
        "{} {}: the broker did not confirm the {} {} {} on {}",
        begins(child.by),
        leg.symbol,
        child.action,
        child.qty,
        leg.symbol,
        leg.exchange
    )
}

/// The order `id` of `leg` was accepted, and `book` does not show it, or leaves
/// out the part it would be in.
pub(super) fn gone(leg: &ExitLeg, child: &ExitChild, id: &str, book: &BookSnapshot) -> String {
    let what = if book.leaves_out(&leg.exchange) {
        part_unread(&leg.exchange, "has filled")
    } else {
        "the broker's order book no longer shows it. It is not sent again. Check the order book and trade book. If it is not there, mark it as not placed on the Health page.".to_string()
    };
    format!(
        "{} {}: order {} ({} {}) was accepted, but {}",
        begins(child.by),
        leg.symbol,
        id,
        child.action,
        child.qty,
        what
    )
}

/// The order `id` of `leg` is behind a refused cancel or change. Not the text
/// that strategies use (`refused_change_message`): they cannot be told that the
/// order has ended, and this one can.
pub(super) fn change_refused(leg: &ExitLeg, child: &ExitChild, id: &str) -> String {
    format!(
        "{} {}: the broker refused a cancel or a change of order {} ({} {}) and shows it as rejected, but it may still be working. It is not sent again. Check the order at your broker. If it has ended, mark it as not placed on the Health page.",
        begins(child.by), leg.symbol, id, child.action, child.qty
    )
}

impl Inner {
    /// The side of the position of the leg `key`: from nothing held, the one
    /// its order `c` may have opened. 0 when nobody knows what was held.
    pub(super) fn side_beside(&self, key: &str, c: &ExitChild) -> i64 {
        let record = self.attempts.get(key).map(|e| &e.attempt);
        match record.map_or(0, |a| self.held_side(key, a)) {
            0 if record.is_none_or(|a| !a.net0_unknown) => c.signed(1),
            side => side,
        }
    }

    /// How the position of the leg `key` stands beside its order `c`, with the
    /// side it was on and what is said of it.
    fn beside(&self, key: &str, c: &ExitChild, now: DateTime<Utc>) -> (i64, Rest, String) {
        let was = self.side_beside(key, c);
        let rest = self.rest(key, was, now);
        let mut says = rest.says();
        if rest.is_nothing() {
            let app = if key.starts_with(MODE_LIVE) {
                " in your broker's app"
            } else {
                ""
            };
            says = format!(
                "{} Until this order is settled, manage this position yourself{}. {}",
                says, app, REMOVE_IT_FIRST
            );
        }
        (was, rest, says)
    }

    /// The trader is told of the order `c` that is held for them: `what`
    /// happened to it, and how the position stands beside it.
    pub(super) fn held(
        &self,
        (key, reason): (&str, String),
        c: &ExitChild,
        what: &str,
        now: DateTime<Utc>,
    ) -> Alert {
        let (was, rest, says) = self.beside(key, c, now);
        Alert::new(key, reason, format!("{}{}", what, says)).leaves(was, rest)
    }

    /// How the position stands beside the order `id` now; empty once that has
    /// ended.
    fn beside_held(&self, id: &str, now: DateTime<Utc>) -> String {
        let found = parse_child_key(id).and_then(|(key, attempt, i)| {
            let sent = self.attempts.get(key)?;
            let order = sent.attempt.children.get(i)?;
            let is_it = sent.attempt.id == attempt && !order.terminal();
            is_it.then(|| self.beside(key, order, now).2)
        });
        found.unwrap_or_default()
    }
}

impl RiskMonitor {
    /// The order `child` is held for the trader: listed on the Health page, and
    /// told, with `what` happened to it.
    pub(super) fn tell_held(
        &self,
        (key, book): (&str, &BookSnapshot),
        (kind, akey): (&str, &str),
        child: &ExitChild,
        what: &str,
    ) {
        self.absence.describe(akey, what);
        let reason = format!("{} {}", kind, akey);
        self.ask_who();
        let now = self.clock.now();
        let alert = self.inner.lock().held((key, reason), child, what, now);
        book.alert_held(alert.text.clone());
        self.raise([alert]);
    }

    /// Live orders held for the trader (P0-3), each with how the position
    /// stands beside it now.
    pub fn held_orders(&self) -> Vec<HeldOrder> {
        let mut held = self.absence.held();
        if held.is_empty() {
            return held;
        }
        self.ask_who();
        let now = self.clock.now();
        let inner = self.inner.lock();
        for order in &mut held {
            order.message.push_str(&inner.beside_held(&order.id, now));
        }
        held
    }
}
