//! Semi-Auto order routing (web `services/order_router_service.py`).
//!
//! When the API key's order mode is Semi-Auto, a new order from an API-key
//! client is not executed: it is written to the Action Center
//! (`pending_orders`) and waits for the trader to approve or reject it.
//! Modify, cancel, close and every read execute immediately, as on the web
//! (the modify and cancel family are refused in Semi-Auto by their services).
//!
//! The database row is authoritative; `pending_order_created` is published
//! on the bus after the commit, and the Socket.IO subscriber pushes it.

use super::core::{publish, Reply};
use crate::db::sqlite::{action_center, user};
use crate::events::Event;
use crate::state::AppState;
use serde_json::{json, Value};

/// Operations that never queue (web `IMMEDIATE_EXECUTION_OPERATIONS`).
pub const IMMEDIATE_EXECUTION_OPERATIONS: &[&str] = &[
    "closeallpositions",
    "closeposition",
    "cancelorder",
    "cancelallorder",
    "modifyorder",
    "orderstatus",
    "orderbook",
    "tradebook",
    "positions",
    "holdings",
    "funds",
    "openposition",
    "modifygttorder",
    "cancelgttorder",
    "gttorderbook",
];

pub const QUEUED_MESSAGE: &str = "Order queued for approval in Action Center";

/// Web `should_route_to_pending`: Semi-Auto mode and a queueable operation.
/// A mode that cannot be read is the refusal, never "execute", as on the web
/// since openalgo#2702 (re-audit NEW-TR-05).
pub fn should_route_to_pending(ctx: &AppState, api_type: &str) -> Result<bool, Reply> {
    if IMMEDIATE_EXECUTION_OPERATIONS.contains(&api_type.to_ascii_lowercase().as_str()) {
        return Ok(false);
    }
    super::order_service::semi_auto(ctx)
}

/// The owner of the API key (single-user app: the account's username).
fn owner(ctx: &AppState) -> crate::error::Result<Option<String>> {
    let conn = ctx.sqlite.conn()?;
    Ok(user::find_first(&conn)?.map(|u| u.username))
}

/// Web `queue_order`: store the request (without the key) and announce it.
/// `force_live`: the caller already decided the order goes to the live
/// broker (an OpenScript Live run), so its approval sends it there whatever
/// analyzer mode says at that moment (a desktop addition, LOG-04).
pub fn queue_order(ctx: &AppState, api_type: &str, req: &Value, force_live: bool) -> Reply {
    let user_id = match owner(ctx) {
        Ok(Some(u)) => u,
        Ok(None) => {
            tracing::warn!("Semi-Auto order with no account to queue it for");
            return Reply::error(403, "Invalid API key");
        }
        Err(e) => {
            tracing::error!("Could not read the account for a queued order: {}", e);
            return Reply::error(500, "Failed to queue order");
        }
    };
    let mut clean = req.clone();
    if let Some(m) = clean.as_object_mut() {
        m.remove("apikey");
        m.remove("api_key");
    }
    // LOG-07: a live-destined order is approved only through the session
    // it was queued on.
    let owner = force_live
        .then(|| crate::services::live_owner::LiveOwner::of_session(ctx))
        .flatten();
    let dest = action_center::Destination {
        force_live,
        owner: owner
            .as_ref()
            .map(|o| (o.broker.as_str(), o.account.as_str())),
    };
    let created = ctx.sqlite.conn().and_then(|c| {
        action_center::create(&c, &user_id, api_type, &clean.to_string(), dest, ctx.now())
    });
    match created {
        Ok(id) => {
            tracing::info!(
                "Order queued for approval: pending order {} ({})",
                id,
                api_type
            );
            publish(
                ctx,
                Event::PendingOrderCreated {
                    payload: json!({
                        "pending_order_id": id,
                        "user_id": user_id,
                        "api_type": api_type,
                        "message": format!("New {} order queued for approval", api_type),
                    }),
                },
            );
            Reply::ok(json!({
                "status": "success",
                "message": QUEUED_MESSAGE,
                "mode": "semi_auto",
                "pending_order_id": id,
            }))
        }
        Err(e) => {
            tracing::error!("Could not queue a Semi-Auto order: {}", e);
            Reply::error(500, "Failed to queue order")
        }
    }
}

/// Queue when Semi-Auto applies, or refuse when the mode cannot be read;
/// `None` means execute now.
pub fn queue_if_semi_auto(
    ctx: &AppState,
    api_type: &str,
    req: &Value,
    force_live: bool,
) -> Option<Reply> {
    match should_route_to_pending(ctx, api_type) {
        Ok(true) => Some(queue_order(ctx, api_type, req, force_live)),
        Ok(false) => None,
        Err(refused) => Some(refused),
    }
}
