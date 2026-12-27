//! What feeds the strategy book: the order events on the bus (web
//! `subscribers/strategy_book_subscriber.py`).

use super::StrategyBook;
use crate::error::Result;
use crate::events::{Event, Lane, Subscriber, Topic};
use serde_json::Value;
use std::sync::Arc;

const FILLABLE: &[&str] = &["complete", "filled", "partially filled", "partial"];

/// The bus subscriber (critical lane: a tag or fill it never saw is a wrong
/// position).
struct StrategyBookSubscriber {
    book: Arc<StrategyBook>,
}

impl StrategyBookSubscriber {
    fn new(book: Arc<StrategyBook>) -> Self {
        Self { book }
    }

    fn user_id(meta_request: &Value) -> String {
        meta_request
            .get("user_id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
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
            } => {
                let strategy = strategy.trim();
                if orderid.is_empty() || strategy.is_empty() {
                    return Ok(());
                }
                self.book.record_order_tag(
                    orderid,
                    &Self::user_id(&meta.request_data),
                    strategy,
                    symbol,
                    exchange,
                    product,
                )?;
            }
            Event::OrderUpdate(u) => {
                let status = u.order_status.trim().to_ascii_lowercase().replace('_', " ");
                if !FILLABLE.contains(&status.as_str()) {
                    return Ok(());
                }
                let filled = if u.filled_quantity != 0 {
                    u.filled_quantity
                } else {
                    u.quantity
                };
                if filled == 0 {
                    return Ok(());
                }
                let price = if u.average_price != 0.0 {
                    u.average_price
                } else {
                    u.price
                };
                self.book
                    .apply_fill(&u.orderid, filled as f64, price, &u.action)?;
            }
            Event::BasketCompleted { meta, strategy, .. } => {
                self.tag_batch(meta, strategy.as_deref().unwrap_or(""), None)?
            }
            Event::MultiOrderCompleted { meta, strategy, .. } => {
                self.tag_batch(meta, strategy.as_deref().unwrap_or(""), None)?
            }
            Event::SplitCompleted {
                meta,
                symbol,
                exchange,
                product,
                ..
            } => {
                let strategy = meta.request_data["strategy"]
                    .as_str()
                    .unwrap_or("")
                    .to_string();
                self.tag_batch(
                    meta,
                    &strategy,
                    Some((symbol.clone(), exchange.clone(), product.clone())),
                )?
            }
            Event::OptionsCompleted {
                meta,
                symbol,
                exchange,
                product,
                ..
            } => {
                let strategy = meta.request_data["strategy"]
                    .as_str()
                    .unwrap_or("")
                    .to_string();
                self.tag_batch(
                    meta,
                    &strategy,
                    Some((
                        Some(symbol.clone()),
                        Some(exchange.clone()),
                        product.clone(),
                    )),
                )?
            }
            _ => {}
        }
        Ok(())
    }

    /// Tag the child orders of a batch from its results list.
    fn tag_batch(
        &self,
        meta: &crate::events::OrderMeta,
        strategy: &str,
        defaults: Option<(Option<String>, Option<String>, Option<String>)>,
    ) -> Result<()> {
        let strategy = strategy.trim();
        if strategy.is_empty() {
            return Ok(());
        }
        let user = Self::user_id(&meta.request_data);
        let (ds, de, dp) = defaults.unwrap_or((None, None, None));
        let default_product = dp
            .or_else(|| meta.request_data["product"].as_str().map(str::to_string))
            .unwrap_or_default();
        let results = meta.response_data["results"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        for leg in results {
            let pick = |k: &str, d: &Option<String>| {
                leg[k]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .or_else(|| d.clone())
                    .unwrap_or_default()
            };
            let symbol = pick("symbol", &ds);
            let exchange = pick("exchange", &de);
            let product = pick("product", &Some(default_product.clone()));
            if let Some(children) = leg["split_results"].as_array().filter(|c| !c.is_empty()) {
                for child in children {
                    let id = child["orderid"]
                        .as_str()
                        .or(child["order_id"].as_str())
                        .unwrap_or("");
                    if !id.is_empty() {
                        self.book
                            .record_order_tag(id, &user, strategy, &symbol, &exchange, &product)?;
                    }
                }
                continue;
            }
            let id = leg["orderid"]
                .as_str()
                .or(leg["order_id"].as_str())
                .unwrap_or("");
            if id.is_empty() {
                continue;
            }
            if symbol.is_empty() || exchange.is_empty() || product.is_empty() {
                tracing::warn!(
                    "Strategy book: skipping batch leg {} for {}: incomplete identity",
                    id,
                    strategy
                );
                continue;
            }
            self.book
                .record_order_tag(id, &user, strategy, &symbol, &exchange, &product)?;
        }
        Ok(())
    }
}

#[async_trait::async_trait]
impl Subscriber for StrategyBookSubscriber {
    fn name(&self) -> &'static str {
        "StrategyBook"
    }

    fn topics(&self) -> Vec<Topic> {
        vec![
            Topic::OrderPlaced,
            Topic::OrderUpdate,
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
