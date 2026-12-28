//! Orders of a leg that OpenAlgo cannot follow to their end: two orders in the
//! order book that one without an answer could be, one that the book does not
//! show, and one behind a refused cancel or change. The trader is told, and a
//! Live one is on the Health page until it is settled.
//!
//! What happened to the order does not change, and is said once. What it leaves
//! for the stop does: that sentence is made from the rule that decides what is
//! sent (`Inner::left`), for the message, which is followed by another when it
//! is not true any more, and for the Health page at each look.

use super::rest::Left;
use super::telling::{begins, taker, Alert};
use super::{parse_child_key, ExitChild, Inner, RiskMonitor, SentBy};
use crate::scalping::store::{ExitLeg, MODE_LIVE};
use crate::scalping::unconfirmed::REMOVE_IT_FIRST;
use crate::services::order_reconciler::{part_unread, BookSnapshot, HeldOrder};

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
    /// its order `c` may have opened.
    pub(super) fn side_beside(&self, key: &str, c: &ExitChild) -> i64 {
        let record = self.attempts.get(key);
        match record.map_or(0, |e| self.held_side(key, &e.attempt)) {
            0 => c.signed(1),
            side => side,
        }
    }

    /// What the order `c` of the leg `key` leaves of the position for the stop
    /// or a Close, with the side of that position.
    fn beside(&self, key: &str, c: &ExitChild) -> (i64, Left, String) {
        let side = self.side_beside(key, c);
        let left = self.left(key, side);
        let mut says = self.of_the_rest(key, side);
        if left.is_nothing() {
            let app = if key.starts_with(MODE_LIVE) {
                " in your broker's app"
            } else {
                ""
            };
            says = if self.is_gone(key, side) {
                " The position book shows no open position now. Until this order is settled, a stop on this contract may send nothing.".to_string()
            } else {
                format!(
                    "{} Until this order is settled, manage this position yourself{}. {}",
                    says, app, REMOVE_IT_FIRST
                )
            };
        }
        (side, left, says)
    }

    /// The trader is told of the order `c` that is held for them: `what`
    /// happened to it, and what it leaves for the stop.
    pub(super) fn held(&self, key: &str, reason: String, c: &ExitChild, what: &str) -> Alert {
        let (side, left, says) = self.beside(key, c);
        Alert::new(key, reason, format!("{}{}", what, says)).leaves(side, left)
    }

    /// What the order `id` leaves for the stop now; empty once it has ended.
    fn beside_held(&self, id: &str) -> String {
        let found = parse_child_key(id).and_then(|(key, attempt, i)| {
            let sent = self.attempts.get(key)?;
            let order = sent.attempt.children.get(i)?;
            let is_it = sent.attempt.id == attempt && !order.terminal();
            is_it.then(|| self.beside(key, order).2)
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
        let alert = self.inner.lock().held(key, reason, child, what);
        book.alert_held(alert.text.clone());
        self.raise([alert]);
    }

    /// Live orders held for the trader (P0-3), each with what it leaves for the
    /// stop now.
    pub fn held_orders(&self) -> Vec<HeldOrder> {
        let mut held = self.absence.held();
        let inner = self.inner.lock();
        for order in &mut held {
            order.message.push_str(&inner.beside_held(&order.id));
        }
        held
    }
}
