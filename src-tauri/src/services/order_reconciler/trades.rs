//! What the trade book proves of one order. A trade under the order's own
//! number is proof that it was placed, and trades that add up to all of it are
//! proof that it has filled. A trade under another number says something only
//! while nobody is known to have that order: by its details it may be this
//! one, and then it proves no fill, but it counts against "not placed". 5paisa
//! gives the exchange's number, and INDmoney does while its order book does not
//! show the order.
//!
//! A row may leave out its contract or its side: INDmoney and Rupeezy take
//! them from the order book, which may not have the order. What is left out
//! says nothing. It is no reason to call an order not placed, and none to
//! doubt a fill under the order's own number.
//!
//! A row's `quantity` is what the web shows, and at some brokers that is the
//! whole order's on every row, however little of it has traded. What a row
//! proves is in `fill` or `filled_so_far` (`OrderGateway::trades`, from
//! `brokers::types::Traded`), and a row with neither proves no fill.

use super::matching::{names_another, same};
use super::{
    book_time, leaves_out, qty_of, text_of, Corroboration, Unconfirmed, TIMESTAMP_SLACK_SECS,
};
use serde_json::Value;
use std::collections::HashSet;

/// What the row alone has traded.
const FILL: &str = "fill";
/// What the row alone has traded, or all that its order has by then.
const SO_FAR: &str = "filled_so_far";
/// The web's quantity: never less than what has traded.
const SHOWN: &str = "quantity";

/// The symbol, exchange and side of the trade `t`, each empty when it leaves
/// that out.
fn details(t: &Value) -> [String; 3] {
    ["symbol", "exchange", "action"].map(|key| text_of(t, key))
}

/// Whether the trade `t` names the order's symbol, exchange and side.
fn alike(t: &Value, u: &Unconfirmed<'_>) -> bool {
    let [symbol, exchange, side] = details(t);
    same(&symbol, u.symbol) && same(&exchange, u.exchange) && same(&side, u.action)
}

/// Whether the trade `t` names something else in one of them.
fn of_another(t: &Value, u: &Unconfirmed<'_>) -> bool {
    let [symbol, exchange, side] = details(t);
    names_another(u, (&symbol, &exchange, &side))
}

/// Whether what the trade `t` of the order `u` says is in units. Rupeezy
/// counts MCX in lots, and a row that leaves out its exchange does not say so.
fn in_units(t: &Value, u: &Unconfirmed<'_>) -> bool {
    !same(u.exchange, "MCX") || !text_of(t, "exchange").is_empty()
}

/// The first of `keys` that the row `t` has a quantity under.
fn told(t: &Value, keys: &[&str]) -> Option<i64> {
    let mut each = keys.iter().filter_map(|key| qty_of(t, key));
    each.find(|quantity| *quantity > 0)
}

/// What the trades `rows` add up to, or `None` when one of them says it under
/// none of `keys`.
fn sum_of<'a>(mut rows: impl Iterator<Item = &'a Value>, keys: &[&str]) -> Option<i64> {
    rows.try_fold(0i64, |sum, t| sum.checked_add(told(t, keys)?))
}

/// What has traded for certain by the trades `rows` of one order: all that
/// they say each of them alone has, or else the most that one of them says.
fn at_least(rows: &[&Value]) -> Option<i64> {
    let largest = || {
        let each = rows.iter().filter_map(|t| told(t, &[FILL, SO_FAR]));
        each.max()
    };
    sum_of(rows.iter().copied(), &[FILL]).or_else(largest)
}

impl Corroboration {
    /// The trades under the order's own number.
    fn trades_of<'a>(&'a self, u: &'a Unconfirmed<'a>) -> impl Iterator<Item = &'a Value> {
        self.trades
            .iter()
            .filter(move |t| u.is_order(&text_of(t, "orderid")))
    }

    /// Whether the broker did not return the trades of `exchange`.
    pub(super) fn trades_left_out(&self, exchange: &str) -> bool {
        leaves_out(&self.trades_unread, exchange)
    }

    /// Whether the trade book shows a fill that could be this order's: one
    /// under its own number that is new, or one that may be its by the rest.
    pub fn trade_seen(&self, u: &Unconfirmed<'_>, anothers: &dyn Fn(&str) -> bool) -> bool {
        self.new_fill(u) || self.may_be_its(u, anothers).next().is_some()
    }

    /// Whether no trade says that it is this order's: each that counts leaves
    /// out its contract or its side.
    pub(super) fn all_leave_something_out(
        &self,
        u: &Unconfirmed<'_>,
        anothers: &dyn Fn(&str) -> bool,
    ) -> bool {
        !self.new_fill(u) && self.may_be_its(u, anothers).all(|t| !alike(t, u))
    }

    /// Whether there is a fill under the order's own number, whoever else
    /// knows that: it was placed. Only what its owner has counted already
    /// (`u.filled`) says nothing new, when its rows cannot come to more than
    /// that.
    fn new_fill(&self, u: &Unconfirmed<'_>) -> bool {
        let at_most = sum_of(self.trades_of(u), &[FILL, SO_FAR, SHOWN]);
        let at_most = at_most.filter(|_| self.trades_of(u).all(|t| in_units(t, u)));
        at_most.is_none_or(|q| q > u.filled)
    }

    /// The trades under other numbers that may be this order's: none that
    /// names another contract or the other side, or is timestamped before the
    /// placement. A row whose time cannot be read counts (never released on a
    /// guess), and so does one that names no order. One that is known to be
    /// another order's (`anothers`) does not.
    fn may_be_its<'a>(
        &'a self,
        u: &'a Unconfirmed<'a>,
        anothers: &'a dyn Fn(&str) -> bool,
    ) -> impl Iterator<Item = &'a Value> {
        let earliest = u
            .placed_at
            .map(|t| t - chrono::Duration::seconds(TIMESTAMP_SLACK_SECS));
        self.trades.iter().filter(move |t| {
            let order = text_of(t, "orderid");
            !u.is_order(&order)
                && (order.is_empty() || !anothers(&order))
                && !of_another(t, u)
                && match (earliest, book_time(t)) {
                    (Some(e), Some(at)) => at >= e,
                    _ => true,
                }
        })
    }

    /// Whether the order has filled by its own trades: they come to exactly
    /// its quantity by what they say has traded, and none of them names
    /// another contract or side. A row listed twice is one trade. Less may be
    /// a part of it, more is a book that counts otherwise, and neither is
    /// proof.
    pub fn shows_filled(&self, u: &Unconfirmed<'_>) -> bool {
        let mut seen = HashSet::new();
        let each: Vec<&Value> = self
            .trades_of(u)
            .filter(|t| match text_of(t, "tradeid").as_str() {
                "" => seen.insert(t.to_string()),
                id => seen.insert(id.to_string()),
            })
            .collect();
        at_least(&each) == Some(u.quantity) && self.trades_of(u).all(|t| !of_another(t, u))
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

    /// A row that says what it alone traded.
    fn trade(order: &str, id: &str, quantity: Value) -> Value {
        json!({"symbol": "NIFTY24500CE", "exchange": "NFO", "action": "SELL", "quantity": quantity,
               "fill": quantity, "orderid": order, "tradeid": id,
               "timestamp": "2026-10-07 10:00:05"})
    }

    /// Two rows of `A1`, whose quantity is `quantity` and each of which says
    /// `told` of what has traded.
    fn two_rows(quantity: i64, told: &Value) -> Vec<Value> {
        let row = |id: &str| {
            let mut row = trade("A1", id, json!(quantity));
            row["fill"] = Value::Null;
            for (key, traded) in told.as_object().unwrap() {
                row[key] = traded.clone();
            }
            row
        };
        vec![row("T1"), row("T2")]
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

    /// A row whose quantity is the whole order's: what it traded is beside it.
    /// Without that it proves that the order was placed, and not how much of
    /// it has filled.
    #[test]
    fn a_row_that_names_the_orders_quantity_is_not_all_of_it() {
        let part = &two_rows(130, &json!({"fill": 65}))[..1];
        assert!(!book(part.to_vec()).shows_filled(&a1(0)));
        assert!(book(part.to_vec()).trade_seen(&a1(0), &|_| true));
        assert!(!book(part.to_vec()).trade_seen(&a1(65), &|_| true));
        let both = book(two_rows(130, &json!({"fill": 65})));
        assert!(both.shows_filled(&a1(0)));
        assert!(both.trade_seen(&a1(65), &|_| true));
        let untold = book(two_rows(130, &json!({}))[..1].to_vec());
        assert!(!untold.shows_filled(&a1(0)));
        assert!(untold.trade_seen(&a1(65), &|_| true), "more may have");
    }

    /// Rows that may each say what the order has filled so far are not added
    /// up: two of 65 are 65 or 130, and only one of 130 is all of it.
    #[test]
    fn rows_that_say_what_has_filled_so_far_are_not_added_up() {
        let halves = book(two_rows(65, &json!({"filled_so_far": 65})));
        assert!(!halves.shows_filled(&a1(0)));
        assert!(halves.trade_seen(&a1(65), &|_| true), "it may be 130");
        let known = book(two_rows(65, &json!({"filled_so_far": 65}))[..1].to_vec());
        assert!(!known.trade_seen(&a1(65), &|_| true));
        let all = book(two_rows(130, &json!({"filled_so_far": 130})));
        assert!(all.shows_filled(&a1(0)));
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

    /// What a row leaves out of its symbol, exchange and side says nothing
    /// against it: it may be the order's, and one under the order's own number
    /// is. A row that names something else in any of them is not. A symbol
    /// without its exchange is the broker's own word for the contract.
    #[test]
    fn what_a_trade_leaves_out_says_nothing_against_it() {
        for (key, value, may_be) in [
            ("symbol", "", true),
            ("symbol", "NIFTY24500PE", false),
            ("exchange", "", true),
            ("exchange", "BFO", false),
            ("action", "", true),
            ("action", "unknown", true),
            ("action", "BUY", false),
        ] {
            let row = |order| {
                let mut row = trade(order, "T1", json!(130));
                row[key] = json!(value);
                book(vec![row])
            };
            let case = format!("{key}: {value:?}");
            assert_eq!(row("B2").trade_seen(&a1(0), &|_| false), may_be, "{case}");
            assert!(!row("B2").trade_seen(&a1(0), &|id| id == "B2"), "{case}");
            assert_eq!(row("A1").shows_filled(&a1(0)), may_be, "{case}");
        }
        let mut own_word = trade("B2", "T1", json!(130));
        own_word["symbol"] = json!("NSE_FO|NIFTY 24500 CE");
        own_word["exchange"] = json!("");
        assert!(book(vec![own_word]).trade_seen(&a1(0), &|_| false));
    }

    /// Rupeezy counts MCX in lots, which a row without its exchange does not
    /// say: 1 may be the lot that is known, or all of it is unknown.
    #[test]
    fn a_quantity_without_its_exchange_may_be_in_lots_on_mcx() {
        let mut short = trade("A1", "T1", json!(1));
        short["exchange"] = json!("");
        let on = |exchange| Unconfirmed { exchange, ..a1(1) };
        let short = book(vec![short]);
        assert!(short.trade_seen(&on("MCX"), &|_| true));
        assert!(!short.trade_seen(&on("NFO"), &|_| true));
    }
}
