//! What holds besides for an order nobody was asked about: one of an
//! automation that trades on its own ([`crate::agent::routines::alone`]).
//!
//! The risk guard lets an order through whose price or funds could not be
//! read, with a warning: the trader who approves it sees the order, and the
//! broker checks it too. Here nobody looks, so such an order is refused (the
//! web's `routine_orders.py`, which does so for a code run). Right before it
//! is sent, everything that lets the automation trade is read once more, and
//! an order whose checks are minutes old by then is refused: the computer
//! slept in between, and the price is another. It is written on the run's row
//! before it is sent, or it is not sent, and again with what became of it.

use super::pipeline::{Call, Sent};
use super::plans::Plan;
use super::validate::arg;
use crate::agent::contract::tool::ToolCtx;
use crate::agent::routines::alone::Allowance;
use crate::agent::routines::store::orders::Became;
use crate::agent::run::failures;
use serde_json::{Map, Value};

/// A check of the guard's that was not made, for any other reason than a
/// price or the funds that are missing.
const NOT_CHECKED: &str = "The risk guard could not make every check of this order, and an order no one approved is not sent without them.";

/// A computer that slept between an order's checks and its sending.
const CHECKED_LONG_AGO: &str = "The price and the funds of this order were read minutes ago, and an order no one approved is not sent on old ones, so nothing was sent. Read the market again before you order.";

/// The run's row could not take the order.
const NOT_WRITTEN: &str = "This order could not be written down in the run's record, and an order no one approved is not sent without it, so nothing was sent.";

/// What could not be read of a new order, or of a change of one: its price,
/// and the funds for what is bought.
pub(super) fn unread(
    order: &Map<String, Value>,
    ltp: &Value,
    funds: Option<&Value>,
) -> Option<String> {
    let said = |name: &str| arg(order, name).as_str().unwrap_or_default();
    if ltp.is_null() {
        return Some(format!(
            "The quote for {} on {} could not be read, and an order no one approved is not sent without it.",
            said("symbol"),
            said("exchange")
        ));
    }
    let buys = said("action").eq_ignore_ascii_case("BUY");
    (buys && funds.is_some_and(Value::is_null)).then(|| {
        "The account's funds could not be read, and an order no one approved is not sent without them.".into()
    })
}

/// Why an order the guard allowed is not sent after all, where nobody
/// approved it. One that is to be sent is on its run's row from here on.
pub(super) async fn refused(call: &Call<'_>, plan: &Plan) -> Option<Sent> {
    let alone = call.ctx.alone.as_ref()?;
    let message = held_back(alone, call, plan).await?;
    Some(Sent::NotPlaced {
        stage: "unasked",
        message,
    })
}

async fn held_back(alone: &Allowance, call: &Call<'_>, plan: &Plan) -> Option<String> {
    if let Some(unread) = &plan.unread {
        return Some(unread.clone());
    }
    if plan.verdict.details.contains_key("warnings") {
        return Some(NOT_CHECKED.into());
    }
    if let Some(stop) = alone.stopped(call.ctx).await {
        return Some(stop.not_sent().into());
    }
    if alone.checked_long_ago(call.ctx.app.now()) {
        return Some(CHECKED_LONG_AGO.into());
    }
    let sends = plan.extra.get("order").and_then(Value::as_object);
    let begun = alone.begins(call.ctx, call.tool, sends.unwrap_or(call.args));
    begun.await.is_err().then(|| NOT_WRITTEN.into())
}

/// What became of a call, for its run's row: called with the audit trail's
/// `result` row, which every call has exactly one of.
pub(super) async fn came(
    ctx: &ToolCtx,
    call: (&str, &Map<String, Value>),
    ok: bool,
    response: &Value,
    order_ids: &[String],
) {
    let Some(alone) = &ctx.alone else {
        return;
    };
    let said = |name: &str| response.get(name).and_then(Value::as_str);
    let queued = said("mode") == Some("semi_auto") || response.get("pending_order_id").is_some();
    let (became, why) = match (ok, said("status")) {
        (true, _) if queued => (Became::Queued, None),
        (true, _) => (Became::Done, None),
        (false, Some("unknown")) => (Became::Unknown, None),
        (false, Some("blocked")) => (Became::Refused, response["risk"]["reason"].as_str()),
        (false, _) => (Became::Refused, said("message")),
    };
    let why = why.and_then(failures::for_the_trader);
    let order = (!order_ids.is_empty()).then(|| order_ids.join(", "));
    alone.came(ctx, call, became, order, why.as_deref()).await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn order(action: &str) -> Map<String, Value> {
        let order = json!({"symbol": "SBIN", "exchange": "NSE", "action": action});
        order.as_object().unwrap().clone()
    }

    /// The web's `routine_orders`: a buy needs its quote and the funds, a
    /// sell its quote, a change the quote of the order it changes.
    #[test]
    fn an_order_needs_what_its_checks_are_made_of() {
        let (price, none) = (json!(800.5), Value::Null);
        assert_eq!(unread(&order("BUY"), &price, Some(&json!("5000"))), None);
        assert_eq!(
            unread(&order("BUY"), &none, Some(&json!("5000"))).unwrap(),
            "The quote for SBIN on NSE could not be read, and an order no one approved is not sent without it."
        );
        assert_eq!(
            unread(&order("BUY"), &price, Some(&none)).unwrap(),
            "The account's funds could not be read, and an order no one approved is not sent without them."
        );
        assert_eq!(unread(&order("SELL"), &price, Some(&none)), None);
        assert!(unread(&order("SELL"), &none, Some(&none)).is_some());
        assert_eq!(unread(&order("BUY"), &price, None), None);
        assert!(unread(&order("BUY"), &none, None).is_some());
    }
}
