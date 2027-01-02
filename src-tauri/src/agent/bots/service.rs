//! What the bot routes do (the web's `/agent/api/bots`). Each write is one
//! transaction that reads the bot, checks what the request sets, stores it
//! and keeps what changed, then tells the pages and lets the sandbox engine
//! follow.

use super::checks::{self, Known};
use super::store::Owner;
use super::{choices, history, of_ref, setup, store, Bot, BUILTIN_STAYS, NOT_FOUND};
use crate::agent::conversations::store::Conversation;
use crate::agent::events;
use crate::agent::follow_ups;
use crate::agent::reply::Refusal;
use crate::agent::routines;
use crate::db::sqlite::write_transaction;
use crate::error::{AppError, Result};
use crate::services::analyzer_service::AnalyzerService;
use crate::state::AppState;
use chrono::{DateTime, Utc};
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use std::sync::Arc;

/// Bots one trader may have, the archived ones among them.
pub const MAX_BOTS: i64 = 50;

/// The answer when a chat's bot cannot be read: what it may do is unknown,
/// so nothing runs, and never as the built-in bot.
pub const UNREADABLE: &str = "Could not read this chat's bot. Try again.";

/// A failure of the trader's request, as `what`; why it failed goes to the log.
pub(crate) fn failed(what: &'static str) -> impl Fn(AppError) -> Refusal {
    move |e| {
        tracing::error!("Agent bots: {}: {}", what, e);
        Refusal::new(500, what, None)
    }
}

pub fn unreadable(e: impl std::fmt::Display) -> Refusal {
    tracing::error!("An agent bot could not be read: {}", e);
    Refusal::new(503, UNREADABLE, None)
}

pub(crate) fn not_found() -> Refusal {
    Refusal::new(404, NOT_FOUND, None)
}

/// What a request about something a bot keeps comes to.
pub(crate) type Kept<T> = std::result::Result<T, Refusal>;

/// Do one piece of work on something one of the trader's bots keeps, on the
/// blocking pool; 404 when they have no such bot. `what` is the sentence for
/// a failure.
pub(crate) async fn of_bot<T: Send + 'static>(
    app: &Arc<AppState>,
    user: &str,
    bot: &str,
    what: &'static str,
    work: impl FnOnce(&AppState, &Connection, &Owner) -> Result<Kept<T>> + Send + 'static,
) -> Kept<T> {
    let owner = Owner {
        user: user.to_string(),
        bot: of_ref(bot)?,
    };
    app.blocking(move |ctx| {
        let conn = ctx.sqlite.conn()?;
        if !store::exists(&conn, &owner)? {
            return Ok(Err(not_found()));
        }
        work(ctx, &conn, &owner)
    })
    .await
    .map_err(failed(what))?
}

pub(super) fn known(app: &AppState) -> Known {
    Known {
        toolkits: choices(app.agent.toolkits())
            .map(|g| g.key.to_string())
            .collect(),
        connectors: app
            .agent
            .mcp()
            .connectors(app)
            .into_iter()
            .map(|c| c.spec.key.clone())
            .collect(),
    }
}

/// `GET /agent/api/bots`: the trader's bots, the built-in one, and the
/// toolkits a bot can be given.
pub async fn list(app: &Arc<AppState>, user: &str) -> std::result::Result<Value, Refusal> {
    let user = user.to_string();
    let (bots, builtin) = app
        .blocking(move |ctx| {
            let conn = ctx.sqlite.conn()?;
            Ok((store::list(&conn, &user)?, store::get(&conn, None, &user)?))
        })
        .await
        .map_err(|e| {
            tracing::error!("Agent bots could not be listed: {}", e);
            Refusal::new(503, "Could not read your bots. Try again.", None)
        })?;
    let toolkits: Vec<Value> = choices(app.agent.toolkits())
        .map(|g| json!({"key": g.key, "description": g.description}))
        .collect();
    Ok(json!({
        "status": "success",
        "data": bots.iter().map(Bot::to_json).collect::<Vec<_>>(),
        "builtin": builtin.map(|b| b.to_json()),
        "toolkits": toolkits,
    }))
}

/// `POST /agent/api/bots` (201). A new bot may not trade unless the request
/// says so.
pub async fn create(
    app: &Arc<AppState>,
    user: &str,
    values: Map<String, Value>,
) -> std::result::Result<Value, Refusal> {
    let (user, now) = (user.to_string(), app.now());
    let made = app
        .blocking(move |ctx| {
            let known = known(ctx);
            let conn = ctx.sqlite.conn()?;
            let tx = write_transaction(&conn)?;
            if store::count(&tx, &user)? >= MAX_BOTS {
                let full = format!("A user may have at most {} bots", MAX_BOTS);
                return Ok(Err(Refusal::bad_request(full)));
            }
            let mut bot = Bot::blank();
            if let Err(wrong) = checks::set(&tx, &mut bot, &values, &known)? {
                return Ok(Err(Refusal::bad_request(wrong)));
            }
            if bot.name.is_empty() {
                return Ok(Err(Refusal::bad_request("name is required")));
            }
            let bot = store::insert(&tx, &user, bot, now)?;
            tx.commit()?;
            Ok(Ok(bot))
        })
        .await
        .map_err(failed("Could not create the bot"))??;
    changed(app, made.sandbox).await;
    Ok(json!({"status": "success", "data": made.to_json()}))
}

/// `PATCH /agent/api/bots/{ref}`: change the fields the body names.
pub async fn update(
    app: &Arc<AppState>,
    user: &str,
    bot: &str,
    values: Map<String, Value>,
) -> std::result::Result<Value, Refusal> {
    let id = of_ref(bot)?;
    let (user, now) = (user.to_string(), app.now());
    let (before, after) = app
        .blocking(move |ctx| {
            let known = known(ctx);
            let conn = ctx.sqlite.conn()?;
            let tx = write_transaction(&conn)?;
            let (before, after) = match change(&tx, &known, &user, id, &values, now)? {
                Ok(changed) => changed,
                Err(refused) => return Ok(Err(refused)),
            };
            if before.archived && !after.archived {
                let owner = Owner { user, bot: id };
                routines::store::due_from_now(&tx, Some(&owner), now)?;
            }
            tx.commit()?;
            Ok(Ok((before, after)))
        })
        .await
        .map_err(failed("Could not update the bot"))??;
    changed(app, before.sandbox != after.sandbox).await;
    Ok(json!({"status": "success", "data": after.to_json()}))
}

/// Store what `values` sets of a bot, checked, and keep what changed, in the
/// caller's transaction. The bot before and after.
pub(super) fn change(
    tx: &Connection,
    known: &Known,
    user: &str,
    id: Option<i64>,
    values: &Map<String, Value>,
    now: DateTime<Utc>,
) -> Result<Kept<(Bot, Bot)>> {
    let Some(before) = store::get(tx, id, user)? else {
        return Ok(Err(not_found()));
    };
    let mut after = before.clone();
    if let Err(wrong) = checks::set(tx, &mut after, values, known)? {
        return Ok(Err(Refusal::bad_request(wrong)));
    }
    if id.is_none() {
        if after.archived {
            return Ok(Err(Refusal::new(409, BUILTIN_STAYS, None)));
        }
        after.position = before.position;
    }
    let after = store::save(tx, user, after, now)?;
    let told = history::changes(tx, &before, &after);
    store::record(tx, user, id, &told, now)?;
    if let Some(bot) = id.filter(|_| !setup::unfinished(&after)) {
        setup::store::is_over(tx, bot)?;
    }
    Ok(Ok((before, after)))
}

/// `GET /agent/api/bots/{ref}/changes`: what was changed in the bot and by
/// whom, the newest first, with earlier instructions to put back.
pub async fn changes(
    app: &Arc<AppState>,
    user: &str,
    bot: &str,
) -> std::result::Result<Value, Refusal> {
    let id = of_ref(bot)?;
    let user = user.to_string();
    let found = app
        .blocking(move |ctx| {
            let conn = ctx.sqlite.conn()?;
            if store::get(&conn, id, &user)?.is_none() {
                return Ok(None);
            }
            store::changes(&conn, &user, id).map(Some)
        })
        .await
        .map_err(failed("Could not read the bot's history"))?
        .ok_or_else(not_found)?;
    Ok(json!({"status": "success", "data": found}))
}

/// `DELETE /agent/api/bots/{ref}`: its chats stay, with the built-in bot, and
/// no order of its own waits in them any more.
pub async fn delete(
    app: &Arc<AppState>,
    user: &str,
    bot: &str,
) -> std::result::Result<Value, Refusal> {
    let Some(id) = of_ref(bot)? else {
        return Err(Refusal::new(409, BUILTIN_STAYS, None));
    };
    let (user, now) = (user.to_string(), app.now());
    let removed = app
        .blocking(move |ctx| store::delete(&*ctx.sqlite.conn()?, id, &user, now))
        .await
        .map_err(failed("Could not delete the bot"))?;
    let Some(waiting) = removed else {
        return Err(not_found());
    };
    follow_ups::bot_deleted(app, &waiting);
    events::routines_changed(app);
    events::inbox_changed(app);
    changed(app, true).await;
    Ok(json!({"status": "success", "message": "Bot deleted"}))
}

/// A bot was written: the pages read again and, when where a bot trades may
/// have changed, the sandbox engine starts or stops.
async fn changed(app: &Arc<AppState>, engine: bool) {
    events::bots_changed(app);
    if engine {
        AnalyzerService::follow_bots(app).await;
    }
}

/// Whether the sandbox engine has a bot to work for. One that cannot be read
/// counts: an engine with nothing to do costs little, and without it a
/// bot's resting orders in the sandbox are never filled.
pub fn needs_sandbox(app: &AppState) -> bool {
    app.sqlite
        .conn()
        .and_then(|conn| store::any_in_sandbox(&conn))
        .unwrap_or_else(|e| {
            tracing::error!("Could not read which bots trade in the sandbox: {}", e);
            true
        })
}

/// The bot of a turn, read once when it starts: the chat's own. `Err` when
/// it cannot be read or is gone; never the built-in one in its place.
pub fn of_turn(
    conn: &Connection,
    id: Option<i64>,
    user: &str,
) -> std::result::Result<Bot, Refusal> {
    match store::get(conn, id, user) {
        Ok(Some(bot)) => Ok(bot),
        Ok(None) => Err(unreadable(format!("bot {:?} of a chat is gone", id))),
        Err(e) => Err(unreadable(e)),
    }
}

/// The bot of a chat, for what is done in it without a turn; refused as a
/// turn is when it cannot be read.
pub async fn of_chat(
    app: &Arc<AppState>,
    chat: &Conversation,
) -> std::result::Result<Bot, Refusal> {
    let (id, user) = (chat.bot_id, chat.user_id.clone());
    app.blocking(move |ctx| Ok(of_turn(&*ctx.sqlite.conn()?, id, &user)))
        .await
        .map_err(unreadable)?
}

/// The bot a new chat is opened with (`bot_id` in the request), which has to
/// exist and answer.
pub fn for_new_chat(
    conn: &Connection,
    id: Option<i64>,
    user: &str,
) -> Result<std::result::Result<(), Refusal>> {
    Ok(match store::get(conn, id, user)? {
        Some(bot) => bot.refuse_archived(),
        None => Err(not_found()),
    })
}
