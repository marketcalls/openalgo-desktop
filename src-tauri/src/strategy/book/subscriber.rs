//! What feeds the strategy book: the order events on the bus (web
//! `subscribers/strategy_book_subscriber.py`).
//!
//! Both live and sandbox orders publish these events, and each says which it
//! is, so the book keeps the two apart.

use super::super::dispatch::RunMode;
use super::{BookClose, BookFill, BookOrder, StrategyBook, NO_STRATEGY};
use crate::error::Result;
use crate::events::{Event, Lane, Mode, OrderMeta, OrderUpdate, Subscriber, Topic};
use serde_json::Value;
use std::sync::Arc;

#[cfg(test)]
mod tests;

/// Statuses that can carry filled quantity worth booking. "open" and
/// "trigger pending" are skipped: nothing has traded yet.
const FILLABLE: &[&str] = &["complete", "filled", "partially filled", "partial"];
const COMPLETE: &[&str] = &["complete", "filled"];

/// The name a close is remembered under, whichever way it was sent.
const CLOSE: &str = "UI Exit Position";

/// The name on the orders with which the scalping terminal closes a whole
/// position. It sends a large exit in parts, one after another, so which
/// orders they are is known only after the last one: until
/// `position.closing` names them they are no strategy's trade, and their
/// fills wait.
pub const SCALPING_EXIT: &str = "Scalping exit";

/// The book an order event belongs to.
fn book_mode(event_mode: Mode) -> RunMode {
    match event_mode {
        Mode::Live => RunMode::Live,
        Mode::Analyze => RunMode::Sandbox,
    }
}

/// The book an event belongs to that names its mode as text. An unknown one
/// is refused, never taken for Live.
fn named_mode(name: &str) -> Option<RunMode> {
    [Mode::Live, Mode::Analyze]
        .into_iter()
        .find(|mode| mode.as_str() == name)
        .map(book_mode)
}

/// The contract a batch's orders are in unless a result says otherwise.
#[derive(Default)]
struct BatchContract {
    symbol: Option<String>,
    exchange: Option<String>,
    product: Option<String>,
}

/// The bus subscriber (critical lane: a tag or fill it never saw is a wrong
/// position).
struct StrategyBookSubscriber {
    book: Arc<StrategyBook>,
}

impl StrategyBookSubscriber {
    fn new(book: Arc<StrategyBook>) -> Self {
        Self { book }
    }

    fn user_id(meta_request: &Value) -> &str {
        meta_request["user_id"].as_str().unwrap_or("")
    }

    fn handle_sync(&self, event: &Event) -> Result<()> {
        match event {
            Event::OrderPlaced {
                meta,
                strategy,
                symbol,
                exchange,
                product,
                orderid,
                ..
            } if strategy != SCALPING_EXIT => {
                self.book.record_order(&BookOrder {
                    orderid,
                    mode: book_mode(meta.mode),
                    user_id: Self::user_id(&meta.request_data),
                    strategy: named(strategy),
                    symbol,
                    exchange,
                    product,
                })?;
            }
            Event::Gtt {
                meta,
                symbol,
                exchange,
                triggered: Some(order),
                ..
            } => {
                self.book.record_order(&BookOrder {
                    orderid: &order.orderid,
                    mode: book_mode(meta.mode),
                    user_id: Self::user_id(&meta.request_data),
                    strategy: named(&order.strategy),
                    symbol,
                    exchange,
                    product: &order.product,
                })?;
            }
            Event::PositionClosing {
                mode,
                symbol,
                exchange,
                product,
                orders,
            } => {
                self.book.record_close(&BookClose {
                    mode: book_mode(*mode),
                    placed_by: CLOSE,
                    symbol,
                    exchange,
                    product,
                    orders,
                })?;
            }
            Event::OrderUpdate(update) => self.book_fill(update)?,
            Event::SandboxCleared { orders_deleted } => self.book.clear_sandbox(*orders_deleted)?,
            Event::BasketCompleted { meta, strategy, .. }
            | Event::MultiOrderCompleted { meta, strategy, .. } => self.tag_batch(
                meta,
                strategy.as_deref().unwrap_or(""),
                BatchContract::default(),
            )?,
            Event::SplitCompleted {
                meta,
                symbol,
                exchange,
                product,
                ..
            } => {
                let contract = BatchContract {
                    symbol: symbol.clone(),
                    exchange: exchange.clone(),
                    product: product.clone(),
                };
                self.tag_batch(meta, strategy_of(meta), contract)?
            }
            Event::OptionsCompleted {
                meta,
                symbol,
                exchange,
                product,
                ..
            } => {
                let contract = BatchContract {
                    symbol: Some(symbol.clone()),
                    exchange: Some(exchange.clone()),
                    product: product.clone(),
                };
                self.tag_batch(meta, strategy_of(meta), contract)?
            }
            _ => {}
        }
        Ok(())
    }

    /// Book a fill against its strategy's position.
    fn book_fill(&self, u: &OrderUpdate) -> Result<()> {
        let status = u.order_status.trim().to_ascii_lowercase().replace('_', " ");
        if !FILLABLE.contains(&status.as_str()) {
            return Ok(());
        }
        // Some brokers report a completed order without restating quantity.
        let filled = if u.filled_quantity != 0 {
            u.filled_quantity
        } else {
            u.quantity
        };
        if filled == 0 {
            return Ok(());
        }
        let Some(mode) = named_mode(&u.mode) else {
            tracing::error!(
                "Strategy book: the fill of order {} names no known mode ({:?}) and was not booked",
                u.orderid,
                u.mode
            );
            return Ok(());
        };
        let average_price = if u.average_price != 0.0 {
            u.average_price
        } else {
            u.price
        };
        let booked = self.book.apply_fill(&BookFill {
            orderid: &u.orderid,
            mode,
            filled_quantity: filled as f64,
            average_price,
            action: &u.action,
            completes_order: COMPLETE.contains(&status.as_str())
                && filled >= u.quantity
                && !u.fill_only,
        })?;
        if let Some(b) = booked {
            tracing::debug!(
                "Strategy book: {} {} qty={} avg={} realizedToday={}",
                b.strategy,
                b.symbol,
                b.quantity,
                b.average_price,
                b.today_realized_pnl
            );
        }
        Ok(())
    }

    /// Tag the child orders of a batch from its results list.
    fn tag_batch(&self, meta: &OrderMeta, strategy: &str, defaults: BatchContract) -> Result<()> {
        let strategy = named(strategy);
        let default_product = defaults
            .product
            .or_else(|| meta.request_data["product"].as_str().map(str::to_string));
        let results = meta.response_data["results"].as_array();
        for leg in results.into_iter().flatten() {
            let pick = |key: &str, default: &Option<String>| {
                let own = leg[key].as_str().filter(|text| !text.is_empty());
                own.or(default.as_deref()).unwrap_or("").to_string()
            };
            let symbol = pick("symbol", &defaults.symbol);
            let exchange = pick("exchange", &defaults.exchange);
            let product = pick("product", &default_product);
            let children = leg["split_results"].as_array().filter(|c| !c.is_empty());
            let sent = children.map_or(std::slice::from_ref(leg), Vec::as_slice);
            for order in sent {
                let orderid = order["orderid"]
                    .as_str()
                    .or(order["order_id"].as_str())
                    .unwrap_or("");
                if orderid.is_empty() {
                    continue; // a rejected leg has no id
                }
                if symbol.is_empty() || exchange.is_empty() || product.is_empty() {
                    tracing::warn!(
                        "Strategy book: skipping batch leg {} for {}: incomplete identity",
                        orderid,
                        strategy
                    );
                    continue;
                }
                self.book.record_order(&BookOrder {
                    orderid,
                    // Decided once for the whole batch, before its first order.
                    mode: book_mode(meta.mode),
                    user_id: Self::user_id(&meta.request_data),
                    strategy,
                    symbol: &symbol,
                    exchange: &exchange,
                    product: &product,
                })?;
            }
        }
        Ok(())
    }
}

/// The strategy an order names, or the book's name for one that names none.
fn named(strategy: &str) -> &str {
    match strategy.trim() {
        "" => NO_STRATEGY,
        name => name,
    }
}

fn strategy_of(meta: &OrderMeta) -> &str {
    meta.request_data["strategy"].as_str().unwrap_or("")
}

#[async_trait::async_trait]
impl Subscriber for StrategyBookSubscriber {
    fn name(&self) -> &'static str {
        "StrategyBook"
    }

    fn topics(&self) -> Vec<Topic> {
        vec![
            Topic::OrderPlaced,
            Topic::GttTriggered,
            Topic::OrderUpdate,
            Topic::PositionClosing,
            Topic::SandboxCleared,
            Topic::BasketCompleted,
            Topic::SplitCompleted,
            Topic::OptionsCompleted,
            Topic::MultiOrderCompleted,
        ]
    }

    async fn handle(&self, event: Arc<Event>) {
        if let Err(e) = self.handle_sync(&event) {
            tracing::error!(
                "Strategy book could not handle '{}': {}",
                event.topic().as_str(),
                e
            );
        }
    }
}

/// Register the book subscriber on the critical lane.
pub fn register(bus: &crate::events::EventBus, book: Arc<StrategyBook>) {
    bus.subscribe(Arc::new(StrategyBookSubscriber::new(book)), Lane::Critical);
}
