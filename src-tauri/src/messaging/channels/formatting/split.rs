//! What an alert says of a split order when not every one of its orders went
//! out (web `order_title` and `split_outcome` in
//! `services/alerts/formatting.py`), for this formatter and Telegram's own.
//!
//! An order whose answer was lost, or not clear, may have been placed. The
//! event marks it (`batch_order_service`), and an alert never calls it
//! rejected: the trader would place it again.

use crate::messaging::format::{get_str, truthy};
use crate::services::batch_order_service::{SPLIT_HELD, UNCLEAR};
use serde_json::Value;

/// The title while the broker's answer to one of the orders is not clear.
pub const NEEDS_YOU: &str = "Split Order Needs You";

fn count(response: &Value, which: impl Fn(&Value) -> bool) -> usize {
    rows(response).iter().filter(|r| which(r)).count()
}

fn rows(response: &Value) -> &[Value] {
    let rows = response.get("results").and_then(Value::as_array);
    rows.map_or(&[], Vec::as_slice)
}

/// Whether the broker gave no clear answer for an order of `response`.
pub fn is_unclear(response: &Value) -> bool {
    unclear(response) > 0
}

fn unclear(response: &Value) -> usize {
    count(response, |r| truthy(r.get(UNCLEAR)))
}

/// What became of the orders, or nothing when every one was placed.
pub fn outcome(response: &Value) -> Vec<String> {
    let unclear = unclear(response);
    if unclear > 0 {
        let mut lines = vec![
            format!("No clear answer from the broker: {}", unclear),
            "They may have been placed. Check the order book.".into(),
        ];
        // The web sends the rest all the same; here they were held back
        // and are certain not to be at the broker.
        let held = count(response, |r| {
            r.get("message").and_then(Value::as_str) == Some(SPLIT_HELD)
        });
        if held > 0 {
            lines.push(format!("Not sent: {}", held));
        }
        return lines;
    }
    let rows = rows(response);
    let failed: Vec<&Value> = rows.iter().filter(|r| !super::is_success(r)).collect();
    match failed.first() {
        None => Vec::new(),
        Some(_) if failed.len() == rows.len() => vec!["All orders rejected".into()],
        Some(first) => {
            let mut lines = vec!["Partial fill".to_string()];
            if truthy(first.get("message")) {
                lines.push(format!("Reason: {}", get_str(first, "message", "")));
            }
            lines
        }
    }
}
