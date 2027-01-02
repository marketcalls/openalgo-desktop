//! The orders a run placed with nobody asked, on its own row (migration
//! `181_agent_routine_run_orders`, the web's `orders` of a code run): what its
//! report and its card tell of them.
//!
//! Each call is written down **before it is sent**, as one whose answer never
//! came, and again with its answer. So a run that broke off in between, or an
//! app that was closed, leaves one that says to check the order book.

use super::read_json;
use crate::agent::tools::orders::MUTATING_TOOLS;
use crate::db::sqlite::migrations::add_column;
use crate::error::Result;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

/// The calls a run's row keeps; a run may make fewer
/// ([`CALLS_PER_RUN`](crate::agent::routines::alone::CALLS_PER_RUN)).
const KEPT: usize = 20;
/// The longest sentence kept with one.
const MESSAGE_CHARS: usize = 300;

/// Migration `181_agent_routine_run_orders`.
pub fn migrate(conn: &Connection) -> Result<()> {
    add_column(conn, "ag_routine_run", "orders", "TEXT")
}

/// What became of a call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Became {
    #[serde(rename = "done")]
    Done,
    /// Semi-Auto: it waits in the Action Center.
    #[serde(rename = "queued for approval")]
    Queued,
    /// The risk guard, OpenAlgo or the broker refused it; nothing was placed.
    #[serde(rename = "refused")]
    Refused,
    /// No answer came, so it may be at the broker.
    #[serde(rename = "unknown")]
    Unknown,
}

/// One call, in the web's words for its fields.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OrderCall {
    /// The tool.
    pub call: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quantity: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub symbol: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exchange: Option<String>,
    pub result: Became,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orderid: Option<String>,
    pub sandbox: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// An argument as text; none for one that is not given or says nothing.
fn said(args: &Map<String, Value>, name: &str) -> Option<String> {
    let text = match args.get(name)? {
        Value::String(text) => text.trim().to_string(),
        Value::Number(number) => number.to_string(),
        _ => return None,
    };
    (!text.is_empty()).then(|| text.chars().take(60).collect())
}

impl OrderCall {
    /// A call about to be made, as one that had no answer.
    pub fn about_to(tool: &str, args: &Map<String, Value>, sandbox: bool) -> OrderCall {
        OrderCall {
            call: tool.to_string(),
            action: said(args, "action").map(|side| side.to_uppercase()),
            quantity: said(args, "quantity"),
            symbol: said(args, "symbol"),
            exchange: said(args, "exchange"),
            result: Became::Unknown,
            orderid: said(args, "order_id").or_else(|| said(args, "orderid")),
            sandbox,
            message: None,
        }
    }

    /// The same with what became of it.
    pub fn came(self, result: Became, orderid: Option<String>, message: Option<&str>) -> OrderCall {
        OrderCall {
            result,
            orderid: orderid.or(self.orderid),
            message: message.map(|text| text.chars().take(MESSAGE_CHARS).collect()),
            ..self
        }
    }

    /// What it asked for, in words.
    fn asked_for(&self) -> String {
        let of = |part: &Option<String>| part.clone().unwrap_or_default();
        let symbol = match &self.exchange {
            Some(exchange) => format!("{} on {}", of(&self.symbol), exchange),
            None => of(&self.symbol),
        };
        let what = [of(&self.action), of(&self.quantity), symbol.clone()];
        let what: Vec<String> = what.into_iter().filter(|part| !part.is_empty()).collect();
        let what = what.join(" ");
        let words = match self.call.as_str() {
            "place_order" => what,
            "place_smart_order" => format!("Smart order {}", what),
            "modify_order" => format!("Change an order to {}", what),
            "cancel_order" => "Cancel an order".into(),
            "cancel_all_orders" => "Cancel every open order".into(),
            "close_position" => format!("Close the position in {}", symbol),
            "close_all_positions" => "Close every position".into(),
            other => other.to_string(),
        };
        words.trim().to_string()
    }

    /// The call in one line, for its run's report and its card.
    pub fn line(&self) -> String {
        let order = self.orderid.as_ref().map(|id| format!(", order {}", id));
        let sandbox = self.sandbox.then_some(", in the sandbox");
        let became = match self.result {
            Became::Done => "done",
            Became::Queued => "waiting in the Action Center for you",
            Became::Refused => "not placed",
            Became::Unknown => "no answer came, so it may be at your broker",
        };
        let why = self.message.as_ref().map(|why| format!(". {}", why));
        format!(
            "{}: {}{}{}{}",
            self.asked_for(),
            became,
            order.unwrap_or_default(),
            sandbox.unwrap_or_default(),
            why.unwrap_or_default()
        )
    }

    /// For the page, its line with it.
    pub fn to_json(&self) -> Value {
        let mut call = json!(self);
        call["line"] = json!(self.line());
        call
    }
}

/// Write a call down before it is made; its place among the run's. None when
/// the run has no row any more, or has as many as are kept: it is not written
/// down then, and must not be made.
pub fn begins(tx: &Connection, run: i64, call: &OrderCall) -> Result<Option<usize>> {
    debug_assert!(MUTATING_TOOLS.contains(&call.call.as_str()));
    let Some(mut all) = row(tx, run)? else {
        return Ok(None);
    };
    if all.len() >= KEPT {
        return Ok(None);
    }
    all.push(call.clone());
    write(tx, run, &all)?;
    Ok(Some(all.len() - 1))
}

/// Write down what became of the call at `place`.
pub fn ended(tx: &Connection, run: i64, place: usize, call: &OrderCall) -> Result<()> {
    let mut all = row(tx, run)?.unwrap_or_default();
    if let Some(there) = all.get_mut(place) {
        *there = call.clone();
        write(tx, run, &all)?;
    }
    Ok(())
}

/// The calls of a run, in the order they were made.
pub fn of(conn: &Connection, run: i64) -> Result<Vec<OrderCall>> {
    Ok(row(conn, run)?.unwrap_or_default())
}

/// The calls a run's row has; none when it has no row.
fn row(conn: &Connection, run: i64) -> Result<Option<Vec<OrderCall>>> {
    let sql = "SELECT orders FROM ag_routine_run WHERE id = ?1";
    let found: Option<Option<Vec<OrderCall>>> =
        conn.query_row(sql, [run], |r| read_json(r, 0)).optional()?;
    Ok(found.map(Option::unwrap_or_default))
}

fn write(tx: &Connection, run: i64, all: &[OrderCall]) -> Result<()> {
    tx.execute(
        "UPDATE ag_routine_run SET orders = ?2 WHERE id = ?1",
        params![run, json!(all).to_string()],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(tool: &str, args: Value) -> OrderCall {
        OrderCall::about_to(tool, args.as_object().unwrap(), false)
    }

    #[test]
    fn a_call_says_what_was_asked_and_what_became_of_it() {
        let buy = call(
            "place_order",
            json!({"action": "buy", "quantity": 10, "symbol": "SBIN", "exchange": "NSE"}),
        );
        assert_eq!(
            buy.line(),
            "BUY 10 SBIN on NSE: no answer came, so it may be at your broker"
        );
        let done = buy.clone().came(Became::Done, Some("24".into()), None);
        assert_eq!(done.line(), "BUY 10 SBIN on NSE: done, order 24");
        let refused = buy.came(Became::Refused, None, Some("The kill switch is on."));
        assert_eq!(
            refused.line(),
            "BUY 10 SBIN on NSE: not placed. The kill switch is on."
        );
        let close = json!({"symbol": "SBIN", "exchange": "NSE", "product": "MIS"});
        let close = OrderCall::about_to("close_position", close.as_object().unwrap(), true);
        assert_eq!(
            close.came(Became::Done, None, None).line(),
            "Close the position in SBIN on NSE: done, in the sandbox"
        );
        let cancel = call("cancel_order", json!({"order_id": "77"}));
        assert_eq!(
            cancel.came(Became::Done, None, None).line(),
            "Cancel an order: done, order 77"
        );
        for tool in MUTATING_TOOLS {
            let line = call(tool, json!({"symbol": "SBIN"})).line();
            assert!(!line.contains('_'), "{}", line);
        }
    }

    #[test]
    fn it_is_kept_in_the_webs_words() {
        let args = json!({"action": "SELL", "quantity": "5", "symbol": "INFY", "exchange": "BSE"});
        let queued = call("place_order", args).came(Became::Queued, None, None);
        let kept = json!(queued);
        assert_eq!(
            kept,
            json!({"call": "place_order", "action": "SELL", "quantity": "5", "symbol": "INFY",
                   "exchange": "BSE", "result": "queued for approval", "sandbox": false})
        );
        assert_eq!(serde_json::from_value::<OrderCall>(kept).unwrap(), queued);
    }
}
