//! What the trader does with check-backs: the strip above a chat's message
//! box lists them, cancels one and ticks where its answer also goes; a bot's
//! page pauses them (the web's check-back routes).

use super::store::{self, Bots, CheckBack};
use super::{ENDED, NOT_FOUND};
use crate::agent::also_send::{self, SendTo};
use crate::agent::bots;
use crate::agent::conversations::store::get_conversation;
use crate::agent::events;
use crate::agent::reply::{Refusal, NOT_FOUND as NO_CHAT};
use crate::error::Result as Stored;
use crate::state::AppState;
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use std::sync::Arc;

type Reply<T> = Result<T, Refusal>;

const UNREADABLE: &str = "Could not read the check-backs";
const UNREADABLE_LIST: &str = "Could not read the check-backs. Reload the page to try again.";
const NOT_CANCELLED: &str = "Could not cancel the check-back";
const NOT_CHANGED: &str = "Could not change the check-back. Try again.";
const SEND_TO_MISSING: &str = "send_to is required: the channels to also send to, or [] for none.";
const PAUSED_MISSING: &str = "paused must be true or false.";

/// Work on the trader's rows, on the blocking pool; `failed` is the sentence
/// for a database that could not be read or written.
pub(crate) async fn on_rows<T: Send + 'static>(
    app: &Arc<AppState>,
    failed: &'static str,
    work: impl FnOnce(&AppState, &Connection) -> Stored<Reply<T>> + Send + 'static,
) -> Reply<T> {
    let done = app.blocking(move |ctx| work(ctx, &*ctx.sqlite.conn()?));
    done.await.unwrap_or_else(|e| {
        tracing::error!("{}: {}", failed, e);
        Err(Refusal::new(500, failed, None))
    })
}

pub(crate) fn input(why: impl Into<String>) -> Refusal {
    Refusal::new(400, why, Some(json!({"kind": "input"})))
}

pub(crate) fn listed(rows: Vec<Value>) -> Value {
    json!({"status": "success", "data": rows})
}

/// Refused where the chat is not the trader's.
pub(crate) fn their_chat(conn: &Connection, chat: i64, user: &str) -> Stored<Reply<()>> {
    Ok(match get_conversation(conn, chat, user)? {
        Some(_) => Ok(()),
        None => Err(Refusal::new(404, NO_CHAT, None)),
    })
}

/// The bots `bot` names: `all`, or one as its own pages name it.
pub(crate) fn bots_of(conn: &Connection, user: &str, bot: &str) -> Stored<Reply<Bots>> {
    if bot == "all" {
        return Ok(Ok(Bots::Every));
    }
    let id = match bots::of_ref(bot) {
        Ok(id) => id,
        Err(refused) => return Ok(Err(refused)),
    };
    Ok(match bots::store::get(conn, id, user)? {
        Some(_) => Ok(Bots::One(id)),
        None => Err(bots::service::not_found()),
    })
}

/// `send_to` of a body, which has to be there.
pub(crate) fn send_to_of(body: &Map<String, Value>) -> Reply<Value> {
    body.get("send_to")
        .cloned()
        .ok_or_else(|| input(SEND_TO_MISSING))
}

/// `{"paused": bool}` of a body.
pub(crate) fn paused_of(body: &Map<String, Value>) -> Reply<bool> {
    body.get("paused")
        .and_then(Value::as_bool)
        .ok_or_else(|| input(PAUSED_MISSING))
}

/// `GET /conversations/{id}/check-backs`: what is to come, and what failed.
pub async fn of_chat(app: &Arc<AppState>, user: &str, chat: i64) -> Reply<Value> {
    let user = user.to_string();
    let rows = on_rows(app, UNREADABLE, move |_, conn| {
        if let Err(refused) = their_chat(conn, chat, &user)? {
            return Ok(Err(refused));
        }
        Ok(Ok(store::of_chat(conn, chat, &user)?))
    });
    Ok(listed(rows.await?.iter().map(CheckBack::to_json).collect()))
}

/// `GET /bots/{bot}/check-backs`: what is to come of a bot, or of every one.
pub async fn of_bot(app: &Arc<AppState>, user: &str, bot: &str) -> Reply<Value> {
    let (user, bot) = (user.to_string(), bot.to_string());
    let rows = on_rows(app, UNREADABLE_LIST, move |_, conn| {
        Ok(match bots_of(conn, &user, &bot)? {
            Ok(bots) => Ok(store::to_come(conn, &user, bots)?),
            Err(refused) => Err(refused),
        })
    });
    Ok(listed(rows.await?.iter().map(CheckBack::to_json).collect()))
}

/// `DELETE /conversations/{id}/check-backs/{row}`: cancel one to come, or
/// clear one that failed.
pub async fn cancel(app: &Arc<AppState>, user: &str, chat: i64, row: i64) -> Reply<Value> {
    let user = user.to_string();
    let done = on_rows(app, NOT_CANCELLED, move |ctx, conn| {
        Ok(Ok(store::cancel(conn, row, chat, &user, ctx.now())?))
    });
    if !done.await? {
        return Err(Refusal::new(404, NOT_FOUND, None));
    }
    events::check_backs_changed(app, chat);
    Ok(json!({"status": "success"}))
}

/// `PATCH /conversations/{id}/check-backs/{row}` `{"send_to": [...]}`: the
/// trader's own tick of where its answer also goes.
pub async fn change_send_to(
    app: &Arc<AppState>,
    user: &str,
    chat: i64,
    row: i64,
    body: &Map<String, Value>,
) -> Reply<Value> {
    let named = send_to_of(body)?;
    let user = user.to_string();
    let changed = on_rows(app, NOT_CHANGED, move |ctx, conn| {
        let found = store::get(conn, row, &user)?.filter(|found| found.conversation == chat);
        let Some(found) = found else {
            return Ok(Err(Refusal::new(404, NOT_FOUND, None)));
        };
        let chosen = match SendTo::chosen(ctx, &named, &found.set_with.to)? {
            Ok(chosen) => chosen,
            Err(why) => return Ok(Err(input(why))),
        };
        Ok(if store::change_send_to(conn, row, chat, &user, &chosen)? {
            Ok(chosen)
        } else {
            Err(Refusal::new(404, NOT_FOUND, None))
        })
    });
    let chosen = changed.await?;
    events::check_backs_changed(app, chat);
    Ok(json!({"status": "success", "data": {"send_to": chosen.names()}}))
}

/// `PATCH /check-backs/{row}` `{"paused": bool}`.
pub async fn set_paused(
    app: &Arc<AppState>,
    user: &str,
    row: i64,
    body: &Map<String, Value>,
) -> Reply<Value> {
    let paused = paused_of(body)?;
    let user = user.to_string();
    let changed = on_rows(app, NOT_CHANGED, move |ctx, conn| {
        let Some(found) = store::set_paused(conn, row, &user, paused, ctx.now())? else {
            return Ok(Err(Refusal::new(404, NOT_FOUND, None)));
        };
        Ok(if store::TO_COME.contains(&found.status.as_str()) {
            Ok(found)
        } else {
            Err(Refusal::new(409, ENDED, None))
        })
    });
    let found = changed.await?;
    events::check_backs_changed(app, found.conversation);
    if !paused {
        // Its time may have passed meanwhile.
        app.agent.unattended().ring();
    }
    Ok(json!({"status": "success", "data": found.to_json()}))
}

/// `GET /routines/send-to`: the channels "Also send to" offers.
pub async fn channels(app: &Arc<AppState>) -> Reply<Value> {
    let failed = "Could not read which alert channels are set up. Try again.";
    let names = on_rows(app, failed, |ctx, _| Ok(Ok(also_send::set_up(ctx)?)));
    Ok(json!({"status": "success", "data": names.await?}))
}
