//! Basket and split orders (web `basket_order_service.py`,
//! `split_order_service.py`).
//!
//! Both answer HTTP 200 with `status: "success"` even when some legs fail;
//! each result carries its own status. Basket legs go BUY first, then SELL
//! (margin benefit), live in batches of ten; split chunks go one after
//! another with the order-rate spacing.
//!
//! A live CRYPTO order trades its exact size here too. The web sends a
//! fractional basket leg as it is, but cuts a split's total to whole units
//! first and so trades 2 when asked for 2.5; here the fraction goes with the
//! last order of the split.

use super::account_service::crypto_size;
use super::core::{
    analyzer_error, analyzer_request, broker_handle, i, meta, order_failed, publish, s,
    safe_request, BrokerHandle, Reply,
};
use super::order_service::{
    crypto_quantity, fractional_refusal_for, place_live, route_to_pending, sandbox_order,
    uncertain_legs, Route,
};
use crate::brokers::common::outcome::PlaceOutcome;
use crate::brokers::types::QuoteKey;
use crate::events::{Event, Mode};
use crate::sandbox::Quote;
use crate::state::AppState;
use rust_decimal::prelude::ToPrimitive;
use rust_decimal::Decimal;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::Duration;

/// Web `MAX_ORDERS` for a split.
pub const MAX_SPLIT_ORDERS: i64 = 100;
/// Live basket legs placed concurrently per batch.
pub const BASKET_BATCH: usize = 10;
/// Pause between live basket batches.
pub const BASKET_BATCH_PAUSE: Duration = Duration::from_secs(1);
/// Pause between live split chunks (1 / ORDER_RATE_LIMIT).
pub const SPLIT_PAUSE: Duration = Duration::from_millis(100);
/// A split chunk not sent because an earlier one has no definite answer.
pub const SPLIT_HELD: &str = "Not sent: an earlier order of this split has no definite answer from the broker and may have been placed. Check the order book before sending the rest.";

/// After which chunk a split holds back the ones it has not sent.
#[derive(Clone, Copy)]
pub(crate) enum HoldAfter {
    /// Any chunk that may be at the broker, whatever the broker said of it:
    /// the exits of the scalping page.
    AnyDoubt,
    /// A chunk whose answer was lost, came with a server error (5xx), or
    /// says nothing about the order. Any other error the broker stated lets
    /// the rest go out, unclear or not, as on the web, which never holds
    /// back (`UncertainOrder::stated_error`): `/api/v1`, and what the app
    /// sends the same way.
    LostAnswer,
}

/// The rows of a split sent chunk by chunk, one row per chunk. A chunk with
/// no definite answer may have been placed, so after it (which ones:
/// [`HoldAfter`]) nothing more is sent until the order book says (LOG-08
/// P1-5). Each held chunk still gets its row.
pub(crate) struct SplitRows {
    chunks: usize,
    after: HoldAfter,
    holding: bool,
    pub(crate) results: Vec<Value>,
    /// The chunks with no definite answer, for `uncertain_legs`.
    pub(crate) uncertain: Vec<String>,
    /// The client tag such a chunk was sent with.
    client_tag: Option<String>,
}

impl SplitRows {
    pub(crate) fn new(chunks: usize, after: HoldAfter) -> Self {
        Self {
            chunks,
            after,
            holding: false,
            results: Vec::with_capacity(chunks),
            uncertain: Vec::new(),
            client_tag: None,
        }
    }

    /// What the split did when a chunk has no definite answer. When that is
    /// one chunk, with the tag it was sent with: whoever keeps the chunk
    /// finds it by that.
    pub(crate) fn placement(&self) -> Option<PlaceOutcome> {
        let mut outcome = uncertain_legs(&self.uncertain)?;
        if let (PlaceOutcome::Uncertain { client_tag, .. }, [_]) =
            (&mut outcome, &self.uncertain[..])
        {
            client_tag.clone_from(&self.client_tag);
        }
        Some(outcome)
    }

    /// Whether chunk `order_num` is held back; if so its row says why.
    pub(crate) fn hold(&mut self, order_num: usize, qty: &Value) -> bool {
        if !self.holding {
            return false;
        }
        self.results
            .push(json!({"order_num": order_num, "quantity": qty,
            "status": "error", "message": SPLIT_HELD}));
        true
    }

    /// The row for a chunk that was sent.
    pub(crate) fn record(&mut self, order_num: usize, qty: &Value, r: &Reply) {
        if let Some(PlaceOutcome::Uncertain {
            client_tag,
            stated_error,
            ..
        }) = &r.placement
        {
            self.uncertain
                .push(format!("order {} of {} ({})", order_num, self.chunks, qty));
            self.client_tag.clone_from(client_tag);
            self.holding |= match self.after {
                HoldAfter::AnyDoubt => true,
                HoldAfter::LostAnswer => !stated_error,
            };
        }
        self.results.push(if r.is_success() {
            json!({"order_num": order_num, "quantity": qty, "status": "success",
                "orderid": r.body.get("orderid").cloned().unwrap_or(Value::Null)})
        } else {
            json!({"order_num": order_num, "quantity": qty, "status": "error",
                "message": r.message()})
        });
    }
}

/// BUY legs first, then SELL, each group in request order.
pub fn buy_then_sell(orders: &[Value]) -> Vec<Value> {
    let side = |o: &Value| s(o, "action").to_ascii_uppercase();
    let mut out: Vec<Value> = orders
        .iter()
        .filter(|o| side(o) == "BUY")
        .cloned()
        .collect();
    out.extend(orders.iter().filter(|o| side(o) == "SELL").cloned());
    out
}

/// Split `total` into chunks of `size`: full chunks, then the remainder.
/// `None` when that is more than [`MAX_SPLIT_ORDERS`] chunks, when `size`
/// is not positive or when `total` is negative. The chunks are counted
/// before any is allocated (PROD-TR-03): a schema-valid 2147483647 in
/// chunks of 1 used to ask for 16 GiB before the limit was checked, and a
/// negative total wrapped into a length of 2^64 - 1.
pub fn split_chunks(total: i64, size: i64) -> Option<Vec<i64>> {
    if size <= 0 || total < 0 {
        return None;
    }
    let (full, rest) = (total / size, total % size);
    let count = full.checked_add(i64::from(rest > 0))?;
    if count > MAX_SPLIT_ORDERS {
        return None;
    }
    let mut chunks = vec![size; usize::try_from(full).ok()?];
    if rest > 0 {
        chunks.push(rest);
    }
    Some(chunks)
}

/// The total and the orders of a split, as the replies and the orders carry
/// them. `None` when [`split_chunks`] refuses it.
fn split_sizes(req: &Value, size: i64) -> Option<(Value, Vec<Value>)> {
    let total = i(req, "quantity");
    let fraction = crypto_quantity(req)
        .ok()
        .map(|q| (q.as_decimal(), q.as_decimal().fract()))
        .filter(|(_, fraction)| !fraction.is_zero());
    let Some((total, fraction)) = fraction else {
        return Some((json!(total), values(&split_chunks(total, size)?)));
    };
    let mut whole = split_chunks(total.trunc().to_i64()?, size)?;
    // The fraction joins the remainder, or is one more order after full ones.
    let rest = match whole.last() {
        Some(last) if *last < size => whole.pop().unwrap_or(0),
        _ => 0,
    };
    let mut sizes = values(&whole);
    sizes.push(crypto_size(Decimal::from(rest) + fraction));
    let within = i64::try_from(sizes.len()).is_ok_and(|n| n <= MAX_SPLIT_ORDERS);
    within.then(|| (crypto_size(total), sizes))
}

fn values(chunks: &[i64]) -> Vec<Value> {
    chunks.iter().map(|c| json!(c)).collect()
}

/// The web's answer to a split of more than [`MAX_SPLIT_ORDERS`] orders.
pub(crate) fn too_many_orders() -> String {
    format!(
        "Total number of orders would exceed maximum limit of {}",
        MAX_SPLIT_ORDERS
    )
}

/// Quotes for many instruments in one broker call, for pricing sandbox
/// legs (web: one multiquotes call per basket).
async fn prefetch(ctx: &AppState, keys: &[(String, String)]) -> HashMap<(String, String), Quote> {
    let mut out = HashMap::new();
    let Ok(h) = broker_handle(ctx) else {
        return out;
    };
    let qk: Vec<QuoteKey> = keys
        .iter()
        .filter(|(sym, ex)| ctx.symbols.by_symbol(ex, sym).is_some())
        .map(|(sym, ex)| QuoteKey::new(ex.clone(), sym.clone()))
        .collect();
    if qk.is_empty() {
        return out;
    }
    if let Ok(rows) = h.broker.get_multiquotes(&h.auth, &qk).await {
        // Stamped on receipt: a leg placed after the quote has aged past the
        // sandbox's limit rests for a newer price instead of filling at it.
        let received = std::time::Instant::now();
        for r in rows {
            if let Some(q) = r.data.filter(|q| q.ltp > 0.0) {
                out.insert(
                    (r.symbol, r.exchange),
                    Quote::from_f64(q.ltp, q.bid, q.ask, q.high, q.low).received(received),
                );
            }
        }
    }
    out
}

async fn sandbox_place(
    ctx: &AppState,
    leg: &Value,
    quote: Option<Quote>,
) -> Result<String, String> {
    if let Some(refused) = fractional_refusal_for(leg, true) {
        return Err(refused.message());
    }
    let r = match quote {
        Some(q) => {
            ctx.sandbox
                .place_order_with_quote(sandbox_order(leg), q)
                .await
        }
        None => ctx.sandbox.place_order(sandbox_order(leg)).await,
    };
    r.map(|p| p.orderid).map_err(|e| e.message)
}

/// `basketorder`.
pub async fn basket_order(ctx: &AppState, req: &Value, route: Route) -> Reply {
    if let Some(r) = route_to_pending(ctx, "basketorder", req, route) {
        return r;
    }
    let strategy = s(req, "strategy");
    let orders = req
        .get("orders")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let total = orders.len();
    let sorted: Vec<Value> = buy_then_sell(&orders)
        .into_iter()
        .map(|mut o| {
            if let Some(m) = o.as_object_mut() {
                m.insert("strategy".into(), json!(strategy));
            }
            o
        })
        .collect();
    let analyze = match route.analyze(ctx) {
        Ok(a) => a,
        Err(r) => return r,
    };
    if analyze {
        let keys: Vec<(String, String)> = sorted
            .iter()
            .map(|o| (s(o, "symbol"), s(o, "exchange")))
            .collect();
        let quotes = prefetch(ctx, &keys).await;
        let mut results = Vec::with_capacity(sorted.len());
        for (n, leg) in sorted.iter().enumerate() {
            let key = (s(leg, "symbol"), s(leg, "exchange"));
            match sandbox_place(ctx, leg, quotes.get(&key).copied()).await {
                Ok(id) => results.push(json!({
                    "symbol": key.0, "exchange": key.1, "product": s(leg, "product"),
                    "status": "success", "orderid": id,
                    "batch_order": true, "is_last_order": n + 1 == total,
                })),
                Err(m) => results.push(json!({"symbol": key.0, "status": "error", "message": m})),
            }
        }
        let reply = Reply::ok(json!({"mode": "analyze", "status": "success", "results": results}));
        publish(
            ctx,
            basket_event(
                Mode::Analyze,
                analyzer_request(req, "basketorder"),
                &reply,
                &strategy,
                total,
            ),
        );
        return reply;
    }
    let h = match broker_handle(ctx) {
        Ok(h) => h,
        Err(r) => return r,
    };
    let mut results = Vec::with_capacity(sorted.len());
    let mut uncertain = Vec::new();
    for (b, batch) in sorted.chunks(BASKET_BATCH).enumerate() {
        if b > 0 {
            tokio::time::sleep(BASKET_BATCH_PAUSE).await;
        }
        let placed =
            futures_util::future::join_all(batch.iter().map(|leg| live_leg(&h, ctx, leg))).await;
        for (result, unknown) in placed {
            results.push(result);
            uncertain.extend(unknown);
        }
    }
    let mut reply = Reply::ok(json!({"status": "success", "results": results}));
    // Legs with no definite answer travel beside the web's shape (P1-5).
    reply.placement = uncertain_legs(&uncertain);
    let n = reply.body["results"].as_array().map(Vec::len).unwrap_or(0);
    publish(
        ctx,
        basket_event(Mode::Live, safe_request(req), &reply, &strategy, n),
    );
    reply
}

/// One live basket leg: its result row, and its label when the broker gave
/// no definite answer (it may have been placed).
async fn live_leg(h: &BrokerHandle, ctx: &AppState, leg: &Value) -> (Value, Option<String>) {
    let r = match fractional_refusal_for(leg, false) {
        Some(r) => r,
        None => place_live(h, ctx, leg).await,
    };
    let unknown = r
        .placement
        .as_ref()
        .is_some_and(|p| p.is_uncertain())
        .then(|| {
            format!(
                "{} {} ({})",
                s(leg, "action"),
                s(leg, "symbol"),
                s(leg, "exchange")
            )
        });
    let row = if r.is_success() {
        json!({
            "symbol": s(leg, "symbol"), "exchange": s(leg, "exchange"),
            "product": s(leg, "product"), "status": "success",
            "orderid": r.body.get("orderid").cloned().unwrap_or(Value::Null),
        })
    } else {
        json!({"symbol": s(leg, "symbol"), "status": "error", "message": r.message()})
    };
    (row, unknown)
}

fn successes(reply: &Reply) -> i64 {
    reply.body["results"]
        .as_array()
        .map(|a| a.iter().filter(|r| r["status"] == "success").count() as i64)
        .unwrap_or(0)
}

fn basket_event(mode: Mode, request: Value, reply: &Reply, strategy: &str, total: usize) -> Event {
    Event::BasketCompleted {
        meta: meta(mode, "basketorder", request, &reply.body),
        strategy: Some(strategy.to_string()),
        successful: successes(reply),
        total: total as i64,
    }
}

fn split_event(mode: Mode, request: Value, reply: &Reply, req: &Value) -> Event {
    let total = reply.body["results"].as_array().map(Vec::len).unwrap_or(0) as i64;
    Event::SplitCompleted {
        meta: meta(mode, "splitorder", request, &reply.body),
        symbol: Some(s(req, "symbol")),
        action: Some(s(req, "action").to_ascii_uppercase()),
        exchange: Some(s(req, "exchange")),
        pricetype: Some(s(req, "pricetype")),
        product: Some(s(req, "product")),
        successful: successes(reply),
        total,
    }
}

/// `splitorder`.
pub async fn split_order(ctx: &AppState, req: &Value, route: Route) -> Reply {
    let analyze = match route.analyze(ctx) {
        Ok(a) => a,
        Err(r) => return r,
    };
    split(ctx, req, route, (analyze, HoldAfter::LostAnswer)).await
}

/// A split that takes a position off, for the scalping page, to a
/// destination the caller decided once (`analyze`: the sandbox), so every
/// chunk goes to that side whatever the toggle does while they are sent. It
/// stops after any chunk that may be at the broker: the rest would be sized
/// by a position that chunk may have reduced already.
pub async fn split_order_decided(
    ctx: &AppState,
    req: &Value,
    route: Route,
    analyze: bool,
) -> Reply {
    split(ctx, req, route, (analyze, HoldAfter::AnyDoubt)).await
}

async fn split(
    ctx: &AppState,
    req: &Value,
    route: Route,
    (analyze, after): (bool, HoldAfter),
) -> Reply {
    if let Some(r) = route_to_pending(ctx, "splitorder", req, route)
        .or_else(|| fractional_refusal_for(req, analyze))
    {
        return r;
    }
    let size = i(req, "splitsize");
    let fail = |msg: &str| {
        if analyze {
            analyzer_error(ctx, "splitorder", req, msg, 400)
        } else {
            let reply = Reply::error(400, msg);
            order_failed(
                ctx,
                "splitorder",
                req,
                &reply,
                &s(req, "symbol"),
                &s(req, "exchange"),
            );
            reply
        }
    };
    if size <= 0 {
        return fail("Split size must be greater than 0");
    }
    let Some((total, chunks)) = split_sizes(req, size) else {
        return fail(&too_many_orders());
    };
    if analyze {
        split_to_sandbox(ctx, req, &chunks, &total, size).await
    } else {
        split_to_broker(ctx, req, (&chunks, &total, size), after).await
    }
}

/// `req` with its quantity replaced: one chunk of a split.
fn chunk_order(req: &Value, qty: &Value) -> Value {
    let mut o = req.clone();
    if let Some(m) = o.as_object_mut() {
        m.insert("quantity".into(), qty.clone());
    }
    o
}

/// The chunks of a split, all to the sandbox.
async fn split_to_sandbox(
    ctx: &AppState,
    req: &Value,
    chunks: &[Value],
    total: &Value,
    size: i64,
) -> Reply {
    let quote = prefetch(ctx, &[(s(req, "symbol"), s(req, "exchange"))])
        .await
        .into_values()
        .next();
    let mut results = Vec::with_capacity(chunks.len());
    for (k, qty) in chunks.iter().enumerate() {
        match sandbox_place(ctx, &chunk_order(req, qty), quote).await {
            Ok(id) => results.push(
                json!({"order_num": k + 1, "quantity": qty, "status": "success", "orderid": id}),
            ),
            Err(m) => results.push(
                json!({"order_num": k + 1, "quantity": qty, "status": "error", "message": m}),
            ),
        }
    }
    let reply = Reply::ok(json!({
        "mode": "analyze", "status": "success", "total_quantity": total,
        "split_size": size, "results": results,
    }));
    publish(
        ctx,
        split_event(
            Mode::Analyze,
            analyzer_request(req, "splitorder"),
            &reply,
            req,
        ),
    );
    reply
}

/// The chunks of a split, one after another to the broker.
async fn split_to_broker(
    ctx: &AppState,
    req: &Value,
    (chunks, total, size): (&[Value], &Value, i64),
    after: HoldAfter,
) -> Reply {
    let h = match broker_handle(ctx) {
        Ok(h) => h,
        Err(r) => return r,
    };
    let mut rows = SplitRows::new(chunks.len(), after);
    for (k, qty) in chunks.iter().enumerate() {
        // The remainder chunk is numbered total_orders, as on the web.
        let order_num = k + 1;
        if rows.hold(order_num, qty) {
            continue;
        }
        if k > 0 {
            tokio::time::sleep(SPLIT_PAUSE).await;
        }
        let r = place_live(&h, ctx, &chunk_order(req, qty)).await;
        rows.record(order_num, qty, &r);
    }
    let mut reply = Reply::ok(json!({
        "status": "success", "total_quantity": total, "split_size": size, "results": rows.results,
    }));
    reply.placement = rows.placement();
    publish(ctx, split_event(Mode::Live, safe_request(req), &reply, req));
    reply
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One split of three chunks: which are held back after `answers`, and
    /// whether the reply can name one order by its tag.
    fn held(after: HoldAfter, answers: &[Option<bool>]) -> (Vec<bool>, Option<bool>) {
        let mut rows = SplitRows::new(3, after);
        for (n, answer) in answers.iter().enumerate() {
            if rows.hold(n + 1, &json!(65)) {
                continue;
            }
            let r = match answer {
                None => Reply::error(400, "RMS:Margin Exceeds"),
                Some(stated_error) => Reply::error(400, "Something went wrong").with_placement(
                    PlaceOutcome::Uncertain {
                        client_tag: Some(format!("oa{n}")),
                        reason: String::new(),
                        stated_error: *stated_error,
                    },
                ),
            };
            rows.record(n + 1, &json!(65), &r);
        }
        let held = rows.results.iter().map(|r| r["message"] == SPLIT_HELD);
        let held = held.collect();
        let tagged = rows.placement().map(|p| match p {
            PlaceOutcome::Uncertain { client_tag, .. } => client_tag.is_some(),
            _ => false,
        });
        (held, tagged)
    }

    /// An unclear error the broker stated holds back a scalping exit and not
    /// an API split; a lost answer holds back both, wherever it comes.
    #[test]
    fn a_split_holds_back_after_the_answers_its_caller_names() {
        use HoldAfter::{AnyDoubt, LostAnswer};
        let (refused, stated, lost) = (None, Some(true), Some(false));
        let none = vec![false; 3];
        let cases = [
            (AnyDoubt, [refused; 3], none.clone(), None),
            (LostAnswer, [refused; 3], none.clone(), None),
            (AnyDoubt, [stated; 3], vec![false, true, true], Some(true)),
            (LostAnswer, [stated; 3], none.clone(), Some(false)),
            (AnyDoubt, [lost; 3], vec![false, true, true], Some(true)),
            (LostAnswer, [lost; 3], vec![false, true, true], Some(true)),
            (
                LostAnswer,
                [stated, lost, refused],
                vec![false, false, true],
                Some(false),
            ),
            (LostAnswer, [refused, stated, refused], none, Some(true)),
        ];
        for (n, (after, answers, want, tagged)) in cases.into_iter().enumerate() {
            assert_eq!(held(after, &answers), (want, tagged), "case {n}");
        }
    }

    #[test]
    fn split_aggregation() {
        assert_eq!(split_chunks(10, 3), Some(vec![3, 3, 3, 1]));
        assert_eq!(split_chunks(9, 3), Some(vec![3, 3, 3]));
        assert_eq!(split_chunks(2, 5), Some(vec![2]));
        assert_eq!(split_chunks(5, 0), None);
        assert_eq!(split_chunks(-5, 3), None);
        assert_eq!(split_chunks(1000, 10).map(|c| c.len()), Some(100));
        assert_eq!(split_chunks(1001, 10), None);
        assert_eq!(split_chunks(i64::MAX, 1), None);
    }

    /// A live crypto split trades exactly what was asked: the fraction goes
    /// with the last order, or is one more after full ones, and the limit
    /// counts it. Whole sizes, crypto or not, read as before.
    #[test]
    fn a_crypto_split_keeps_its_fraction() {
        let sizes = |ex: &str, q: Value, size: i64| {
            split_sizes(&json!({"exchange": ex, "quantity": q}), size)
        };
        let ok = |total: Value, chunks: Value| {
            Some((total, serde_json::from_value::<Vec<Value>>(chunks).unwrap()))
        };
        assert_eq!(
            sizes("CRYPTO", json!(2.5), 1),
            ok(json!(2.5), json!([1, 1, 0.5]))
        );
        assert_eq!(
            sizes("CRYPTO", json!(3.3), 2),
            ok(json!(3.3), json!([2, 1.3]))
        );
        assert_eq!(
            sizes("CRYPTO", json!(0.0005), 1),
            ok(json!(0.0005), json!([0.0005]))
        );
        assert_eq!(sizes("CRYPTO", json!(3.0), 2), ok(json!(3), json!([2, 1])));
        assert_eq!(sizes("NSE", json!(10), 4), ok(json!(10), json!([4, 4, 2])));
        assert_eq!(sizes("CRYPTO", json!(99.5), 1).unwrap().1.len(), 100);
        assert_eq!(sizes("CRYPTO", json!(100.5), 1), None);
        assert_eq!(sizes("CRYPTO", json!(2.5), 0), None);
    }

    #[test]
    fn basket_orders_buy_before_sell() {
        let legs = vec![
            json!({"symbol": "A", "action": "SELL"}),
            json!({"symbol": "B", "action": "buy"}),
            json!({"symbol": "C", "action": "BUY"}),
            json!({"symbol": "D", "action": "sell"}),
        ];
        let order: Vec<String> = buy_then_sell(&legs)
            .iter()
            .map(|l| s(l, "symbol"))
            .collect();
        assert_eq!(order, ["B", "C", "A", "D"]);
    }

    #[test]
    fn success_counting() {
        let r = Reply::ok(
            json!({"results": [{"status": "success"}, {"status": "error"}, {"status": "success"}]}),
        );
        assert_eq!(successes(&r), 2);
    }
}
