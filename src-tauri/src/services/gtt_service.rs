//! GTT orders (web `place_gtt_order_service.py`, `modify_gtt_order_service.py`,
//! `cancel_gtt_order_service.py`, `gtt_orderbook_service.py`).
//!
//! Analyzer mode uses the sandbox GTT engine; live mode the broker's GTT
//! API (501 when the broker has none). Failed sandbox modifies answer with
//! the sandbox's own status, not the web's 500 (web defect, see fixtures
//! README).

use super::core::{
    analyze_mode, analyzer_request, broker_handle, f, i, meta, mode_of, publish, s, safe_request,
    Reply,
};
use super::order_service::{fractional_refusal, route_to_pending, Route};
use super::schemas::{GTT_QUANTITY_NOT_POSITIVE, MAX_BROKER_QUANTITY, QUANTITY_TOO_LARGE};
use crate::brokers::common::outcome::PlaceOutcome;
use crate::brokers::types::{GttLeg, GttOrder, GttRequest, GttResponse, GttTriggerType, QuoteKey};
use crate::error::AppError;
use crate::events::{Event, GttKind};
use crate::quantity::{quantity_rule, Quantity};
use crate::sandbox::types::{dec_from_f64, CRYPTO};
use crate::services::latency_probe::broker_call;
use crate::state::AppState;
use serde_json::{json, Value};

fn opt_dec(v: &Value, k: &str) -> Option<rust_decimal::Decimal> {
    v.get(k)
        .and_then(Value::as_f64)
        .filter(|x| *x != 0.0)
        .map(dec_from_f64)
}

// No broker's GTT carries a fractional size (Delta, the CRYPTO venue, has no
// GTT). A fractional CRYPTO quantity is refused there, as `placeorder` refuses
// it where it cannot be carried, never truncated to a GTT for 0. The sandbox's
// CRYPTO GTT takes it.

/// The quantity of a GTT, or the refusal of one no broker takes (API-02,
/// PROD-TR-05): below 1 (a blank or unreadable one reads as 0), or above a
/// 32-bit integer, as `placeorder` refuses it at dispatch. The `/api/v1`
/// schema refuses both first; the GTT page's modify reaches here without
/// one, and a 0 there would rewrite the GTT's legs and release its margin.
fn gtt_quantity(req: &Value) -> Result<i64, Reply> {
    if let Some(refused) = fractional_refusal(req) {
        return Err(refused);
    }
    let quantity = i(req, "quantity");
    if quantity < 1 {
        return Err(Reply::error(400, GTT_QUANTITY_NOT_POSITIVE));
    }
    if quantity > MAX_BROKER_QUANTITY {
        return Err(Reply::error(400, QUANTITY_TOO_LARGE));
    }
    Ok(quantity)
}

/// The quantity of a sandbox GTT: [`gtt_quantity`], and on CRYPTO it can be a
/// fraction, whose lots the sandbox checks.
fn sandbox_gtt_quantity(req: &Value) -> Result<Quantity, Reply> {
    if s(req, "exchange") != CRYPTO {
        return gtt_quantity(req).map(Quantity::from);
    }
    let refused = |message: String| Err(Reply::error(400, message));
    match Quantity::field(req, "quantity") {
        None => refused(quantity_rule(CRYPTO)),
        Some(quantity) if quantity <= 0 => refused(GTT_QUANTITY_NOT_POSITIVE.into()),
        Some(quantity) if quantity > MAX_BROKER_QUANTITY => refused(QUANTITY_TOO_LARGE.into()),
        Some(quantity) => Ok(quantity),
    }
}

/// The sandbox request for a loaded GTT body.
pub fn sandbox_gtt(req: &Value) -> Result<crate::sandbox::GttRequest, Reply> {
    let quantity = sandbox_gtt_quantity(req)?;
    Ok(crate::sandbox::GttRequest {
        trigger_type: s(req, "trigger_type"),
        symbol: s(req, "symbol"),
        exchange: s(req, "exchange"),
        action: s(req, "action").to_ascii_uppercase(),
        product: s(req, "product"),
        quantity,
        pricetype: s(req, "pricetype"),
        price: opt_dec(req, "price"),
        triggerprice_sl: opt_dec(req, "triggerprice_sl"),
        triggerprice_tg: opt_dec(req, "triggerprice_tg"),
        stoploss: opt_dec(req, "stoploss"),
        target: opt_dec(req, "target"),
        strategy: req
            .get("strategy")
            .and_then(Value::as_str)
            .map(str::to_string),
        expires_at: expires_at(req),
    })
}

/// The broker request for a loaded GTT body.
pub fn broker_gtt(req: &Value) -> Result<GttRequest, AppError> {
    let quantity = gtt_quantity(req).map_err(|refused| AppError::Validation(refused.message()))?;
    let parse = |k: &str| AppError::Validation(format!("Invalid {}", k));
    Ok(GttRequest {
        key: QuoteKey::new(s(req, "exchange"), s(req, "symbol")),
        trigger_type: if s(req, "trigger_type") == "OCO" {
            GttTriggerType::Oco
        } else {
            GttTriggerType::Single
        },
        action: s(req, "action")
            .to_ascii_uppercase()
            .parse()
            .map_err(|_| parse("action"))?,
        product: s(req, "product").parse().map_err(|_| parse("product"))?,
        quantity,
        pricetype: s(req, "pricetype")
            .parse()
            .map_err(|_| parse("pricetype"))?,
        price: f(req, "price"),
        trigger_price: f(req, "trigger_price"),
        triggerprice_sl: f(req, "triggerprice_sl"),
        stoploss: f(req, "stoploss"),
        triggerprice_tg: f(req, "triggerprice_tg"),
        target: f(req, "target"),
        last_price: None,
        expires_at: expires_at(req),
        strategy: Some(s(req, "strategy")).filter(|v| !v.is_empty()),
    })
}

/// The request's `expires_at` when it is a string (the schema's
/// `Str(allow_none)`), for the sandbox and the broker alike.
fn expires_at(req: &Value) -> Option<String> {
    req.get("expires_at")
        .and_then(Value::as_str)
        .map(str::to_string)
}

fn not_supported(broker: &str) -> Reply {
    Reply::error(
        501,
        format!("GTT orders are not supported for broker '{}' yet", broker),
    )
}

fn gtt_event(
    kind: GttKind,
    analyze: bool,
    api_type: &str,
    req: &Value,
    reply: &Reply,
    trigger_id: &str,
) -> Event {
    let request = if analyze {
        analyzer_request(req, api_type)
    } else {
        safe_request(req)
    };
    Event::Gtt {
        kind,
        meta: meta(mode_of(analyze), api_type, request, &reply.body),
        symbol: s(req, "symbol"),
        exchange: s(req, "exchange"),
        trigger_id: trigger_id.to_string(),
        triggered: None,
    }
}

/// The brokers whose web GTT plugin answers a GTT call it could not
/// confirm with 502 and its own "check the GTT list" sentence (web
/// pocketful gtt_api, openalgo#2467), which their adapters write too.
/// IndMoney's adapter writes such a sentence (web openalgo#2529 answers a
/// 5xx with its status and "IndMoney did not accept the GTT.", which reads
/// as "not placed"), so it answers the same way. Firstock's says to check
/// its app, since it lists no OCO orders (web openalgo#3009).
/// Another GTT broker's unknown answer (Zerodha's or Upstox's 2xx with
/// neither its success nor its failure marker, `outcome::not_accepted`)
/// reaches the web's GTT services as a failure and keeps the desktop's 500
/// internal-error answer: its text is the broker's refusal wording, which
/// a 502 would contradict. Either way the placement's uncertain outcome
/// travels beside the answer (`live_place_reply`), as an order's does
/// (`docs/port/order-outcomes.md`).
const UNKNOWN_GTT_ANSWERED_502: &[&str] = &["firstock", "indmoney", "pocketful"];

fn live_error(e: &AppError, internal: &str, broker: &str) -> Reply {
    match e {
        AppError::Unsupported(_) => not_supported(broker),
        AppError::Broker(m) | AppError::Refused(m) | AppError::Validation(m) => {
            Reply::error(400, m.clone())
        }
        // Not sent: the web's busy refusal (docs-20).
        AppError::Busy(_) => Reply::broker_failure(e, 429),
        AppError::NotFound(m) => Reply::error(404, m.clone()),
        // Sent, with no definite answer (CLAUDE.md, three outcomes): the GTT
        // may exist, so the trader reads the adapter's "check the GTT list"
        // sentence with the web's 502 (web pocketful gtt_api, openalgo#2467),
        // never a failure that invites placing it again.
        AppError::Uncertain(u) if !u.internal && UNKNOWN_GTT_ANSWERED_502.contains(&broker) => {
            tracing::warn!("GTT call has no definite answer: {}", u.message);
            Reply::error(502, u.message.clone())
        }
        _ => {
            tracing::error!("GTT call failed: {}", e);
            Reply::error(500, internal)
        }
    }
}

/// A live placement's reply: the web's wire answer, and beside it, when the
/// adapter could not tell whether the GTT was created, that it may exist
/// (CLAUDE.md, three outcomes), on every GTT broker whatever its wire
/// answer ([`UNKNOWN_GTT_ANSWERED_502`]). The Action Center then keeps its
/// claim, so an approved GTT is never sent again, and MCP reports the
/// outcome as unknown; both read any other failure as "not placed".
fn live_place_reply(result: Result<GttResponse, AppError>, broker: &str) -> Reply {
    let e = match result {
        Ok(r) => return Reply::ok(json!({"status": "success", "trigger_id": r.trigger_id})),
        Err(e) => e,
    };
    let reply = live_error(&e, "Failed to place GTT due to internal error", broker);
    match e {
        AppError::Uncertain(u) => {
            let u = *u;
            reply.with_placement(PlaceOutcome::Uncertain {
                client_tag: u.client_tag,
                reason: u.message,
                stated_error: u.stated_error,
            })
        }
        _ => reply,
    }
}

/// `placegttorder`.
pub async fn place_gtt(ctx: &AppState, req: &Value) -> Reply {
    place_gtt_with(ctx, req, Route::API).await
}

/// `placegttorder` for a caller that says how it routes (the Action
/// Center executes an approved GTT with [`Route::INTERNAL`]).
pub async fn place_gtt_with(ctx: &AppState, req: &Value, route: Route) -> Reply {
    if let Some(r) = route_to_pending(ctx, "placegttorder", req, route) {
        return r;
    }
    let analyze = match analyze_mode(ctx) {
        Ok(a) => a,
        Err(r) => return r,
    };
    if analyze {
        let reply = match sandbox_gtt(req) {
            Ok(g) => match ctx.sandbox.place_gtt(g).await {
                Ok(r) => Reply::from_ser(&r),
                Err(e) => Reply::sandbox(&e),
            },
            Err(refused) => refused,
        };
        let id = s(&reply.body, "trigger_id");
        let kind = if reply.is_success() {
            GttKind::Placed
        } else {
            GttKind::Failed
        };
        publish(
            ctx,
            gtt_event(kind, true, "placegttorder", req, &reply, &id),
        );
        return reply;
    }
    let h = match broker_handle(ctx) {
        Ok(h) => h,
        Err(r) => return r,
    };
    if !h.broker.capabilities().gtt {
        let reply = not_supported(&h.id);
        publish(
            ctx,
            gtt_event(GttKind::Failed, false, "placegttorder", req, &reply, ""),
        );
        return reply;
    }
    let result = match broker_gtt(req) {
        Ok(g) => broker_call(&h.id, h.broker.place_gtt(&h.auth, &g)).await,
        Err(e) => Err(e),
    };
    let reply = live_place_reply(result, &h.id);
    let id = s(&reply.body, "trigger_id");
    let kind = if reply.is_success() {
        GttKind::Placed
    } else {
        GttKind::Failed
    };
    publish(
        ctx,
        gtt_event(kind, false, "placegttorder", req, &reply, &id),
    );
    reply
}

/// `modifygttorder`.
pub async fn modify_gtt(ctx: &AppState, req: &Value) -> Reply {
    modify_gtt_with(ctx, req, Route::API).await
}

/// `modifygttorder`; [`Route::INTERNAL`] (a page action) is not subject to
/// the Semi-Auto block.
pub async fn modify_gtt_with(ctx: &AppState, req: &Value, route: Route) -> Reply {
    let trigger_id = s(req, "trigger_id");
    let analyze = match analyze_mode(ctx) {
        Ok(a) => a,
        Err(r) => return r,
    };
    if let Some(reply) = route.semi_auto_refusal(
        ctx,
        analyze,
        "Modify GTT order is not allowed in Semi-Auto mode. Switch to Auto mode.",
    ) {
        publish(
            ctx,
            gtt_event(
                GttKind::ModifyFailed,
                false,
                "modifygttorder",
                req,
                &reply,
                &trigger_id,
            ),
        );
        return reply;
    }
    if analyze {
        let reply = match sandbox_gtt(req) {
            Ok(g) => match ctx.sandbox.modify_gtt(&trigger_id, g).await {
                Ok(r) => Reply::from_ser(&r),
                Err(e) => Reply::sandbox(&e),
            },
            Err(refused) => refused,
        };
        let kind = if reply.is_success() {
            GttKind::Modified
        } else {
            GttKind::ModifyFailed
        };
        publish(
            ctx,
            gtt_event(kind, true, "modifygttorder", req, &reply, &trigger_id),
        );
        return reply;
    }
    let h = match broker_handle(ctx) {
        Ok(h) => h,
        Err(r) => return r,
    };
    if !h.broker.capabilities().gtt {
        let reply = not_supported(&h.id);
        publish(
            ctx,
            gtt_event(
                GttKind::ModifyFailed,
                false,
                "modifygttorder",
                req,
                &reply,
                &trigger_id,
            ),
        );
        return reply;
    }
    let result = match broker_gtt(req) {
        Ok(g) => broker_call(&h.id, h.broker.modify_gtt(&h.auth, &trigger_id, &g)).await,
        Err(e) => Err(e),
    };
    let reply = match result {
        Ok(r) => Reply::ok(json!({"status": "success",
            "trigger_id": if r.trigger_id.is_empty() { trigger_id.clone() } else { r.trigger_id }})),
        Err(e) => live_error(&e, "Failed to modify GTT due to internal error", &h.id),
    };
    let kind = if reply.is_success() {
        GttKind::Modified
    } else {
        GttKind::ModifyFailed
    };
    publish(
        ctx,
        gtt_event(kind, false, "modifygttorder", req, &reply, &trigger_id),
    );
    reply
}

/// `cancelgttorder`.
pub async fn cancel_gtt(ctx: &AppState, req: &Value) -> Reply {
    cancel_gtt_with(ctx, req, Route::API).await
}

/// `cancelgttorder`; [`Route::INTERNAL`] (a page action) is not subject to
/// the Semi-Auto block.
pub async fn cancel_gtt_with(ctx: &AppState, req: &Value, route: Route) -> Reply {
    let trigger_id = s(req, "trigger_id");
    let analyze = match analyze_mode(ctx) {
        Ok(a) => a,
        Err(r) => return r,
    };
    if trigger_id.is_empty() {
        return Reply::error(400, "trigger_id is missing");
    }
    if let Some(reply) = route.semi_auto_refusal(
        ctx,
        analyze,
        "Cancel GTT order is not allowed in Semi-Auto mode. Switch to Auto mode.",
    ) {
        publish(
            ctx,
            gtt_event(
                GttKind::CancelFailed,
                false,
                "cancelgttorder",
                req,
                &reply,
                &trigger_id,
            ),
        );
        return reply;
    }
    if analyze {
        let reply = match ctx.sandbox.cancel_gtt(&trigger_id).await {
            Ok(r) => Reply::from_ser(&r),
            Err(e) => Reply::sandbox(&e),
        };
        let kind = if reply.is_success() {
            GttKind::Cancelled
        } else {
            GttKind::CancelFailed
        };
        publish(
            ctx,
            gtt_event(kind, true, "cancelgttorder", req, &reply, &trigger_id),
        );
        return reply;
    }
    let h = match broker_handle(ctx) {
        Ok(h) => h,
        Err(r) => return r,
    };
    if !h.broker.capabilities().gtt {
        let reply = not_supported(&h.id);
        publish(
            ctx,
            gtt_event(
                GttKind::CancelFailed,
                false,
                "cancelgttorder",
                req,
                &reply,
                &trigger_id,
            ),
        );
        return reply;
    }
    let reply = match broker_call(&h.id, h.broker.cancel_gtt(&h.auth, &trigger_id)).await {
        Ok(_) => Reply::ok(json!({"status": "success", "trigger_id": trigger_id})),
        Err(e) => live_error(&e, "Failed to cancel GTT due to internal error", &h.id),
    };
    let kind = if reply.is_success() {
        GttKind::Cancelled
    } else {
        GttKind::CancelFailed
    };
    publish(
        ctx,
        gtt_event(kind, false, "cancelgttorder", req, &reply, &trigger_id),
    );
    reply
}

/// A live GTT leg. `triggered_order_id` (`null` until the leg fires) and,
/// on a leg whose order the broker could not place, `rejection_reason` are
/// there only where the broker reports the order a leg placed (Zerodha, web
/// openalgo#2511); other brokers' legs have neither key.
fn leg_row(l: &GttLeg) -> Value {
    let mut leg = json!({
        "action": l.action, "quantity": l.quantity, "price": l.price,
        "pricetype": l.pricetype, "product": l.product,
    });
    if let Some(child) = &l.child_order {
        leg["triggered_order_id"] = json!(child.triggered_order_id);
        if let Some(reason) = &child.rejection_reason {
            leg["rejection_reason"] = json!(reason);
        }
    }
    leg
}

fn live_row(g: &GttOrder) -> Value {
    let mut row = json!({
        "trigger_id": g.trigger_id,
        "trigger_type": g.trigger_type,
        "status": g.status,
        "symbol": g.symbol,
        "exchange": g.exchange,
        "trigger_prices": g.trigger_prices,
        "last_price": g.last_price,
        "legs": g.legs.iter().map(leg_row).collect::<Vec<_>>(),
        "created_at": g.created_at,
        "updated_at": g.updated_at,
        "expires_at": g.expires_at,
    });
    // IndMoney's web book carries the entry order of a leg (openalgo#2529);
    // no other broker's has the key.
    if let Some(parent) = &g.parent_order_id {
        row["parent_order_id"] = json!(parent);
    }
    row
}

/// Active entries first, otherwise in the order given (web `_active_first`).
pub fn active_first(rows: &mut [Value]) {
    rows.sort_by_key(|r| {
        !r.get("status")
            .and_then(Value::as_str)
            .map(|s| s.eq_ignore_ascii_case("active"))
            .unwrap_or(false)
    });
}

/// `gttorderbook`.
pub async fn gtt_orderbook(ctx: &AppState, status: &str) -> Reply {
    let all = status.eq_ignore_ascii_case("all");
    let analyze = match analyze_mode(ctx) {
        Ok(a) => a,
        Err(r) => return r,
    };
    if analyze {
        let mut reply = match ctx
            .sandbox
            .gtt_orderbook(if all { None } else { Some("active") })
            .await
        {
            Ok(r) => Reply::from_ser(&r),
            Err(e) => return Reply::sandbox(&e),
        };
        if let Some(rows) = reply.body.get_mut("data").and_then(Value::as_array_mut) {
            active_first(rows);
        }
        return reply;
    }
    let h = match broker_handle(ctx) {
        Ok(h) => h,
        Err(r) => return r,
    };
    if !h.broker.capabilities().gtt {
        return not_supported(&h.id);
    }
    if let Some(why) = h.broker.no_gtt_book() {
        return Reply::error(501, why);
    }
    match h.broker.get_gtt_book(&h.auth, all).await {
        Ok(rows) => {
            let mut data: Vec<Value> = rows.iter().map(live_row).collect();
            active_first(&mut data);
            Reply::ok(json!({"status": "success", "data": data}))
        }
        Err(e) => live_error(&e, "Failed to fetch GTT orderbook", &h.id),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::order_service::FRACTIONAL_REFUSED;

    #[test]
    fn active_entries_come_first_stably() {
        let mut rows = vec![
            json!({"trigger_id": "a", "status": "cancelled"}),
            json!({"trigger_id": "b", "status": "active"}),
            json!({"trigger_id": "c", "status": "triggered"}),
            json!({"trigger_id": "d", "status": "active"}),
        ];
        active_first(&mut rows);
        let ids: Vec<&str> = rows
            .iter()
            .map(|r| r["trigger_id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, ["b", "d", "a", "c"]);
    }

    #[test]
    fn requests_translate() {
        let req = json!({"trigger_type": "OCO", "symbol": "SBIN", "exchange": "NSE", "action": "sell",
            "product": "CNC", "quantity": 2, "pricetype": "LIMIT", "price": 900.0,
            "triggerprice_sl": 850.0, "stoploss": 849.0, "triggerprice_tg": 1000.0, "target": 1001.0,
            "trigger_price": 1000.0, "strategy": "s"});
        let g = sandbox_gtt(&req).unwrap();
        assert_eq!(g.action, "SELL");
        assert_eq!(g.quantity, 2);
        let b = broker_gtt(&req).unwrap();
        assert_eq!(b.trigger_type, GttTriggerType::Oco);
        assert_eq!(b.target, 1001.0);
    }

    /// A GTT call sent without a definite answer is not a failure: it
    /// answers the web's 502 with the adapter's own sentence (web pocketful
    /// test_pocketful_account.py::test_an_unconfirmed_create_is_not_retried_and_says_to_check),
    /// where it answered "internal error", which reads as "not placed". A
    /// transport or parse failure and the other errors keep their answers.
    #[test]
    fn a_gtt_with_no_definite_answer_says_to_check() {
        let check = "Pocketful did not answer, so the GTT may or may not have been created. \
Check the GTT list before placing it again.";
        let reply = live_error(&AppError::uncertain(check, None), "internal", "pocketful");
        assert_eq!((reply.status, reply.message()), (502, check.to_string()));
        // IndMoney's adapter says the same (openalgo#2529, gtt.rs `MAYBE`).
        let maybe = "IndMoney did not confirm the GTT, so it may have been placed. \
Check the GTT list before placing it again.";
        let reply = live_place_reply(Err(AppError::uncertain(maybe, None)), "indmoney");
        assert_eq!((reply.status, reply.message()), (502, maybe.to_string()));
        assert!(reply.is_uncertain());

        let internal = AppError::Uncertain(Box::new(crate::error::UncertainOrder {
            message: "unreadable".into(),
            client_tag: None,
            internal: true,
            unanswered: false,
            session: false,
            stated_error: false,
        }));
        let reply = live_error(&internal, "internal", "pocketful");
        assert_eq!(
            (reply.status, reply.message()),
            (500, "internal".to_string())
        );
        let reply = live_error(&AppError::Broker("no".into()), "internal", "zerodha");
        assert_eq!((reply.status, reply.message()), (400, "no".to_string()));
        let reply = live_error(&AppError::Unsupported("gtt"), "internal", "shoonya");
        assert_eq!(reply.status, 501);
    }

    /// Desktop (CLAUDE.md, three outcomes): a live GTT created without a
    /// definite answer carries that outcome beside the web's 502, so the
    /// Action Center keeps its claim instead of marking it rejected, and
    /// MCP reports it unknown. Before, the reply carried no outcome and
    /// answered 500 "internal error", which both read as "not placed". A
    /// refusal and a success carry no uncertain outcome.
    #[test]
    fn an_unconfirmed_gtt_placement_is_never_read_as_refused() {
        let check = "Pocketful did not answer, so the GTT may or may not have been created. \
Check the GTT list before placing it again.";
        let reply = live_place_reply(Err(AppError::uncertain(check, None)), "pocketful");
        assert_eq!((reply.status, reply.message()), (502, check.to_string()));
        assert!(reply.is_uncertain());

        let refused = live_place_reply(Err(AppError::Refused("no".into())), "pocketful");
        assert_eq!((refused.status, refused.is_uncertain()), (400, false));
        let placed = live_place_reply(
            Ok(GttResponse {
                trigger_id: "t1".into(),
            }),
            "pocketful",
        );
        assert_eq!(
            placed.body,
            json!({"status": "success", "trigger_id": "t1"})
        );
        assert!(!placed.is_uncertain());
    }

    /// Only the GTTs of [`UNKNOWN_GTT_ANSWERED_502`] answer an unknown outcome
    /// with 502: Zerodha's and Upstox's adapters return the error `outcome::not_accepted` builds
    /// for a 2xx with neither marker (zerodha/mod.rs `call_raw`, upstox
    /// `envelope_data`), whose text is their refusal wording. Their place,
    /// modify, cancel and book keep the 500 internal-error answer they had
    /// (the web's GTT services answer such a reply with 500), and a
    /// placement still carries its uncertain outcome beside it (CLAUDE.md,
    /// three outcomes). Review finding (gtt_service.rs:161): this answered
    /// 502 "Zerodha refused the request.".
    #[test]
    fn another_brokers_unknown_gtt_keeps_its_500() {
        use crate::brokers::common::outcome::not_accepted;
        for (broker, text) in [
            ("zerodha", "Zerodha refused the request."),
            ("upstox", "Upstox refused the request."),
        ] {
            for internal in [
                "Failed to modify GTT due to internal error",
                "Failed to cancel GTT due to internal error",
                "Failed to fetch GTT orderbook",
            ] {
                let reply = live_error(&not_accepted(200, false, text), internal, broker);
                assert_eq!(
                    (reply.status, reply.message()),
                    (500, internal.to_string()),
                    "{}",
                    broker
                );
            }
            let placed = live_place_reply(Err(not_accepted(200, false, text)), broker);
            assert_eq!(
                (placed.status, placed.message()),
                (500, "Failed to place GTT due to internal error".to_string()),
                "{}",
                broker
            );
            assert!(placed.is_uncertain(), "{}", broker);
        }
    }

    /// The request's `expires_at` reaches the broker request as sent (web
    /// openalgo#2467: Pocketful's GTT needs an expiry and reads it; every
    /// other broker ignores it), and the sandbox request alike. A null or a
    /// non-string, and a modify's body, which has none, carry none.
    #[test]
    fn the_expiry_reaches_the_broker_as_sent() {
        let mut req = json!({"trigger_type": "SINGLE", "symbol": "NIFTY24NOV2624000CE",
            "exchange": "NFO", "action": "BUY", "product": "NRML", "quantity": 75,
            "pricetype": "LIMIT", "price": 11.3, "trigger_price": 13.6,
            "expires_at": "2026-11-20T15:30:00+05:30"});
        let sent = Some("2026-11-20T15:30:00+05:30");
        assert_eq!(broker_gtt(&req).unwrap().expires_at.as_deref(), sent);
        assert_eq!(sandbox_gtt(&req).unwrap().expires_at.as_deref(), sent);
        for absent in [Value::Null, json!(20261120)] {
            req["expires_at"] = absent;
            assert_eq!(broker_gtt(&req).unwrap().expires_at, None);
        }
        req.as_object_mut().unwrap().remove("expires_at");
        assert_eq!(broker_gtt(&req).unwrap().expires_at, None);
        assert_eq!(sandbox_gtt(&req).unwrap().expires_at, None);
    }

    /// Web test_pending_order_execution_service.py::test_only_pilot_brokers_ship_gtt_modules:
    /// the set is exhaustive on purpose, so a broker that gains GTT by
    /// accident fails here instead of silently routing live GTTs. Pocketful
    /// joined with its single-trigger GTT (web openalgo#2467), IndMoney with
    /// its smart-order GTT (web openalgo#2529, which left the web test's own
    /// list unchanged, so that test fails on web main: a web test defect),
    /// Firstock with its OCO orders (web openalgo#3009).
    #[test]
    fn only_the_webs_gtt_brokers_route_live_gtts() {
        let reg = crate::brokers::BrokerRegistry::new();
        let gtt: Vec<String> = reg
            .ids()
            .into_iter()
            .filter(|id| reg.get(id).is_some_and(|b| b.capabilities().gtt))
            .collect();
        assert_eq!(
            gtt,
            [
                "angel",
                "dhan",
                "firstock",
                "fyers",
                "indmoney",
                "pocketful",
                "rupeezy",
                "upstox",
                "zerodha"
            ]
        );
    }

    /// `parent_order_id` is IndMoney's key (web openalgo#2529): a book row
    /// carries it only when the adapter set it, `""` included.
    #[test]
    fn a_book_row_names_its_parent_order_only_when_the_broker_does() {
        let mut g = crate::brokers::types::GttOrder {
            trigger_id: "GTT-1".into(),
            trigger_type: "single".into(),
            status: "active".into(),
            symbol: "SBIN".into(),
            exchange: "NSE".into(),
            trigger_prices: vec![810.0],
            last_price: 0.0,
            legs: Vec::new(),
            created_at: String::new(),
            updated_at: String::new(),
            expires_at: String::new(),
            parent_order_id: None,
        };
        assert!(live_row(&g).get("parent_order_id").is_none());
        g.parent_order_id = Some(String::new());
        assert_eq!(live_row(&g)["parent_order_id"], json!(""));
        g.parent_order_id = Some("DRV-7".into());
        assert_eq!(live_row(&g)["parent_order_id"], json!("DRV-7"));
    }

    /// A fractional CRYPTO quantity is refused for a broker, never truncated
    /// to a GTT for 0, and the sandbox takes it as it is.
    #[test]
    fn a_fractional_quantity_makes_no_broker_gtt() {
        let req = json!({"trigger_type": "SINGLE", "symbol": "BTCUSDFUT", "exchange": "CRYPTO",
            "action": "BUY", "product": "NRML", "quantity": 0.5, "pricetype": "LIMIT",
            "price": 60000.0, "triggerprice_sl": 59000.0, "trigger_price": 59000.0});
        assert_eq!(sandbox_gtt(&req).unwrap().quantity.to_string(), "0.5");
        let indian = json!({"exchange": "NSE", "quantity": 0.5});
        let refused = sandbox_gtt(&indian).unwrap_err();
        assert_eq!(
            (refused.status, refused.message()),
            (400, FRACTIONAL_REFUSED.to_string())
        );
        match broker_gtt(&req) {
            Err(AppError::Validation(m)) => assert_eq!(m, FRACTIONAL_REFUSED),
            other => panic!("{:?}", other.map(|g| g.quantity)),
        }
        let whole = json!({"exchange": "CRYPTO", "quantity": 2.0, "action": "BUY",
            "product": "NRML", "pricetype": "LIMIT"});
        assert_eq!(sandbox_gtt(&whole).unwrap().quantity, 2);
        assert_eq!(broker_gtt(&whole).unwrap().quantity, 2);
    }

    /// A quantity no broker takes is refused by both conversions, on every
    /// exchange (PROD-TR-05): the GTT page's modify has no schema in front
    /// of it. The largest one a broker takes passes unchanged.
    #[test]
    fn a_quantity_no_broker_takes_makes_no_gtt() {
        for exchange in ["NSE", "CRYPTO"] {
            let gtt = |quantity: u64| {
                json!({"exchange": exchange, "quantity": quantity, "action": "BUY",
                    "product": "NRML", "pricetype": "LIMIT"})
            };
            let refused = sandbox_gtt(&gtt(2_147_483_648)).unwrap_err();
            assert_eq!(
                (refused.status, refused.message()),
                (400, QUANTITY_TOO_LARGE.to_string())
            );
            match broker_gtt(&gtt(2_147_483_648)) {
                Err(AppError::Validation(m)) => assert_eq!(m, QUANTITY_TOO_LARGE),
                other => panic!("{:?}", other.map(|g| g.quantity)),
            }
            let largest = i64::from(i32::MAX);
            assert_eq!(sandbox_gtt(&gtt(2_147_483_647)).unwrap().quantity, largest);
            assert_eq!(broker_gtt(&gtt(2_147_483_647)).unwrap().quantity, largest);
        }
    }

    /// A GTT quantity below 1 is refused by both conversions (PROD-TR-05):
    /// the GTT page's modify turns a blank or unreadable quantity into 0,
    /// and a negative one would reach the sandbox or the broker unchanged.
    #[test]
    fn a_quantity_below_one_makes_no_gtt() {
        for quantity in [json!(0), json!(-5), json!(null), json!("abc")] {
            let req = json!({"exchange": "NSE", "quantity": quantity, "action": "BUY",
                "product": "NRML", "pricetype": "LIMIT"});
            let refused = sandbox_gtt(&req).unwrap_err();
            assert_eq!(
                (refused.status, refused.message()),
                (400, GTT_QUANTITY_NOT_POSITIVE.to_string()),
                "{quantity}"
            );
            match broker_gtt(&req) {
                Err(AppError::Validation(m)) => assert_eq!(m, GTT_QUANTITY_NOT_POSITIVE),
                other => panic!("{quantity}: {:?}", other.map(|g| g.quantity)),
            }
        }
        let one = json!({"exchange": "NSE", "quantity": 1, "action": "BUY",
            "product": "NRML", "pricetype": "LIMIT"});
        assert_eq!(sandbox_gtt(&one).unwrap().quantity, 1);
        assert_eq!(broker_gtt(&one).unwrap().quantity, 1);
    }
}
