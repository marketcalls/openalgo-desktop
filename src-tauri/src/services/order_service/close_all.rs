//! `closeposition` without a symbol: Close All on the Positions page and in
//! Charts, API clients, Telegram and WhatsApp, a Flow, the Agent.
//!
//! A position the scalping terminal has a stop or exit orders on has one
//! sender (`scalping::monitor::closing`), so it is closed there: a stop that
//! has just fired, or fires meanwhile, and a Close All never sell it twice.
//! With none of those the broker's own close-all does it, or the sandbox's.

use super::{uncertain_legs, Route, CLOSE_IN_SEMI_AUTO};
use crate::brokers::common::mapping::same_product;
use crate::brokers::setup_guide::display_name;
use crate::brokers::types::{CloseAllResult, Position};
use crate::events::{Event, Mode};
use crate::sandbox::Apart;
use crate::scalping::service::close_apart;
use crate::scalping::store::{ExitLeg, MODE_ANALYZE, MODE_LIVE};
use crate::services::batch_order_service::SPLIT_PAUSE;
use crate::services::core::{
    analyzer_request, broker_handle, meta, publish, safe_request, BrokerHandle, Reply,
};
use crate::services::latency_probe::broker_call;
use crate::state::AppState;
use serde_json::{json, Value};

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

/// Every open position the broker holds: the `managed` ones by the terminal,
/// each of the others with an order of its own. Which are managed was asked
/// before the positions were read, so one that a stop closes meanwhile is not
/// closed again by a row from before it.
///
/// The terminal closes a position whose size is not certain too (Samco's two
/// lists), stop or not: it sends no more than what is held for certain, and
/// says what may be left.
async fn one_by_one(
    ctx: &AppState,
    h: &BrokerHandle,
    managed: &[ExitLeg],
) -> crate::error::Result<Closed> {
    let held = broker_call(&h.id, h.broker.get_held_positions(&h.auth)).await?;
    let monitor = &ctx.scalping.monitor;
    let leg_of = |p: &Position| {
        let own = managed.iter().find(|leg| {
            leg.symbol == p.symbol
                && leg.exchange.eq_ignore_ascii_case(&p.exchange)
                && same_product(&leg.exchange, &leg.product, &p.product)
        });
        own.cloned()
    };
    let known = held.positions.iter().filter(|p| p.quantity != 0);
    let known = known.map(|p| (p, leg_of(p)));
    let not_certain = held.at_least.iter().chain(&held.unknown).map(|p| {
        let leg = monitor.exit_leg(MODE_LIVE, &p.symbol, &p.exchange, &p.product);
        (p, Some(leg))
    });
    let mut closed = Closed::default();
    for (k, (p, leg)) in known.chain(not_certain).enumerate() {
        if k > 0 {
            tokio::time::sleep(SPLIT_PAUSE).await;
        }
        if let Some(leg) = leg {
            closed.by_the_terminal(p, close_apart(ctx, &leg).await);
        } else {
            let placed = broker_call(&h.id, h.broker.square_off(&h.auth, p)).await;
            closed.result.record(&label(p), placed);
        }
    }
    if !held.unread.is_empty() {
        let broker = display_name(&h.id);
        closed.said.push(format!(
            "{broker} did not return all positions of {}, so others may still be open there. Check them in {broker}'s app.",
            held.unread.join(", ")
        ));
    }
    Ok(closed)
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
