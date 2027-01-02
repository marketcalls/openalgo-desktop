//! What a watched order looks like, from its update or from the order book,
//! and the words for how it ended (the web's `order_watches.OrderState`).

use super::level::price_text;
use crate::agent::check_backs::times::one_line;
use crate::agent::redact::redact_secrets;
use crate::agent::reordering;
use crate::events::OrderUpdate;
use crate::quantity::Quantity;
use serde_json::Value;

const SYMBOL_CHARS: usize = 60;
const EXCHANGE_CHARS: usize = 20;
const ACTION_CHARS: usize = 8;
const REASON_CHARS: usize = 120;
const HEAD_CHARS: usize = 220;

/// One order as it stands.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OrderState {
    pub status: String,
    pub symbol: String,
    pub exchange: String,
    action: String,
    quantity: Quantity,
    filled: Quantity,
    average_price: f64,
    /// The broker's own words for a rejection.
    reason: String,
}

/// A broker's text on one line, with nothing in it that cannot be seen and
/// no key, at most `limit` characters.
pub(in crate::agent) fn clean(text: &str, limit: usize) -> String {
    let text = redact_secrets(&one_line(&reordering::look(text)));
    text.chars().take(limit).collect()
}

/// A status in OpenAlgo's spelling.
fn status_of(text: &str) -> String {
    let status = one_line(&text.replace('_', " ")).to_lowercase();
    match status.as_str() {
        "canceled" => "cancelled".into(),
        "completed" | "filled" => "complete".into(),
        _ => status,
    }
}

impl OrderState {
    /// The same order, with the symbol as the order book had it when the watch
    /// was set: an update may leave it out.
    pub fn of(self, symbol: &str, exchange: &str) -> OrderState {
        OrderState {
            symbol: symbol.to_string(),
            exchange: exchange.to_string(),
            ..self
        }
    }

    pub fn of_update(update: &OrderUpdate) -> OrderState {
        OrderState {
            status: status_of(&update.order_status),
            symbol: clean(&update.symbol, SYMBOL_CHARS),
            exchange: clean(&update.exchange, EXCHANGE_CHARS),
            action: clean(&update.action, ACTION_CHARS).to_uppercase(),
            quantity: update.quantity,
            filled: update.filled_quantity,
            average_price: update.average_price,
            reason: clean(&update.rejection_reason, REASON_CHARS),
        }
    }

    /// Of a row of the order book, or of the answer to an order's status.
    pub fn of_row(row: &Value) -> OrderState {
        let text = |name: &str, limit| clean(row[name].as_str().unwrap_or_default(), limit);
        let size = |name: &str| Quantity::read(&row[name]);
        let status = status_of(row["order_status"].as_str().unwrap_or_default());
        let quantity = size("quantity").unwrap_or_default();
        let whole = if status == "complete" {
            quantity
        } else {
            Quantity::ZERO
        };
        OrderState {
            symbol: text("symbol", SYMBOL_CHARS),
            exchange: text("exchange", EXCHANGE_CHARS),
            action: text("action", ACTION_CHARS).to_uppercase(),
            quantity,
            filled: size("filled_quantity").unwrap_or(whole),
            average_price: row["average_price"].as_f64().unwrap_or_default(),
            reason: String::new(),
            status,
        }
    }

    /// What is known of it beside its number, for a text that lists it.
    pub fn facts(&self) -> Vec<(&'static str, String)> {
        let price = self.price().map(price_text).unwrap_or_default();
        vec![
            ("symbol", self.symbol.clone()),
            ("exchange", self.exchange.clone()),
            ("action", self.action.clone()),
            ("quantity", self.quantity.to_string()),
            ("filled", self.filled.to_string()),
            ("average price", price),
            ("reason", self.reason.clone()),
        ]
    }

    /// `BUY 50 NIFTY24DECFUT`.
    pub fn order(&self) -> String {
        format!("{} {} {}", self.action, self.quantity, self.symbol)
    }

    pub fn has_ended(&self) -> bool {
        matches!(self.status.as_str(), "complete" | "rejected" | "cancelled")
    }

    /// What it traded at, where that is known.
    pub fn price(&self) -> Option<f64> {
        (self.average_price.is_finite() && self.average_price > 0.0).then_some(self.average_price)
    }

    /// Whether [`Self::outcome`] says something in the broker's own words.
    pub fn quotes_the_broker(&self) -> bool {
        self.status == "rejected" && !self.reason.is_empty()
    }

    /// `2504 (BUY 50 NIFTY24DECFUT, NFO)`, with what is known of it.
    pub fn named(&self, orderid: &str) -> String {
        let quantity = if self.quantity == 0 {
            String::new()
        } else {
            self.quantity.to_string()
        };
        let parts = [&self.action, &quantity, &self.symbol];
        let order: Vec<&str> = parts
            .into_iter()
            .map(String::as_str)
            .filter(|part| !part.is_empty())
            .collect();
        let known: Vec<String> = [order.join(" "), self.exchange.clone()]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect();
        if known.is_empty() {
            orderid.to_string()
        } else {
            format!("{} ({})", orderid, known.join(", "))
        }
    }

    /// `complete: 50 filled at 24,398.50`, `rejected: <reason>`, `cancelled`.
    pub fn outcome(&self) -> String {
        match (self.status.as_str(), self.price()) {
            ("complete", Some(price)) => {
                let filled = if self.filled == 0 {
                    self.quantity
                } else {
                    self.filled
                };
                let count = if filled == 0 {
                    "filled".to_string()
                } else {
                    format!("{} filled", filled)
                };
                format!("complete: {} at {}", count, price_text(price))
            }
            ("rejected", _) if !self.reason.is_empty() => format!("rejected: {}", self.reason),
            ("cancelled", _) if self.filled > 0 => format!(
                "cancelled, {} of {} filled first",
                self.filled, self.quantity
            ),
            (status, _) => status.to_string(),
        }
    }

    /// What a watch on it saw.
    pub fn ended_words(&self, orderid: &str) -> String {
        let said = format!("Order {} is {}", self.named(orderid), self.outcome());
        let head: String = said.chars().take(HEAD_CHARS).collect();
        format!("{}. You watched it for", head.trim_end())
    }
}
