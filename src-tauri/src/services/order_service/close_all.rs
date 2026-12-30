//! `closeposition` without a symbol: Close All on the Positions page and in
//! Charts, API clients, Telegram and WhatsApp, a Flow, the Agent.
//!
//! A position the scalping terminal has a stop or exit orders on has one
//! sender (`scalping::monitor::closing`), so it is closed there: a stop that
//! has just fired, or fires meanwhile, and a Close All never sell it twice.
//! With none of those the broker's own close-all does it, or the sandbox's.

use super::{stripe, uncertain_legs, Route, CLOSE_IN_SEMI_AUTO};
use crate::brokers::common::mapping::{same_product, Exchange, Product};
use crate::brokers::common::position_read::Held;
use crate::brokers::setup_guide::display_name;
use crate::brokers::types::{CloseAllResult, Position};
use crate::events::{Event, Mode};
use crate::sandbox::Apart;
use crate::scalping::service::{close_apart, close_apart_or_again};
use crate::scalping::store::{ExitLeg, MODE_ANALYZE, MODE_LIVE};
use crate::services::batch_order_service::SPLIT_PAUSE;
use crate::services::core::{
    analyzer_request, broker_handle, meta, publish, safe_request, BrokerHandle, Reply,
};
use crate::services::latency_probe::broker_call;
use crate::state::AppState;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::time::Duration;

/// The longest a Close All waits for one answer with the positions.
const READ_WAIT: Duration = Duration::from_secs(5);
/// When it asks once more for a position that the answer did not tell of: some
/// brokers answer one such request a second. It asks no third time, and goes
/// on with the next position.
const READ_AGAIN: Duration = Duration::from_secs(1);

/// `closeposition` on the side the caller decided (`analyze`: the sandbox).
pub async fn close_all_decided(ctx: &AppState, req: &Value, route: Route, analyze: bool) -> Reply {
    let closed = |mode: Mode, request: Value, reply: &Reply| Event::PositionClosed {
        meta: meta(mode, "closeposition", request, &reply.body),
        message: Some(reply.message()),
    };
    if let Some(reply) = route.semi_auto_refusal(ctx, analyze, CLOSE_IN_SEMI_AUTO) {
        publish(ctx, closed(Mode::Live, safe_request(req), &reply));
        return reply;
    }
    let mode = if analyze { MODE_ANALYZE } else { MODE_LIVE };
    let managed = ctx.scalping.monitor.managed(mode).await;
    if analyze {
        let reply = match managed {
            Ok(managed) => in_the_sandbox(ctx, &managed).await,
            Err(unread) => Reply::error(500, unread),
        };
        let request = analyzer_request(req, "closeposition");
        publish(ctx, closed(Mode::Analyze, request, &reply));
        return reply;
    }
    let h = match broker_handle(ctx) {
        Ok(h) => h,
        Err(r) => return r,
    };
    let reply = match managed {
        Ok(managed) => at_the_broker(ctx, &h, &traded_there(&h, managed)).await,
        Err(unread) => Reply::error(500, unread),
    };
    publish(ctx, closed(Mode::Live, safe_request(req), &reply));
    reply
}

/// The legs of the exchanges this broker trades. A stop left from another
/// broker says nothing of a crypto account, whose exact sizes only its own
/// close-all knows.
fn traded_there(h: &BrokerHandle, mut managed: Vec<ExitLeg>) -> Vec<ExitLeg> {
    let trades = h.broker.supported_exchanges();
    managed.retain(|leg| {
        let mut here = trades.iter().map(|e| e.as_str());
        here.any(|e| e.eq_ignore_ascii_case(&leg.exchange))
    });
    managed
}

async fn at_the_broker(ctx: &AppState, h: &BrokerHandle, managed: &[ExitLeg]) -> Reply {
    let closed = if managed.is_empty() {
        let result = broker_call(&h.id, h.broker.close_all_positions(&h.auth)).await;
        if let Ok(result) = &result {
            announce_orders(ctx, result.order_ids());
        }
        result.map(|result| Closed {
            result,
            said: Vec::new(),
        })
    } else {
        one_by_one(ctx, h, managed).await
    };
    match closed {
        Ok(closed) if closed.is_all() => {
            Reply::ok(json!({"status": "success", "message": "All Open Positions Squared Off"}))
        }
        Ok(closed) => {
            let mut reply = Reply::error(500, closed.message());
            // Exits with no definite answer: in-process callers must not
            // read this as "nothing was sent" (LOG-08 P1-5). The wire keeps
            // the web's shape.
            reply.placement = uncertain_legs(&closed.result.uncertain);
            reply
        }
        Err(e) => super::broker_error_reply(&e, "Failed to close positions due to internal error"),
    }
}

/// Tell whose these orders are: the broker's books show them, and they carry
/// no name of their own.
fn announce_orders(ctx: &AppState, orderids: &[String]) {
    if orderids.is_empty() {
        return;
    }
    publish(
        ctx,
        Event::ClosingOrdersPlaced {
            mode: Mode::Live,
            orderids: orderids.to_vec(),
        },
    );
}

/// What closing every position came to.
#[derive(Default)]
struct Closed {
    /// The orders, and the positions that are still open.
    result: CloseAllResult,
    /// What is said of the others that are not known to be closed, in whole
    /// sentences: the terminal's answers, and the exchanges not read.
    said: Vec<String>,
}

impl Closed {
    fn is_all(&self) -> bool {
        self.result.failed.is_empty() && self.said.is_empty()
    }

    fn message(&self) -> String {
        if self.said.is_empty() {
            return self.result.message();
        }
        let still_open = !self.result.failed.is_empty();
        let refused = still_open.then(|| sentence(self.result.message()));
        let all: Vec<String> = refused.into_iter().chain(self.said.clone()).collect();
        all.join(" ")
    }

    /// The terminal's answer to the close of `p`; none when nothing of it was
    /// open any more.
    fn by_the_terminal(&mut self, p: &Position, answer: Option<Reply>) {
        let Some(r) = answer else {
            return;
        };
        if r.is_success() {
            let id = r.body.get("orderid").and_then(Value::as_str);
            self.result.placed.extend(id.map(str::to_string));
            return;
        }
        if r.is_uncertain() {
            self.result.uncertain.push(label(p));
        }
        let why = sentence(r.message());
        self.said.push(if why.contains(&p.symbol) {
            why
        } else {
            format!("{}: {}", label(p), why)
        });
    }

    /// Nothing was sent for `p`, because its size could not be read again.
    fn not_read(&mut self, p: &Position) {
        self.said.push(format!(
            "{}: what is held of it could not be read just now, so nothing was sent for it and it may still be open. Refresh the positions and close it again.",
            label(p)
        ));
    }
}

/// `text` with its full stop, which a broker's own words may lack.
fn sentence(mut text: String) -> String {
    if !text.ends_with('.') {
        text.push('.');
    }
    text
}

fn label(p: &Position) -> String {
    format!("{} ({})", p.symbol, p.exchange)
}

/// Whether the terminal's `leg` is the position `p`.
fn is_of(leg: &ExitLeg, p: &Position) -> bool {
    leg.symbol == p.symbol
        && leg.exchange.eq_ignore_ascii_case(&p.exchange)
        && same_product(&leg.exchange, &leg.product, &p.product)
}

/// Every open position the broker holds: the `managed` ones by the terminal,
/// each of the others with an order of its own. Which are managed was asked
/// before the positions were read, so one that a stop closes meanwhile is not
/// closed again by a row from before it.
///
/// The terminal closes a position whose size is not certain too (Samco's two
/// lists), stop or not: it sends no more than what is held for certain, and
/// says what may be left. It also knows of an order that has just filled and
/// is not in the position book yet, which is said.
async fn one_by_one(
    ctx: &AppState,
    h: &BrokerHandle,
    managed: &[ExitLeg],
) -> crate::error::Result<Closed> {
    let read_at = ctx.clock.now();
    let held = broker_call(&h.id, h.broker.get_held_positions(&h.auth)).await?;
    let monitor = &ctx.scalping.monitor;
    let leg_of = |p: &Position| managed.iter().find(|leg| is_of(leg, p)).cloned();
    let known = held.positions.iter().filter(|p| p.quantity != 0);
    let known = known.map(|p| (p, leg_of(p)));
    let not_certain = held.at_least.iter().chain(&held.unknown);
    let not_certain = not_certain.map(|p| (p, Some(leg_for(ctx, p))));
    let mut closed = Closed::default();
    let mut turns = HashSet::new();
    for (k, (p, leg)) in known.chain(not_certain).enumerate() {
        if k > 0 {
            tokio::time::sleep(SPLIT_PAUSE).await;
        }
        if let Some(leg) = leg {
            let answer = close_apart_or_again(ctx, &leg, READ_AGAIN).await;
            closed.by_the_terminal(p, answer);
        } else {
            let key = position_key(h, p);
            if turns.insert(key.clone()) {
                as_it_is_now(ctx, h, (p, &key), &mut closed).await;
            }
        }
    }
    let is_open = |leg: &&ExitLeg| {
        let sized = held.positions.iter().filter(|p| p.quantity != 0);
        let mut open = sized.chain(&held.at_least).chain(&held.unknown);
        open.any(|p| is_of(leg, p)) || not_returned(&held, &leg.exchange)
    };
    let unseen = managed.iter().filter(|leg| !is_open(leg));
    let unseen = unseen.filter_map(|leg| monitor.may_be_unseen(leg, read_at));
    closed.said.extend(unseen);
    if !held.unread.is_empty() {
        let broker = display_name(&h.id);
        closed.said.push(format!(
            "{broker} did not return all positions of {}, so others may still be open there. Check them in {broker}'s app.",
            held.unread.join(", ")
        ));
    }
    Ok(closed)
}

/// The leg the terminal closes `p` as.
fn leg_for(ctx: &AppState, p: &Position) -> ExitLeg {
    let monitor = &ctx.scalping.monitor;
    monitor.exit_leg(MODE_LIVE, &p.symbol, &p.exchange, &p.product)
}

/// The lock key of a position ([`stripe`]).
fn position_key(h: &BrokerHandle, p: &Position) -> String {
    match (p.exchange.parse::<Exchange>(), p.product.parse::<Product>()) {
        (Ok(exchange), Ok(product)) => h.broker.position_key(&p.symbol, exchange, product),
        _ => format!("{}:{}:{}", p.exchange, p.symbol, p.product),
    }
}

/// Whether the broker left the positions of `exchange` out.
fn not_returned(held: &Held, exchange: &str) -> bool {
    held.unread.iter().any(|e| e.eq_ignore_ascii_case(exchange))
}

/// Closes a position that had no stop as it is when its turn comes. The ones
/// before it took their time, and somebody else may have closed it since, all
/// or a part, or set a stop on it. From this read to its order it has the
/// lock that a row's Close and a smart order take, so that no two of them go
/// by the same size.
async fn as_it_is_now(
    ctx: &AppState,
    h: &BrokerHandle,
    (p, key): (&Position, &str),
    closed: &mut Closed,
) {
    let _guard = stripe(key).lock().await;
    let leg = leg_for(ctx, p);
    let by_the_terminal = || close_apart_or_again(ctx, &leg, READ_AGAIN);
    if ctx.scalping.monitor.manages(&leg).await {
        return closed.by_the_terminal(p, by_the_terminal().await);
    }
    let Some(held) = held_now(h, &leg).await else {
        return closed.not_read(p);
    };
    let mut not_certain = held.at_least.iter().chain(&held.unknown);
    if not_certain.any(|row| is_of(&leg, row)) {
        return closed.by_the_terminal(p, by_the_terminal().await);
    }
    let rows = held.positions.iter().filter(|row| is_of(&leg, row));
    for row in rows.filter(|row| row.quantity != 0) {
        let placed = broker_call(&h.id, h.broker.square_off(&h.auth, row)).await;
        if let Ok(order) = &placed {
            announce_orders(ctx, std::slice::from_ref(&order.order_id));
        }
        closed.result.record(&label(row), placed);
    }
}

/// Whether `held` says how the position of `leg` stands: it has a row of it,
/// or the broker returned the positions of its exchange.
fn tells_of(held: &Held, leg: &ExitLeg) -> bool {
    let rows = [&held.positions, &held.at_least, &held.unknown];
    let mut rows = rows.into_iter().flatten();
    !not_returned(held, &leg.exchange) || rows.any(|row| is_of(leg, row))
}

/// What the account holds now, in good time or not at all. A read sends no
/// order, so one that failed, or does not tell of `leg`, is tried once more.
async fn held_now(h: &BrokerHandle, leg: &ExitLeg) -> Option<Held> {
    for wait in [Duration::ZERO, READ_AGAIN] {
        tokio::time::sleep(wait).await;
        let read = broker_call(&h.id, h.broker.get_held_positions(&h.auth));
        match tokio::time::timeout(READ_WAIT, read).await {
            Ok(Ok(held)) if tells_of(&held, leg) => return Some(held),
            Ok(Ok(_)) => tracing::warn!("Close All: the broker left out positions"),
            Ok(Err(e)) => tracing::warn!("Close All could not read the positions: {}", e.code()),
            Err(_) => tracing::warn!("Close All: the broker did not send the positions in time"),
        }
    }
    None
}

/// The `managed` positions by the terminal, the others by the sandbox itself.
async fn in_the_sandbox(ctx: &AppState, managed: &[ExitLeg]) -> Reply {
    let mut apart = Vec::with_capacity(managed.len());
    for leg in managed {
        let r = close_apart(ctx, leg).await;
        apart.push(Apart {
            symbol: leg.symbol.clone(),
            exchange: leg.exchange.clone(),
            product: leg.product.clone(),
            sent: r.map(|r| r.is_success()),
        });
    }
    match ctx.sandbox.close_all_beside(&apart).await {
        Ok(r) => Reply::from_ser(&r),
        Err(e) => Reply::sandbox(&e),
    }
}
