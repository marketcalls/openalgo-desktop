//! What the approval level routes do: the one way a level is set. The bodies
//! are the web's (`blueprints/agent_commands.py`), less what it keeps for
//! commands.

use super::{store, Level, ORDERS_KEPT};
use crate::agent::bots::history::Change;
use crate::agent::bots::service::{failed, not_found, of_bot, Kept};
use crate::agent::bots::store::{self as bots, Owner};
use crate::agent::events;
use crate::agent::reply::{Refusal, NOT_FOUND};
use crate::db::sqlite::write_transaction;
use crate::error::AppError;
use crate::state::AppState;
use serde_json::{json, Map, Value};
use std::sync::Arc;

const ONLY_LEVEL: &str = "The body must be {\"level\": ...} and nothing else";

fn success(data: Value) -> Value {
    json!({"status": "success", "data": data})
}

fn named(value: &Value) -> Option<Level> {
    value.as_str().and_then(Level::parse)
}

/// The value of a body that is a level and nothing else.
fn asked(body: &Map<String, Value>) -> Kept<&Value> {
    body.get("level")
        .filter(|_| body.len() == 1)
        .ok_or_else(|| Refusal::bad_request(ONLY_LEVEL))
}

fn of_bot_json(level: Level) -> Value {
    let levels = Level::ALL.map(|level| {
        json!({
            "level": level.as_str(),
            "label": level.label(),
            "approval_hint": level.hint(),
        })
    });
    success(json!({
        "approval_level": level.as_str(),
        "approval_label": level.label(),
        "levels": levels,
        "orders_kept": ORDERS_KEPT,
    }))
}

/// `GET /agent/api/commands/bots/{ref}`: the bot's level, and what each one
/// means.
pub async fn show(app: &Arc<AppState>, user: &str, bot: &str) -> Kept<Value> {
    let what = "Could not read the approval level";
    let level = of_bot(app, user, bot, what, |_, conn, owner| {
        Ok(store::of_bot(conn, owner)?.ok_or_else(not_found))
    });
    Ok(of_bot_json(level.await?))
}

/// `PUT /agent/api/commands/bots/{ref}`: the bot's level from its next save
/// on, in every chat without one of its own.
pub async fn set(
    app: &Arc<AppState>,
    user: &str,
    bot: &str,
    body: &Map<String, Value>,
) -> Kept<Value> {
    let level = named(asked(body)?)
        .ok_or_else(|| Refusal::bad_request("level must be one of ask, full"))?;
    let what = "Could not save the approval level";
    of_bot(app, user, bot, what, move |ctx, conn, owner| {
        let tx = write_transaction(conn)?;
        let Some(before) = store::of_bot(&tx, owner)? else {
            return Ok(Err(not_found()));
        };
        store::set_bot(&tx, owner, level)?;
        if before != level {
            let changed = Change {
                field: "approval_level",
                summary: format!("Approval level: {} to {}", before.label(), level.label()),
                before: before.label().into(),
                after: level.label().into(),
                restorable: false,
            };
            bots::record(&tx, &owner.user, owner.bot, &[changed], ctx.now())?;
        }
        tx.commit()?;
        Ok(Ok(()))
    })
    .await?;
    events::bots_changed(app);
    Ok(of_bot_json(level))
}

fn no_chat() -> Refusal {
    Refusal::new(404, NOT_FOUND, None)
}

/// `GET /agent/api/commands/conversations/{id}/level`: the chat's own level,
/// and its bot's, which it follows when it has none.
pub async fn show_chat(app: &Arc<AppState>, user: &str, chat: i64) -> Kept<Value> {
    let user = user.to_string();
    let found = app
        .blocking(move |ctx| {
            let conn = ctx.sqlite.conn()?;
            let Some(of_chat) = store::of_chat(&conn, &user, chat)? else {
                return Ok(None);
            };
            let owner = Owner {
                user,
                bot: of_chat.bot,
            };
            let bot = store::of_bot(&conn, &owner)?
                .ok_or_else(|| AppError::Internal("the bot of an agent chat is gone".into()))?;
            Ok(Some((of_chat.own, bot)))
        })
        .await
        .map_err(failed("Could not read the chat's approval level"))?;
    let (own, bot) = found.ok_or_else(no_chat)?;
    Ok(success(json!({
        "conversation_id": chat,
        "level": own.map(Level::as_str),
        "label": own.unwrap_or(bot).label(),
        "bot_level": bot.as_str(),
        "bot_label": bot.label(),
    })))
}

/// `PUT /agent/api/commands/conversations/{id}/level`: the chat's own level
/// from its next save on, null to follow its bot.
pub async fn set_chat(
    app: &Arc<AppState>,
    user: &str,
    chat: i64,
    body: &Map<String, Value>,
) -> Kept<Value> {
    let level = match asked(body)? {
        Value::Null => None,
        value => Some(
            named(value)
                .ok_or_else(|| Refusal::bad_request("level must be null or one of ask, full"))?,
        ),
    };
    let user = user.to_string();
    let set = app
        .blocking(move |ctx| store::set_chat(&*ctx.sqlite.conn()?, &user, chat, level))
        .await
        .map_err(failed("Could not save the chat's approval level"))?;
    if !set {
        return Err(no_chat());
    }
    Ok(success(json!({
        "conversation_id": chat,
        "level": level.map(Level::as_str),
    })))
}
