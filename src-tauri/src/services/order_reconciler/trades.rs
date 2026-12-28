//! What the trade book proves of one order. A trade under the order's own
//! number is proof that it was placed, and trades that add up to all of it are
//! proof that it has filled. A trade under another number says something only
//! while nobody is known to have that order. Not every broker's trade book
//! names the order as its order book does (5paisa and INDmoney give the
//! exchange's number): such a trade is nobody's, so it proves no fill, and by
//! its details it still counts against "not placed".

use super::{book_time, qty_of, text_of, Corroboration, Unconfirmed, TIMESTAMP_SLACK_SECS};
use serde_json::Value;
use std::collections::HashSet;

fn same(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

/// Whether the trade `t` has the order's symbol, exchange and side.
fn alike(t: &Value, u: &Unconfirmed<'_>) -> bool {
    same(&text_of(t, "symbol"), u.symbol)
        && same(&text_of(t, "exchange"), u.exchange)
        && same(&text_of(t, "action"), u.action)
}

/// What the trades `rows` add up to, or `None` when one of them does not say.
fn quantity_of<'a>(mut rows: impl Iterator<Item = &'a Value>) -> Option<i64> {
    rows.try_fold(0i64, |sum, t| {
        sum.checked_add(qty_of(t, "quantity").filter(|q| *q > 0)?)
    })
}

impl Corroboration {
    /// The trades under the order's own number.
    fn trades_of<'a>(&'a self, u: &'a Unconfirmed<'a>) -> impl Iterator<Item = &'a Value> {
        self.trades
            .iter()
            .filter(move |t| u.is_order(&text_of(t, "orderid")))
    }

    /// Whether the trade book shows a fill that could be this order's. First
    /// one under its own number, whoever else knows that: it was placed. Only
    /// what its owner has counted already (`u.filled`) says nothing new. Then
    /// one with its symbol, exchange and side, not timestamped before the
    /// placement; a row whose time cannot be read counts (never released on a
    /// guess), and so does one that names no order. One that is known to be
    /// another order's (`anothers`) does not.
    pub fn trade_seen(&self, u: &Unconfirmed<'_>, anothers: &dyn Fn(&str) -> bool) -> bool {
        if quantity_of(self.trades_of(u)).is_none_or(|q| q > u.filled) {
            return true;
        }
        let earliest = u
            .placed_at
            .map(|t| t - chrono::Duration::seconds(TIMESTAMP_SLACK_SECS));
        self.trades.iter().any(|t| {
            let order = text_of(t, "orderid");
            !u.is_order(&order)
                && (order.is_empty() || !anothers(&order))
                && alike(t, u)
                && match (earliest, book_time(t)) {
                    (Some(e), Some(at)) => at >= e,
                    _ => true,
                }
        })
    }

    /// Whether the order has filled by its own trades: they add up to exactly
    /// its quantity. A row listed twice is one trade. Less may be a part of
    /// it, more is a book that counts otherwise, and neither is proof.
    pub fn shows_filled(&self, u: &Unconfirmed<'_>) -> bool {
        let mut seen = HashSet::new();
        let each = self
            .trades_of(u)
            .filter(|t| match text_of(t, "tradeid").as_str() {
                "" => seen.insert(t.to_string()),
                id => seen.insert(id.to_string()),
            });
        let traded = quantity_of(each);
        traded == Some(u.quantity) && self.trades_of(u).all(|t| alike(t, u))
    }

    /// The orders the trades belong to.
    pub(super) fn traded_orders(&self) -> Vec<String> {
        self.trades.iter().map(|t| text_of(t, "orderid")).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};
    use serde_json::json;

    fn trade(order: &str, id: &str, quantity: Value) -> Value {
        json!({"symbol": "NIFTY24500CE", "exchange": "NFO", "action": "SELL", "quantity": quantity,
               "orderid": order, "tradeid": id, "timestamp": "2026-10-07 10:00:05"})
    }

    fn book(trades: Vec<Value>) -> Corroboration {
        Corroboration::from_books(&json!({ "data": trades }), &Value::Null)
    }

    /// An order that is `A1` at the broker, `filled` of its 130 known.
    fn a1(filled: i64) -> Unconfirmed<'static> {
        Unconfirmed {
            symbol: "NIFTY24500CE",
            exchange: "NFO",
            action: "SELL",
            quantity: 130,
            placed_at: Some(Utc.with_ymd_and_hms(2026, 10, 7, 4, 30, 0).unwrap()),
            order_id: Some("A1"),
            filled,
            ..Default::default()
        }
    }

    /// The order's own trade counts though everybody knows its number; the
    /// trade of an order that is known to be another's does not.
    #[test]
    fn an_orders_own_trade_is_proof_that_it_was_placed() {
        let known = |id: &str| ["A1", "B2"].contains(&id);
        let own = book(vec![trade("A1", "T1", json!(65))]);
        assert!(own.trade_seen(&a1(0), &known));
        let others = book(vec![trade("B2", "T1", json!(65))]);
        assert!(!others.trade_seen(&a1(0), &known));
        assert!(others.trade_seen(&a1(0), &|_| false), "nobody's");
        // Its own number is enough, whatever the row's details say.
        let mut odd = trade("A1", "T1", json!(65));
        odd["symbol"] = json!("NIFTY 24500 CE");
        assert!(book(vec![odd]).trade_seen(&a1(0), &known));
    }

    /// A part that is counted already says nothing new; more, or a quantity
    /// that cannot be read, does.
    #[test]
    fn a_known_part_is_no_new_proof() {
        let known = |_: &str| true;
        let part = || trade("A1", "T1", json!(65));
        assert!(!book(vec![part()]).trade_seen(&a1(65), &known));
        let more = book(vec![part(), trade("A1", "T2", json!("65"))]);
        assert!(more.trade_seen(&a1(65), &known));
        for quantity in [json!("x"), json!(0), Value::Null] {
            let unread = book(vec![part(), trade("A1", "T2", quantity)]);
            assert!(unread.trade_seen(&a1(65), &known));
        }
    }

    /// A trade that names no order may be anybody's, whatever an owner says
    /// of an empty number.
    #[test]
    fn a_trade_without_an_order_number_counts_by_its_details() {
        let nameless = book(vec![trade("", "T1", json!(130))]);
        assert!(nameless.trade_seen(&a1(0), &|_| true));
        assert!(!nameless.shows_filled(&a1(0)));
        let unanswered = Unconfirmed {
            order_id: Some(""),
            ..a1(0)
        };
        assert!(!nameless.shows_filled(&unanswered));
    }

    #[test]
    fn an_order_has_filled_when_its_own_trades_add_up_to_it() {
        let two = || vec![trade("A1", "T1", json!(65)), trade("A1", "T2", json!(65))];
        assert!(book(two()).shows_filled(&a1(0)));
        let beside = [two(), vec![trade("B2", "T3", json!(65))]].concat();
        assert!(book(beside).shows_filled(&a1(0)));
        assert!(!book(vec![]).shows_filled(&a1(0)));
        assert!(!book(vec![trade("A1", "T1", json!(65))]).shows_filled(&a1(0)));
        // The same trade twice, with its number or without one.
        for id in ["T1", ""] {
            let twice = vec![trade("A1", id, json!(65)); 2];
            assert!(!book(twice).shows_filled(&a1(0)), "{id}");
        }
        let too_much = [two(), vec![trade("A1", "T3", json!(65))]].concat();
        assert!(!book(too_much).shows_filled(&a1(0)));
        // An order of that number that is not this one.
        let mut bought = two();
        bought[0]["action"] = json!("BUY");
        assert!(!book(bought).shows_filled(&a1(0)));
    }
}
