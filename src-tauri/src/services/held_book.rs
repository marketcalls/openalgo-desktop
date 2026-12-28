//! The position book the app's own checks read: the scalping terminal, a
//! strategy's Stop and the search for an order without an answer.
//!
//! Its rows are those of `/api/v1/positionbook`, with what is not known of a
//! position said beside them. None of that is shown to an API client or a
//! page ([`for_a_page`]):
//!
//! * `unread`, beside the rows: the exchanges the broker did not return. A
//!   position missing there may still be open;
//! * `unlisted`, beside the rows: the exchanges of the rows in contracts that
//!   the contract list does not have. Such a row may be any position there,
//!   which the last check before an order is released has to know;
//! * a row whose `quantity` is null: the broker has the position, and does not
//!   settle how much of it is open;
//! * a row with `at_least`: as much as it says is held for certain, and there
//!   may be more.

use super::account_service::position_row;
use super::core::{BrokerHandle, Reply};
use super::order_reconciler::UNLISTED;
use crate::brokers::common::mapping::{same_product, Exchange};
use crate::brokers::common::position_read::Held;
use crate::brokers::types::Position;
use crate::scalping::store::MODE_LIVE;
use crate::state::AppState;
use serde_json::{json, Value};
use std::collections::BTreeSet;

const UNREAD: &str = "unread";
const AT_LEAST: &str = "at_least";

/// Reads it at the broker.
///
/// The next order of the scalping page takes what was held before it from the
/// last read (`scalping::monitor::reads`). Of a position with an `at_least`
/// row nobody knows that: counted from the certain part, an order that closed
/// some of a short turned it into a long, whose stop then took the place of
/// the short's. So a read with such a row is noted here, without a size for
/// it. It began after the read of whoever asked for the book, so it is the one
/// that stays.
pub(crate) async fn read(ctx: &AppState, h: &BrokerHandle) -> Reply {
    let monitor = &ctx.scalping.monitor;
    let reading = monitor.reading_positions(MODE_LIVE);
    let held = match h.broker.get_held_positions(&h.auth).await {
        Ok(held) => held,
        Err(e) => return Reply::error(500, e.client_message()),
    };
    let mut book = body(&held);
    let unlisted = unlisted(ctx, &held);
    if !unlisted.is_empty() {
        book[UNLISTED] = json!(unlisted);
    }
    if !held.at_least.is_empty() {
        monitor.positions_read(reading, &without_uncertain_sizes(&book), &held.unread);
    }
    Reply::ok(book)
}

/// `book` with no size for the positions of which more may be open.
fn without_uncertain_sizes(book: &Value) -> Value {
    let mut book = book.clone();
    let rows = book.get_mut("data").and_then(Value::as_array_mut);
    for row in rows.into_iter().flatten().filter(|row| at_least(row)) {
        row["quantity"] = Value::Null;
    }
    book
}

/// The exchanges of what is `held` in contracts that the contract list does
/// not have; empty for one whose exchange is no exchange of OpenAlgo's.
fn unlisted(ctx: &AppState, held: &Held) -> BTreeSet<String> {
    let listed = ctx.brokers.symbols().snapshot();
    let unknown = |p: &&Position| listed.by_symbol(&p.exchange, &p.symbol).is_none();
    let exchange = |p: &Position| match p.exchange.parse::<Exchange>() {
        Ok(e) => e.to_string(),
        Err(_) => String::new(),
    };
    let held = [&held.positions, &held.at_least, &held.unknown];
    let positions = held.into_iter().flatten();
    positions.filter(unknown).map(exchange).collect()
}

/// The book of what is `held`.
fn body(held: &Held) -> Value {
    let mut rows: Vec<Value> = held.positions.iter().map(position_row).collect();
    rows.extend(held.at_least.iter().map(|p| {
        let mut row = position_row(p);
        row[AT_LEAST] = json!(true);
        row
    }));
    rows.extend(held.unknown.iter().map(|p| {
        let mut row = position_row(p);
        row["quantity"] = Value::Null;
        row
    }));
    let mut body = json!({"status": "success", "data": rows});
    if !held.unread.is_empty() {
        body[UNREAD] = json!(held.unread);
    }
    body
}

/// Whether more of the position than `row` says may be open.
pub(crate) fn at_least(row: &Value) -> bool {
    row.get(AT_LEAST).and_then(Value::as_bool) == Some(true)
}

/// Whether more of this position than `book` says may be open.
pub(crate) fn may_hold_more(book: &Value, symbol: &str, exchange: &str, product: &str) -> bool {
    let rows = book.get("data").and_then(Value::as_array);
    let is = |row: &Value, key: &str, wanted: &str| {
        let value = row.get(key).and_then(Value::as_str);
        value.is_some_and(|v| v.eq_ignore_ascii_case(wanted))
    };
    rows.into_iter().flatten().any(|row| {
        at_least(row)
            && is(row, "symbol", symbol)
            && is(row, "exchange", exchange)
            && same_product(exchange, row["product"].as_str().unwrap_or(""), product)
    })
}

/// The same book for a page: the positions whose size is known, in the web's
/// fields only.
pub(crate) fn for_a_page(mut book: Value) -> Value {
    if let Some(book) = book.as_object_mut() {
        book.remove(UNREAD);
        book.remove(UNLISTED);
    }
    if let Some(rows) = book.get_mut("data").and_then(Value::as_array_mut) {
        rows.retain(|row| row.get("quantity").is_none_or(|q| !q.is_null()));
        for row in rows.iter_mut().filter_map(Value::as_object_mut) {
            row.remove(AT_LEAST);
        }
    }
    book
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brokers::types::Position;

    fn position(symbol: &str, quantity: i32) -> Position {
        Position {
            symbol: symbol.into(),
            exchange: "NFO".into(),
            product: "NRML".into(),
            quantity,
            overnight_quantity: 0,
            average_price: 100.0,
            ltp: 100.0,
            pnl: 0.0,
            realized_pnl: 0.0,
            unrealized_pnl: 0.0,
            buy_quantity: 0,
            buy_value: 0.0,
            sell_quantity: 0,
            sell_value: 0.0,
            average_price_basis: None,
        }
    }

    /// The checks are told what is not known of a position; a page gets the
    /// rows of the position book and nothing else.
    #[test]
    fn what_is_not_known_is_for_the_checks_only() {
        let (known, least) = (position("A", 75), position("B", 150));
        let held = Held {
            positions: vec![known.clone()],
            at_least: vec![least.clone()],
            unknown: vec![position("C", 75)],
            unread: vec!["MCX"],
        };
        let mut book = body(&held);
        book[UNLISTED] = json!(["NFO"]);
        let quantities = |book: &Value| -> Vec<Value> {
            let rows = book["data"].as_array().unwrap().iter();
            rows.map(|row| row["quantity"].clone()).collect()
        };
        assert_eq!(quantities(&book), [json!(75), json!(150), Value::Null]);
        let noted = without_uncertain_sizes(&book);
        assert_eq!(quantities(&noted), [json!(75), Value::Null, Value::Null]);
        assert_eq!(book["unread"], json!(["MCX"]));
        let more = |symbol: &str| may_hold_more(&book, symbol, "nfo", "NRML");
        assert!(more("B") && !more("A") && !more("C"));
        assert!(!may_hold_more(&book, "B", "NFO", "MIS"));

        let rows = [position_row(&known), position_row(&least)];
        let shown = json!({"status": "success", "data": rows});
        assert_eq!(for_a_page(book), shown);
    }
}
