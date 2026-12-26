//! The page's entry, with the stop already on the leg looked after
//! (`monitor::leftover`): an entry an old stop would exit at once goes only
//! once that stop is removed. The order itself is `orders`.

use super::{current_mode, err, orders, text};
use crate::scalping::monitor::InTheWay;
use crate::scalping::store::{MODE_ANALYZE, MODE_LIVE};
use crate::services::core::Reply;
use crate::state::AppState;
use serde_json::{Map, Value};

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
    let mode = match asked_mode(ctx, body) {
        Ok(mode) => mode,
        Err(r) => return r,
    };
    // The leg as `orders` reads it.
    let (symbol, exchange) = (text(body, "symbol"), text(body, "exchange").to_uppercase());
    let product = match text(body, "product").to_uppercase() {
        none if none.is_empty() => "MIS".to_string(),
        named => named,
    };
    let (mode, symbol, exchange, product) = (&*mode, &*symbol, &*exchange, &*product);
    let monitor = &ctx.scalping.monitor;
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
