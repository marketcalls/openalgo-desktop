//! What an order that is sized from the position held would do now, before
//! the trader approves it (security review, 2026-10-27): what a smart order
//! will send from the position held to the target, decided by the same read
//! and the same smart-order table the tool uses after the approval, and what
//! a close would close. Read only: nothing is checked by the guard, claimed or
//! sent here.

use super::plans::{smart_order, text, to_close};
use super::{reads, smart};
use crate::agent::chat::build::pause_goes_to_sandbox;
use crate::agent::contract::tool::ToolCtx;
use crate::agent::conversations::store;
use crate::agent::safety::previews;
use crate::db::sqlite::write_transaction;
use crate::quantity::Quantity;
use crate::services::apikey_service::ApiKeyService;
use crate::services::order_service::SmartDecision;
use crate::state::AppState;
use serde_json::{json, Map, Value};
use std::sync::Arc;

/// Whether the paused run's orders go to the sandbox for its bot's sake.
async fn goes_to_sandbox(
    app: &Arc<AppState>,
    user: &str,
    run_id: Option<&str>,
) -> crate::error::Result<bool> {
    let Some(run) = run_id.map(str::to_string) else {
        return Ok(false);
    };
    let user = user.to_string();
    app.blocking(move |c| pause_goes_to_sandbox(&*c.sqlite.conn()?, &run, &user))
        .await
}

/// The position held now of `symbol`, `exchange` and `product`, in the account
/// the paused run's orders go to; none when it cannot be read.
async fn held_now(
    app: &Arc<AppState>,
    user: &str,
    run_id: Option<&str>,
    (symbol, exchange, product): (&str, &str, &str),
) -> Option<Quantity> {
    let key = app.blocking(ApiKeyService::current).await.ok().flatten()?;
    let sandbox_only = match goes_to_sandbox(app, user, run_id).await {
        Ok(sandbox) => sandbox,
        Err(e) => {
            tracing::error!("An order's card has no position to show: {}", e);
            return None;
        }
    };
    let mut ctx = ToolCtx::for_page(app, user, key);
    ctx.scope.sandbox_only = sandbox_only;
    reads::open_position_quantity(&ctx, symbol, exchange, product).await
}

/// A smart order, and the position it starts from.
pub(crate) struct SmartOrder {
    order: Map<String, Value>,
    target: i64,
    quantity: i64,
    pub held: Quantity,
}

impl SmartOrder {
    /// What its record goes by, which the tool looks it up with.
    pub(crate) fn key(&self) -> String {
        smart::order_key(&self.order, self.target, self.quantity)
    }

    /// The order it sends from the position held, or why none.
    pub(crate) fn sends(&self) -> SmartDecision<Quantity> {
        let action = text(&self.order, "action");
        smart::decide(self.held, self.target, self.quantity, &action)
    }
}

/// Why it is not known what a smart order sends.
pub(crate) enum NotKnown {
    /// The tool would refuse it: what it lacks.
    Refused(String),
    /// The position held cannot be read.
    Unread { target: i64 },
}

/// What a smart order of a paused run would send from the position held now.
/// Whoever shows it records it ([`previews::record`]), so that the tool sends
/// nothing from another position.
pub(crate) async fn smart_order_now(
    app: &Arc<AppState>,
    user: &str,
    run_id: Option<&str>,
    args: &Map<String, Value>,
) -> Result<SmartOrder, NotKnown> {
    let (order, target, quantity) =
        smart_order(args).map_err(|refusal| NotKnown::Refused(refusal.text().to_string()))?;
    let names = ["symbol", "exchange", "product"].map(|name| text(&order, name));
    let names = (&*names[0], &*names[1], &*names[2]);
    let held = held_now(app, user, run_id, names).await;
    Ok(SmartOrder {
        held: held.ok_or(NotKnown::Unread { target })?,
        order,
        target,
        quantity,
    })
}

/// The position a close of a paused run would close now; none when it cannot
/// be read.
pub(crate) async fn position_to_close(
    app: &Arc<AppState>,
    user: &str,
    run_id: &str,
    args: &Map<String, Value>,
) -> Option<Quantity> {
    let (symbol, exchange, product) = to_close(args).ok()?;
    held_now(app, user, Some(run_id), (&symbol, &exchange, &product)).await
}

/// The approval card's view of a smart order: `{held, target, action,
/// quantity}` (and `message` when there is nothing to place); `held` is null
/// when the position cannot be read, and `error` names an argument the tool
/// would refuse. With the paused run's id, the position shown is recorded, so
/// the tool sends nothing if the position it reads after the approval is
/// another one.
pub async fn smart_order_preview(
    app: &Arc<AppState>,
    user: &str,
    run_id: Option<&str>,
    args: Map<String, Value>,
) -> Value {
    let now = match smart_order_now(app, user, run_id, &args).await {
        Ok(now) => now,
        Err(NotKnown::Refused(why)) => return json!({"held": null, "error": why}),
        Err(NotKnown::Unread { target }) => return json!({"held": null, "target": target}),
    };
    if let Some(run) = run_id.filter(|r| !r.trim().is_empty()) {
        if let Err(e) = record(app, user, run, &now).await {
            // The card then says nothing it can be held to: the tool reads
            // the position itself and checks what it reads.
            tracing::warn!(
                "The position a smart order's card showed could not be recorded: {}",
                e
            );
        }
    }
    let action = text(&now.order, "action");
    smart::describe(now.held, now.target, now.quantity, &action)
}

/// Keep what the card shows, while it can still be approved: a page that reads
/// it again after that must not put another position in the place of the one
/// that was approved, in a chat app as well.
async fn record(
    app: &Arc<AppState>,
    user: &str,
    run: &str,
    now: &SmartOrder,
) -> crate::error::Result<()> {
    let (user, run) = (user.to_string(), run.to_string());
    let (key, held) = (now.key(), now.held);
    app.blocking(move |c| {
        let conn = c.sqlite.conn()?;
        let tx = write_transaction(&conn)?;
        if !store::was_answered(&tx, &run)? {
            previews::record(&tx, &user, &run, &key, held, c.now())?;
        }
        tx.commit()?;
        Ok(())
    })
    .await
}
