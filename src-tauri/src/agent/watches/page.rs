//! What the trader does with watches: the strip above a chat's message box
//! lists them, cancels one and ticks where its answer also goes; a bot's page
//! pauses them (the web's watch routes).

use super::store::{self, Target, Watch};
use super::{ENDED, NOT_FOUND};
use crate::agent::also_send::SendTo;
use crate::agent::check_backs::page::{
    bots_of, input, listed, on_rows, paused_of, send_to_of, their_chat,
};
use crate::agent::events;
use crate::agent::reply::Refusal;
use crate::state::AppState;
use serde_json::{json, Map, Value};
use std::sync::Arc;

type Reply<T> = Result<T, Refusal>;

const UNREADABLE: &str = "Could not read the watches";
const UNREADABLE_LIST: &str = "Could not read the watches. Reload the page to try again.";
const NOT_CANCELLED: &str = "Could not cancel the watch";
const NOT_CHANGED: &str = "Could not change the watch. Try again.";

/// A watch of `chat` was changed: its page reads it again, and so does what
/// follows the prices.
fn changed(app: &Arc<AppState>, chat: i64) {
    events::watches_changed(app, chat);
    app.agent.watches().changed();
}

/// `GET /conversations/{id}/watches`: what is on, and what expired.
pub async fn of_chat(app: &Arc<AppState>, user: &str, chat: i64) -> Reply<Value> {
    let user = user.to_string();
    let rows = on_rows(app, UNREADABLE, move |_, conn| {
        if let Err(refused) = their_chat(conn, chat, &user)? {
            return Ok(Err(refused));
        }
        Ok(Ok(store::of_chat(conn, chat, &user)?))
    });
    Ok(listed(rows.await?.iter().map(Watch::to_json).collect()))
}

/// `GET /bots/{bot}/watches`: what is on of a bot, or of every one.
pub async fn of_bot(app: &Arc<AppState>, user: &str, bot: &str) -> Reply<Value> {
    let (user, bot) = (user.to_string(), bot.to_string());
    let rows = on_rows(app, UNREADABLE_LIST, move |_, conn| {
        Ok(match bots_of(conn, &user, &bot)? {
            Ok(bots) => Ok(store::on(conn, &user, bots)?),
            Err(refused) => Err(refused),
        })
    });
    Ok(listed(rows.await?.iter().map(Watch::to_json).collect()))
}

/// `DELETE /conversations/{id}/watches/{row}`: stop one, or clear one that
/// expired.
pub async fn cancel(app: &Arc<AppState>, user: &str, chat: i64, row: i64) -> Reply<Value> {
    let user = user.to_string();
    let done = on_rows(app, NOT_CANCELLED, move |ctx, conn| {
        Ok(Ok(store::cancel(conn, row, chat, &user, ctx.now())?))
    });
    if !done.await? {
        return Err(Refusal::new(404, NOT_FOUND, None));
    }
    changed(app, chat);
    Ok(json!({"status": "success"}))
}

/// `PATCH /conversations/{id}/watches/{row}` `{"send_to": [...]}`: the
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
    let chosen = on_rows(app, NOT_CHANGED, move |ctx, conn| {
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
    let chosen = chosen.await?;
    events::watches_changed(app, chat);
    Ok(json!({"status": "success", "data": {"send_to": chosen.names()}}))
}

/// `PATCH /watches/{row}` `{"paused": bool}`.
pub async fn set_paused(
    app: &Arc<AppState>,
    user: &str,
    row: i64,
    body: &Map<String, Value>,
) -> Reply<Value> {
    let paused = paused_of(body)?;
    let user = user.to_string();
    let found = on_rows(app, NOT_CHANGED, move |_, conn| {
        let Some(found) = store::set_paused(conn, row, &user, paused)? else {
            return Ok(Err(Refusal::new(404, NOT_FOUND, None)));
        };
        Ok(if found.is_on() {
            Ok(found)
        } else {
            Err(Refusal::new(409, ENDED, None))
        })
    });
    let found = found.await?;
    changed(app, found.conversation);
    if !paused && matches!(found.target, Target::Order(_)) {
        // The order may have ended meanwhile.
        app.agent.watches().orders.read_again();
    }
    Ok(json!({"status": "success", "data": found.to_json()}))
}
