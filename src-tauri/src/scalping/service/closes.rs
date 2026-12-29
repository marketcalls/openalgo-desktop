//! The trader's Close: a row, Close All and F6 on the page, and a Close from
//! elsewhere in the app of a position the terminal manages. All of them go
//! through the monitor (`monitor::closing`), which sends one exit per
//! position; here its outcome becomes the page's answer.

use super::orders::OrderFields;
use super::{err, is_order_exchange, mode_name, untold};
use crate::scalping::monitor::{not_in_the_book, Ask, Halt, NotClosed, Positions, Sent};
use crate::scalping::store::{ExitLeg, MODE_ANALYZE};
use crate::scalping::unconfirmed::NOT_CONFIRMED;
use crate::services::core::Reply;
use crate::services::order_service::{uncertain_legs, NO_OPEN_POSITION};
use crate::state::AppState;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

const LIST_UNREAD: &str = "The scalping list could not be read just now. Nothing was closed. Try again in a moment, or close your positions one by one.";

/// Close one row of the page.
pub(super) async fn close_row(ctx: &AppState, analyze: bool, f: &OrderFields) -> Reply {
    let mode = mode_name(analyze);
    let monitor = &ctx.scalping.monitor;
    let leg = monitor.exit_leg(mode, &f.symbol, &f.exchange, &f.product);
    let ask = Ask {
        action: f.action.clone(),
        quantity: f.quantity,
    };
    page_answer(&leg, monitor.close(&leg, Some(&ask), None).await)
}

/// Close every open position of the scalping list, one after another. Only
/// what was sent whole counts as closed; the rest is named with what is
/// still open and why.
pub(super) async fn close_listed(ctx: &Arc<AppState>, analyze: bool) -> Reply {
    let mode = mode_name(analyze);
    let read = ctx.blocking(move |c| c.scalping.store.tracked(Some(mode)));
    let tracked = match read.await {
        Ok(t) => t,
        Err(e) => {
            tracing::error!("Scalping list could not be read: {}", e);
            return untold(err(500, LIST_UNREAD));
        }
    };
    if tracked.is_empty() {
        return Reply::ok(json!({
            "status": "success",
            "message": "No scalping positions to close",
            "results": [],
        }));
    }
    let monitor = &ctx.scalping.monitor;
    let mut book = match monitor.positions(mode).await {
        Ok(b) => b,
        Err(why) => {
            let why = format!("Could not fetch positions to close: {}", why);
            return untold(err(502, why));
        }
    };
    let (mut results, mut open, mut closed) = (Vec::new(), Vec::new(), 0);
    let mut unannounced = false;
    let mut seen = HashSet::new();
    for t in tracked {
        let leg = monitor.exit_leg(mode, &t.symbol, &t.exchange, &t.product);
        // One position can be on the list under two products.
        if !seen.insert(leg.key()) {
            continue;
        }
        let Some(r) = close_one_listed(ctx, &leg, &mut book).await else {
            continue;
        };
        let ok = r.is_success();
        results.push(json!({
            "symbol": t.symbol,
            "status": if ok { "success" } else { "error" },
            "message": r.body.get("message").cloned().unwrap_or(Value::Null),
        }));
        if ok {
            closed += 1;
        } else {
            open.push(format!("{}: {}", t.symbol, r.message()));
            unannounced |= r.body.get("unannounced").is_some();
        }
    }
    let done = format!("Closed {} scalping position(s)", closed);
    let (status, message) = if open.is_empty() {
        ("success", done)
    } else {
        ("error", format!("{}. Not closed: {}", done, open.join(" ")))
    };
    let r = Reply::ok(json!({"status": status, "message": message, "results": results}));
    if unannounced {
        untold(r)
    } else {
        r
    }
}

/// One leg of Close All; `None` when it holds nothing.
async fn close_one_listed(ctx: &AppState, leg: &ExitLeg, book: &mut Positions) -> Option<Reply> {
    let monitor = &ctx.scalping.monitor;
    let closed = monitor.close(leg, None, Some(&mut *book)).await;
    match closed {
        Err(NotClosed::Flat(_)) => None,
        // Traded earlier and closed since; one with a stop should be there.
        Err(NotClosed::Missing(_)) if !monitor.manages(leg).await => None,
        closed => Some(page_answer(leg, closed)),
    }
}

/// Close one position asked for elsewhere in the app (the Positions page, a
/// Flow) when the terminal manages it: it has a stop here, or exit orders of
/// it are still followed. Answered as a smart order to zero is. `None`: the
/// terminal has nothing to do with it.
pub(crate) async fn close_managed(
    ctx: &AppState,
    analyze: bool,
    (symbol, exchange, product): (&str, &str, &str),
) -> Option<Reply> {
    let (exchange, product) = (exchange.to_uppercase(), product.to_uppercase());
    if !is_order_exchange(&exchange) {
        return None;
    }
    let monitor = &ctx.scalping.monitor;
    let leg = monitor.exit_leg(mode_name(analyze), symbol, &exchange, &product);
    if !monitor.manages(&leg).await {
        return None;
    }
    let flat = || Reply::ok(json!({"status": "success", "message": NO_OPEN_POSITION}));
    Some(close_apart(ctx, &leg).await.unwrap_or_else(flat))
}

/// Close one of the positions the terminal manages (`RiskMonitor::managed`)
/// for a close from elsewhere in the app; `None` when it holds nothing.
pub(crate) async fn close_apart(ctx: &AppState, leg: &ExitLeg) -> Option<Reply> {
    answer_apart(leg, ctx.scalping.monitor.close(leg, None, None).await)
}

/// The same when the position was read a moment before: some brokers refuse a
/// second read that soon. Nothing was sent then, so it is closed once more
/// after `pause`, by what is known at that time: a stop that is hit meanwhile
/// finds the leg free, and its exit counts.
pub(crate) async fn close_apart_or_again(
    ctx: &AppState,
    leg: &ExitLeg,
    pause: Duration,
) -> Option<Reply> {
    let monitor = &ctx.scalping.monitor;
    let mut closed = monitor.close(leg, None, None).await;
    if matches!(closed, Err(NotClosed::Unread(_))) {
        tokio::time::sleep(pause).await;
        closed = monitor.close(leg, None, None).await;
    }
    answer_apart(leg, closed)
}

fn answer_apart(leg: &ExitLeg, closed: Result<Sent, NotClosed>) -> Option<Reply> {
    let sent = match closed {
        Ok(sent) => sent,
        Err(NotClosed::Flat(_)) => return None,
        Err(why) => return Some(not_closed(why)),
    };
    let mut r = answer(leg, &sent);
    let first = sent.parts.first().and_then(|p| p.order_id.clone());
    if let (true, Some(id), Some(body)) = (r.is_success(), first, r.body.as_object_mut()) {
        body.insert("orderid".into(), json!(id));
    }
    Some(r)
}

/// What the page is answered: that nothing was sent, that it could not be
/// saved, or that a part was held back, no order event tells it.
fn page_answer(leg: &ExitLeg, closed: Result<Sent, NotClosed>) -> Reply {
    let sent = match closed {
        Ok(sent) => sent,
        Err(why) => return untold(not_closed(why)),
    };
    let r = answer(leg, &sent);
    let unsaved = !matches!(sent.halt, None | Some(Halt::Refused(_)));
    let held_back = sent.unshown > 0 || sent.in_doubt.is_some();
    if (unsaved || held_back) && !r.is_success() {
        untold(r)
    } else {
        r
    }
}

fn not_closed(why: NotClosed) -> Reply {
    match why {
        NotClosed::Flat(msg) | NotClosed::Missing(msg) => err(409, msg),
        NotClosed::Unread(msg) => err(502, msg),
        NotClosed::Refused(status, msg) => err(status, msg),
    }
}

/// The page's answer to orders that were sent: a success only when the
/// broker accepted all of them. One order answers with its id, more with
/// the split's rows.
fn answer(leg: &ExitLeg, sent: &Sent) -> Reply {
    let open = sent.wanted - sent.quantity();
    if sent.parts.last().is_some_and(|p| !p.confirmed) {
        let rest = if open > 0 {
            format!(
                " The other {} was not sent. Press Close again for that part.",
                open
            )
        } else {
            String::new()
        };
        let mut r = err(500, format!("{}{}", NOT_CONFIRMED, rest));
        // A Flow must not take it for "nothing was sent".
        r.placement = uncertain_legs(std::slice::from_ref(&leg.symbol));
        return r;
    }
    if open > 0 {
        let (went, sym) = (sent.quantity(), &leg.symbol);
        let part = if went > 0 {
            format!(
                "{} of {} was sent and {} is still open",
                went, sent.wanted, open
            )
        } else {
            format!("{} is still open", open)
        };
        return match &sent.halt {
            Some(Halt::Refused(why)) => err(400, format!("{}: {}. The order was refused: {}", sym, part, why)),
            Some(Halt::Overtaken) => err(409, format!(
                "{}: {}. You placed another order for it at the same moment, so nothing more was sent for this Close. Press Close again if you want to be out.",
                sym, part
            )),
            _ => err(500, format!(
                "{}: {}. The Close could not be saved, so no more was sent. Check the disk and the app's data folder, then check the order book at the broker.",
                sym, part
            )),
        };
    }
    let unshown = (sent.unshown > 0).then(|| not_in_the_book(sent.unshown));
    let still_open: Vec<String> = unshown.into_iter().chain(sent.in_doubt.clone()).collect();
    if !still_open.is_empty() {
        let (went, rest) = (sent.quantity(), still_open.join(" "));
        return err(409, format!("{}: {} was sent. {}", leg.symbol, went, rest));
    }
    let mut body = match sent.parts.as_slice() {
        [one] => json!({"status": "success", "orderid": one.order_id}),
        parts => {
            let row = |(i, p): (usize, &crate::scalping::monitor::Part)| {
                json!({"order_num": i + 1, "quantity": p.quantity,
                    "status": "success", "orderid": p.order_id})
            };
            let rows: Vec<Value> = parts.iter().enumerate().map(row).collect();
            json!({
                "status": "success",
                "total_quantity": sent.wanted,
                "split_size": parts.first().map(|p| p.quantity),
                "results": rows,
            })
        }
    };
    if leg.mode == MODE_ANALYZE {
        body["mode"] = json!(MODE_ANALYZE);
    }
    Reply::ok(body)
}
