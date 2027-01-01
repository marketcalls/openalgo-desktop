//! What the trader does with an item (the web's Inbox routes): approve or
//! reject a call with a note, answer a question, dismiss the rest.
//!
//! **Nothing here decides an order.** An approval goes to the chat's own
//! [`chat::resume`], whose one claim settles it: a second answer, from
//! wherever, is told how the first ended. An answer to a question is the
//! trader's next message in that chat; it may trade only where the answer
//! that asked could, and an order it leads to waits for its own approval.

use super::store::{self, Item, Kind, SettledBy, Which};
use super::{tell, words, After};
use crate::agent::chat::{self, request, Caller, Refusal};
use crate::agent::follow_ups::{self, Sent};
use crate::agent::routines;
use crate::agent::run::PausedState;
use crate::agent::unattended::ties;
use crate::error::Result as Stored;
use crate::state::AppState;
use serde_json::{json, Map, Value};
use std::sync::Arc;

const NOT_FOUND: &str = "Nothing like that waits on you.";
const UNREADABLE: &str =
    "OpenAlgo could not read what waits on you, so nothing was done. Try again.";
const MUST_ANSWER: &str = "Approve or reject it: a call waiting on you is not dismissed.";
const NOT_ANSWERED_HERE: &str =
    "This has nothing to answer here. Open its page to fix it, or dismiss it.";
const DISMISSED: &str = "Dismissed.";
const ANSWERED: &str = "Answered.";

/// Why a call that lacks something is not approved.
pub fn lacks_words(missing: &[&str]) -> String {
    format!(
        "It lacks {}, so it cannot be approved. Reject it, or ask the bot again.",
        missing.join(", ")
    )
}

fn refused(status: u16, why: impl Into<String>) -> Refusal {
    Refusal::new(status, why, Some(json!({"kind": "input"})))
}

async fn db<T: Send + 'static>(
    app: &Arc<AppState>,
    work: impl FnOnce(&AppState) -> Stored<T> + Send + 'static,
) -> Result<T, Refusal> {
    app.blocking(work).await.map_err(|e| {
        tracing::error!("The Agent's Inbox could not be read: {}", e);
        refused(503, UNREADABLE)
    })
}

/// `GET /agent/api/inbox`: what waits on the trader now, newest first, and
/// how many items that is. What holds no longer ends first, so nothing is
/// offered that could not be given.
pub async fn list(app: &Arc<AppState>, caller: &Caller) -> Result<Value, Refusal> {
    ties::settle(app).await;
    let user = caller.user.clone();
    let listing = db(app, move |ctx| {
        store::waiting(&*ctx.sqlite.conn()?, &user, ctx.now())
    })
    .await?;
    let rows: Vec<Value> = listing.rows.iter().map(Item::to_json).collect();
    Ok(json!({"status": "success", "data": {"rows": rows, "count": listing.count}}))
}

/// The trader's item `id`, which waits; refused with how it ended when it
/// does not.
async fn waiting(app: &Arc<AppState>, caller: &Caller, id: i64) -> Result<Item, Refusal> {
    ties::settle(app).await;
    let user = caller.user.clone();
    let item = db(app, move |ctx| {
        store::of_user(&*ctx.sqlite.conn()?, &user, id, ctx.now())
    })
    .await?
    .ok_or_else(|| refused(404, NOT_FOUND))?;
    if item.open {
        return Ok(item);
    }
    Err(refused(
        409,
        item.outcome.as_deref().unwrap_or(super::ENDED),
    ))
}

/// `POST /agent/api/inbox/{id}/answer`: `{decision, note}` for an approval,
/// `{text, trading_enabled}` for a question.
pub async fn answer(
    app: &Arc<AppState>,
    caller: &Caller,
    id: i64,
    body: &Map<String, Value>,
) -> Result<Value, Refusal> {
    let item = waiting(app, caller, id).await?;
    if item.is(Kind::Approval) {
        decide(app, caller, &item, body).await
    } else if item.is(Kind::Question) {
        reply(app, caller, &item, body).await
    } else {
        Err(refused(409, NOT_ANSWERED_HERE))
    }
}

/// Approve or reject every call of a paused run.
async fn decide(
    app: &Arc<AppState>,
    caller: &Caller,
    item: &Item,
    body: &Map<String, Value>,
) -> Result<Value, Refusal> {
    let approve = match body.get("decision").and_then(Value::as_str) {
        Some("approve") => true,
        Some("reject") => false,
        _ => return Err(refused(400, "decision must be \"approve\" or \"reject\"")),
    };
    if !matches!(
        body.get("note"),
        None | Some(Value::Null | Value::String(_))
    ) {
        return Err(refused(400, "note must be text"));
    }
    let (paused, session) = item
        .paused
        .as_ref()
        .ok_or_else(|| refused(409, super::ENDED))?;
    let missing = words::lacks(paused);
    if approve && !missing.is_empty() {
        return Err(refused(409, lacks_words(&missing)));
    }
    let answer = json!({
        "run_id": item.run_id,
        "session_id": session,
        "conversation_id": item.conversation,
        "surface": surface(&paused.surface),
        "decisions": decisions(paused, approve),
        "note": body.get("note"),
        "web_search": true,
        "trading_enabled": paused.trading,
    });
    // The run goes on with nobody following it, as an answer does when its
    // page is left.
    if let Err(refused) = chat::resume(app, caller, object(answer)).await {
        // Somebody was quicker: how it ended says more than why this did not.
        waiting(app, caller, item.id).await?;
        return Err(refused);
    }
    Ok(settled(item, true))
}

fn decisions(paused: &PausedState, approve: bool) -> Vec<Value> {
    paused
        .calls
        .iter()
        .map(|c| {
            json!({
                "id": c.requirement.tool_call_id,
                "approved": approve,
                "tool": c.requirement.tool_name,
            })
        })
        .collect()
}

/// Where an answer goes on: a spoken one goes on in writing, as nobody hears
/// it.
fn surface(asked_on: &str) -> &str {
    if asked_on == "chart" {
        asked_on
    } else {
        "chat"
    }
}

/// Send the trader's answer to a question as their next message in its chat.
async fn reply(
    app: &Arc<AppState>,
    caller: &Caller,
    item: &Item,
    body: &Map<String, Value>,
) -> Result<Value, Refusal> {
    let trading = match body.get("trading_enabled") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(on)) => *on,
        Some(_) => return Err(refused(400, "trading_enabled must be true or false")),
    };
    let text = body
        .get("text")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    if text.is_empty() {
        return Err(refused(400, "text is the answer, and it is required"));
    }
    if text.chars().count() > request::MAX_MESSAGE_CHARS {
        let most = request::MAX_MESSAGE_CHARS;
        let why = format!("An answer may be at most {} characters", most);
        return Err(Refusal::bad_request(why));
    }
    let card = &item.card;
    // An automation may have been told since to offer no orders.
    let trading = match item.routine_id {
        Some(routine) if trading => {
            let user = caller.user.clone();
            db(app, move |ctx| {
                routines::store::offers_orders(&*ctx.sqlite.conn()?, routine, &user)
            })
            .await?
        }
        _ => trading,
    };
    let message = json!({
        "message": text,
        "conversation_id": item.conversation,
        "surface": surface(card["surface"].as_str().unwrap_or("")),
        "trading_enabled": trading && card["trading"] == true,
        "web_search": card["web_search"] != false,
        "follow_up": "queue",
    });
    if !settle(app, item.id, SettledBy::Trader, ANSWERED).await? {
        return Err(refused(409, super::ENDED));
    }
    match follow_ups::send(app, caller, object(message)).await {
        Ok(Sent::Answer(_)) => Ok(settled(item, true)),
        Ok(Sent::FollowUp(told)) => Ok(settled(item, told["follow_up"]["started"] == true)),
        Err(why) => {
            let id = item.id;
            db(app, move |ctx| store::reopen(&*ctx.sqlite.conn()?, id)).await?;
            tell(app, After::changed(true));
            Err(why)
        }
    }
}

fn settled(item: &Item, started: bool) -> Value {
    json!({"status": "success", "data": {
        "settled": true,
        "conversation_id": item.conversation,
        "started": started,
    }})
}

/// Settle one item, once.
async fn settle(
    app: &Arc<AppState>,
    id: i64,
    by: SettledBy,
    outcome: &'static str,
) -> Result<bool, Refusal> {
    let settled = db(app, move |ctx| {
        let conn = ctx.sqlite.conn()?;
        store::settle(&conn, &Which::item(id), by, outcome, ctx.now())
    })
    .await?;
    tell(app, After::changed(settled));
    Ok(settled)
}

/// `DELETE /agent/api/inbox/{id}`: dismiss an item that asks no decision on
/// a call.
pub async fn dismiss(app: &Arc<AppState>, caller: &Caller, id: i64) -> Result<Value, Refusal> {
    let item = waiting(app, caller, id).await?;
    if item.is(Kind::Approval) {
        return Err(refused(409, MUST_ANSWER));
    }
    if !settle(app, id, SettledBy::Dismissed, DISMISSED).await? {
        return Err(refused(409, super::ENDED));
    }
    Ok(json!({"status": "success"}))
}

/// A request as the chat's own routes read one.
fn object(value: Value) -> Map<String, Value> {
    value.as_object().cloned().unwrap_or_default()
}
