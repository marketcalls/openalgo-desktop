//! The page's entries and closes, with the stop already on the leg looked
//! after (`monitor::leftover`): an entry an old stop would exit at once
//! goes only once that stop is removed, and the stop of a position the page
//! closed goes once the position book shows it flat. The orders themselves
//! are `orders`.

use super::{current_mode, err, orders, text};
use crate::scalping::monitor::InTheWay;
use crate::scalping::store::{MODE_ANALYZE, MODE_LIVE};
use crate::services::core::Reply;
use crate::state::AppState;
use serde_json::{Map, Value};
use std::sync::Arc;

/// The leg a request names, as `orders` reads it.
struct Asked {
    mode: String,
    symbol: String,
    exchange: String,
    product: String,
}

impl Asked {
    fn read(ctx: &AppState, body: &Map<String, Value>, product: &str) -> Result<Self, Reply> {
        let named = text(body, "product").to_uppercase();
        Ok(Self {
            mode: asked_mode(ctx, body)?,
            symbol: text(body, "symbol"),
            exchange: text(body, "exchange").to_uppercase(),
            product: if named.is_empty() {
                product.to_string()
            } else {
                named
            },
        })
    }
}

/// The side a request is for: the one it names, else the one in use now.
fn asked_mode(ctx: &AppState, body: &Map<String, Value>) -> Result<String, Reply> {
    let named = text(body, "mode").to_lowercase();
    if [MODE_LIVE, MODE_ANALYZE].contains(&named.as_str()) {
        return Ok(named);
    }
    current_mode(ctx).map(str::to_string)
}

/// `POST /scalping/api/order`.
pub async fn place(ctx: &AppState, body: &Map<String, Value>) -> Reply {
    let leg = match Asked::read(ctx, body, "MIS") {
        Ok(leg) => leg,
        Err(r) => return r,
    };
    let monitor = &ctx.scalping.monitor;
    let (mode, symbol, exchange, product) = (&leg.mode, &leg.symbol, &leg.exchange, &leg.product);
    match monitor.make_way(mode, symbol, exchange, product).await {
        Ok(()) => {}
        Err(InTheWay::Unproven(why)) => return err(409, why),
        Err(InTheWay::NotRemoved(why)) => return err(503, why),
    }
    // Before the order goes, and again once it is answered: the book may
    // show the leg flat for a while after either.
    monitor.note_entry(mode, symbol, exchange, product);
    let r = orders::place(ctx, body).await;
    monitor.note_entry(mode, symbol, exchange, product);
    r
}

/// `POST /scalping/api/close_leg`.
pub async fn close_leg(ctx: &AppState, body: &Map<String, Value>) -> Reply {
    let leg = match Asked::read(ctx, body, "NRML") {
        Ok(leg) => leg,
        Err(r) => return r,
    };
    let r = orders::close_leg(ctx, body).await;
    let refused = r.body.get("status").and_then(Value::as_str) == Some("error");
    if r.is_success() && !refused {
        ctx.scalping.monitor.follow_close(&leg.mode, |sl| {
            sl.symbol == leg.symbol && sl.exchange == leg.exchange && sl.product == leg.product
        });
    }
    r
}

/// `POST /scalping/api/close_all`.
pub async fn close_all(ctx: &Arc<AppState>) -> Reply {
    let mode = match current_mode(ctx) {
        Ok(m) => m,
        Err(r) => return r,
    };
    let r = orders::close_all(ctx).await;
    let results = r.body.get("results").and_then(Value::as_array);
    let closed: Vec<&str> = results
        .into_iter()
        .flatten()
        .filter(|one| one.get("status").and_then(Value::as_str) == Some("success"))
        .filter_map(|one| one.get("symbol").and_then(Value::as_str))
        .collect();
    let monitor = &ctx.scalping.monitor;
    monitor.follow_close(mode, |sl| closed.contains(&sl.symbol.as_str()));
    r
}
