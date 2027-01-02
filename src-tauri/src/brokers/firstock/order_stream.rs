//! Firstock order updates (web `streaming/firstock_order_adapter.py`,
//! openalgo#3009), on a V2 socket of their own beside the market-data one.
//!
//! The address signs in ([`streaming::address`]) and Firstock then sends
//! every order update by itself: no login frame, no subscribe frame. An order
//! frame is told by its `norenordno`; positions (`brkname`) and ticks come on
//! the same kind of socket and are no order.
//!
//! Firstock's field list names no fill quantity, average price or trigger
//! price. They are read under their Noren names, and a completed order whose
//! update has no price takes its fill from the order book
//! ([`complete_order_update`]).

use super::mapping::number;
use super::streaming::{self, sign_in_answer};
use super::{orders, session, FirstockBroker};
use crate::brokers::common::streaming::{
    ping, BrokerFeed, FeedEvent, FeedSubscription, Message, OrderUpdate, WsRequest,
    WEB_ORDER_PING_INTERVAL,
};
use crate::brokers::common::symbols::SymbolResolver;
use crate::brokers::families::noren::mapping::{
    book_pricetype, book_product, oa_symbol, side, text,
};
use crate::brokers::types::AuthToken;
use crate::error::Result;
use serde_json::Value;
use std::time::Duration;

/// Firstock's status in the words of an order update. A stop order waiting
/// for its trigger is "trigger pending" here and `trigger_pending` in the
/// order book, as on the web.
fn status(raw: &str) -> String {
    let status = raw.trim().to_ascii_lowercase().replace('_', " ");
    match status.as_str() {
        "order ack" | "order pending" | "pending" | "amo open" | "amo modified" => "open",
        "canceled" | "amo canceled" | "amo cancelled" => "cancelled",
        other => other,
    }
    .to_string()
}

/// The quantities and the average price of an order under these names, where
/// it has them.
fn set_fill(u: &mut OrderUpdate, order: &Value, [quantity, filled, average]: [&str; 3]) {
    let quantity = number(order, quantity).map(|n| n as i64);
    let filled = number(order, filled).map(|n| n as i64);
    if let Some(quantity) = quantity {
        u.quantity = quantity;
    }
    if let Some(filled) = filled {
        u.filled_quantity = filled;
    }
    if let (Some(quantity), Some(filled)) = (quantity, filled) {
        u.pending_quantity = (quantity - filled).max(0);
    }
    if let Some(average) = number(order, average) {
        u.average_price = average;
    }
}

fn order_update(order: &Value, symbols: &SymbolResolver) -> OrderUpdate {
    let exchange = text(order, "exch");
    let product = [text(order, "pcode"), text(order, "prd")]
        .into_iter()
        .find(|p| !p.is_empty())
        .unwrap_or_default();
    let price_type = text(order, "prctyp").to_ascii_uppercase().replace('_', "-");
    let mut u = OrderUpdate {
        orderid: text(order, "norenordno"),
        symbol: oa_symbol(
            symbols,
            &exchange,
            &text(order, "token"),
            &text(order, "tsym"),
        ),
        action: side(&text(order, "trantype")),
        price: number(order, "prc").unwrap_or_default(),
        trigger_price: number(order, "trgprc").unwrap_or_default(),
        pricetype: book_pricetype(price_type.trim()),
        product: book_product(&exchange, &product),
        order_status: status(&text(order, "status")),
        exchange,
        ..Default::default()
    };
    set_fill(&mut u, order, ["qty", "fillshares", "avgprc"]);
    if u.order_status == "rejected" {
        u.rejection_reason = text(order, "rejreason").trim().to_string();
    }
    u
}

/// A completed order whose update came without a price, with its fill from
/// the order book: at its own price, 0 for a market order, a strategy's book
/// would be wrong.
pub(super) async fn complete_order_update(
    b: &FirstockBroker,
    auth: &AuthToken,
    mut u: OrderUpdate,
) -> OrderUpdate {
    if u.order_status != "complete" || u.average_price != 0.0 {
        return u;
    }
    let book = async { orders::book(b, &session(auth)?, "/orderBook").await };
    let rows = book.await.unwrap_or_else(|e| {
        tracing::warn!("The Firstock order book could not be read: {}", e.code());
        Vec::new()
    });
    let filled = |o: &&Value| {
        text(o, "orderNumber") == u.orderid && number(o, "averagePrice").is_some_and(|p| p != 0.0)
    };
    match rows.iter().find(filled) {
        Some(order) => set_fill(&mut u, order, ["quantity", "fillShares", "averagePrice"]),
        None => tracing::warn!("Firstock gave no fill price for order {}", u.orderid),
    }
    u
}

pub(super) struct FirstockOrderFeed {
    url: String,
    symbols: SymbolResolver,
}

impl FirstockOrderFeed {
    pub fn new(b: &FirstockBroker, auth: &AuthToken) -> Result<Self> {
        let s = session(auth)?;
        Ok(Self {
            url: streaming::address(&b.ws_url, &s.uid, &s.jkey),
            symbols: b.symbols.clone(),
        })
    }

    fn read(&self, frame: &[u8]) -> Option<FeedEvent> {
        let frame: Value = serde_json::from_slice(frame).ok()?;
        let fields = frame.as_object()?;
        if fields.contains_key("norenordno") {
            let update = order_update(&frame, &self.symbols);
            return Some(FeedEvent::OrderUpdate(update));
        }
        sign_in_answer(fields, "order update")
    }
}

impl BrokerFeed for FirstockOrderFeed {
    fn broker(&self) -> &'static str {
        "firstock"
    }

    fn ws_request(&self) -> Result<WsRequest> {
        streaming::request(&self.url)
    }

    fn is_auth_failure(&self, http_status: Option<u16>) -> bool {
        streaming::login_refused(http_status)
    }

    fn awaits_auth_ack(&self) -> bool {
        true
    }

    fn subscribe_frames(&mut self, _subs: &[FeedSubscription]) -> Vec<Message> {
        Vec::new()
    }

    fn unsubscribe_frames(&mut self, _subs: &[FeedSubscription]) -> Vec<Message> {
        Vec::new()
    }

    fn parse(&mut self, msg: &Message) -> Vec<FeedEvent> {
        let event = match msg {
            Message::Text(t) => self.read(t.as_bytes()),
            Message::Binary(b) => self.read(b),
            Message::Pong(_) => Some(FeedEvent::Heartbeat),
            _ => None,
        };
        event.into_iter().collect()
    }

    fn heartbeat(&self) -> Option<(Duration, Message)> {
        Some((WEB_ORDER_PING_INTERVAL, ping()))
    }
}

#[cfg(test)]
mod tests;
