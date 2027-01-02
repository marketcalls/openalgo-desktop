//! What the model's tools and the bot's sheet do with a memory. Every read
//! and write is one piece of work on the blocking pool.

use super::notes::{self, applied, Effect, Request, When, Written};
use super::search::{self, Recalled, MAX_CHARS};
use super::store::{self, Actor, Change, Outcome};
use super::text::{filled_lines, mask, quoted};
use super::{Refused, State, MAX_BYTES, MAX_LINES};
use crate::agent::bots::lasting::{self, mark, Asker, Told, Why};
use crate::agent::bots::service::{of_bot, Kept};
use crate::agent::conversations::store::get_conversation;
use crate::agent::reply::Refusal;
use crate::db::sqlite::write_transaction;
use crate::error::Result;
use crate::state::AppState;
use chrono::NaiveDate;
use rusqlite::{Connection, Transaction};
use serde_json::{json, Map, Value};
use std::sync::Arc;

/// What the model is told when its change could not be stored.
const UNSAVED: &str = "Your memory could not be saved: tell the trader nothing was saved.";

const MOVED: &str = "The memory changed since it was read";
const NOT_LATEST: &str = "Only the latest change can be undone";
const NO_CHANGE: &str = "That change is not in this memory's history";

/// The day the notes are read and written for.
pub fn today(app: &AppState) -> NaiveDate {
    app.now()
        .with_timezone(&chrono_tz::Asia::Kolkata)
        .date_naive()
}

/// What the trader is asked before `request` is carried out
/// ([`lasting::question`]).
pub async fn asks(app: &Arc<AppState>, asker: Asker, request: Request) -> Option<(Effect, Why)> {
    lasting::question(app, asker, move |ctx, conn, asker| {
        let memory = store::read(conn, &asker.owner)?;
        let written = made_of(ctx, conn, asker, &memory, &request)?;
        Ok(written.ok().filter(|w| w.state.is_some()).map(|w| w.effect))
    })
    .await
}

/// What `request` makes of `memory`, in the chat it is asked in.
fn made_of(
    app: &AppState,
    conn: &Connection,
    asker: &Asker,
    memory: &State,
    request: &Request,
) -> Result<std::result::Result<Written, Refused>> {
    let title = match asker.conversation {
        Some(id) => get_conversation(conn, id, &asker.owner.user)?.and_then(|c| c.title),
        None => None,
    };
    let when = When {
        today: today(app),
        chat: title.as_deref().filter(|t| !t.trim().is_empty()),
    };
    let written = applied(memory, request, when);
    if !asker.waits(conn) {
        return Ok(written);
    }
    Ok(written.and_then(|w| w.effect.legible().map(|()| w)))
}

/// Make one change of the model's.
pub async fn update(
    app: &Arc<AppState>,
    asker: Asker,
    request: Request,
) -> std::result::Result<Told, Refused> {
    app.blocking(move |ctx| {
        let conn = ctx.sqlite.conn()?;
        update_now(ctx, &conn, &asker, &request)
    })
    .await
    .unwrap_or_else(|e| {
        tracing::error!("An agent bot's memory could not be saved: {}", e);
        Err(Refused::new(UNSAVED))
    })
}

/// The memory is read and written in one transaction, so two answers of the
/// bot that save at once both keep their fact (the web tries again instead).
fn update_now(
    app: &AppState,
    conn: &Connection,
    asker: &Asker,
    request: &Request,
) -> Result<std::result::Result<Told, Refused>> {
    let tx = write_transaction(conn)?;
    let told = update_in(app, &tx, asker, request)?;
    tx.commit()?;
    Ok(told)
}

/// Make one change in an open transaction; a refusal has changed nothing.
pub fn update_in(
    app: &AppState,
    tx: &Transaction<'_>,
    asker: &Asker,
    request: &Request,
) -> Result<std::result::Result<Told, Refused>> {
    let before = store::read(tx, &asker.owner)?;
    let written = match made_of(app, tx, asker, &before, request)? {
        Ok(written) => written,
        Err(refused) => return Ok(Err(refused)),
    };
    let Some(state) = written.state else {
        return Ok(Ok(Told {
            reply: written.reply,
            notice: None,
        }));
    };
    if let Err(refused) = asker.may_store(tx, &mark(&written.effect)) {
        return Ok(Err(refused));
    }
    let told = Told {
        reply: written.reply,
        notice: Some(format!("Its memory changed. {}", mask(&written.summary))),
    };
    let change = Change {
        actor: Actor::Bot,
        summary: written.summary,
        conversation_id: asker.conversation,
    };
    Ok(
        match store::write_in(tx, &asker.owner, &state, &change, app.now())? {
            Outcome::Saved(_) => Ok(told),
            Outcome::NoBot => Err(Refused::new(
                "This bot was deleted, and its memory with it: tell the trader nothing was saved.",
            )),
            // The memory was read in this transaction, so nothing came between.
            other => {
                tracing::error!("An agent bot's memory was not saved: {:?}", other);
                Err(Refused::new(UNSAVED))
            }
        },
    )
}

/// Search the bot's other chats and its archive.
pub async fn recall(
    app: &Arc<AppState>,
    asker: Asker,
    query: String,
) -> std::result::Result<Recalled, Refused> {
    app.blocking(move |ctx| {
        let conn = ctx.sqlite.conn()?;
        search::search(
            &conn,
            &asker.owner,
            &query,
            asker.conversation,
            today(ctx),
            MAX_CHARS,
        )
    })
    .await
    .unwrap_or_else(|e| {
        tracing::error!("An agent bot's memory could not be searched: {}", e);
        Err(Refused::new(
            "The memory could not be read just now. Try once more.",
        ))
    })
}

fn payload(state: &State) -> Value {
    json!({"status": "success", "data": {
        "notes": state.notes,
        "revision": state.revision,
        "lines": filled_lines(&state.notes).len(),
        "bytes": state.notes.len(),
        "archived": filled_lines(&state.archive).len(),
        "forgotten": notes::forgotten(state),
        "max_lines": MAX_LINES,
        "max_bytes": MAX_BYTES,
    }})
}

/// The stored memory, or why it was not stored.
fn answered(outcome: Outcome) -> Kept<Value> {
    match outcome {
        Outcome::Saved(state) => Ok(payload(&state)),
        Outcome::Moved => Err(Refusal::new(409, MOVED, None)),
        Outcome::NotLatest => Err(Refusal::new(409, NOT_LATEST, None)),
        Outcome::NoChange => Err(Refusal::new(404, NO_CHANGE, None)),
        Outcome::NoBot => Err(crate::agent::bots::service::not_found()),
    }
}

/// The revision a request was made from, `least` or more.
pub(crate) fn revision(body: &Map<String, Value>, what: &str, least: i64) -> Kept<i64> {
    body.get("revision")
        .and_then(Value::as_i64)
        .filter(|n| *n >= least)
        .ok_or_else(|| {
            Refusal::bad_request(format!(
                "revision must be the revision the {} was read at",
                what
            ))
        })
}

/// `GET /agent/api/bots/{ref}/memory`.
pub async fn show(app: &Arc<AppState>, user: &str, bot: &str) -> Kept<Value> {
    of_bot(
        app,
        user,
        bot,
        "Could not read the memory",
        |_, conn, owner| Ok(Ok(payload(&store::read(conn, owner)?))),
    )
    .await
}

/// `PUT /agent/api/bots/{ref}/memory`: the trader's own text in place of
/// the notes, if nothing changed them since they were read. `forgotten`, when
/// it is sent, drops phrases, so searches find them again.
pub async fn edit(
    app: &Arc<AppState>,
    user: &str,
    bot: &str,
    body: Map<String, Value>,
) -> Kept<Value> {
    let from = revision(&body, "memory", 0)?;
    let typed = body
        .get("notes")
        .and_then(Value::as_str)
        .ok_or_else(|| Refusal::bad_request("notes must be text"))?;
    let typed = notes::person_edit(typed).map_err(|r| Refusal::bad_request(r.0))?;
    let kept: Option<Vec<String>> = match body.get("forgotten") {
        None => None,
        Some(list) => Some(
            serde_json::from_value(list.clone())
                .map_err(|_| Refusal::bad_request("forgotten must be a list of phrases."))?,
        ),
    };
    of_bot(
        app,
        user,
        bot,
        "Could not save the memory",
        move |ctx, conn, owner| {
            let current = store::read(conn, owner)?;
            let (forgotten, dropped) = match kept {
                None => (current.forgotten.clone(), Vec::new()),
                Some(kept) => match notes::person_forgotten(&current, &kept) {
                    Ok(split) => split,
                    Err(refused) => return Ok(Err(Refusal::bad_request(refused.0))),
                },
            };
            let only_remembered = !dropped.is_empty() && typed == current.notes;
            let summary = if only_remembered {
                let phrases: Vec<String> = dropped.iter().map(|p| quoted(p)).collect();
                format!("Stopped forgetting {}", phrases.join(", "))
            } else {
                "Edited by you".to_string()
            };
            let state = State {
                notes: typed,
                forgotten,
                archive: current.archive,
                revision: from,
            };
            let change = Change {
                actor: Actor::Person,
                summary,
                conversation_id: None,
            };
            Ok(answered(store::write(
                conn,
                owner,
                &state,
                &change,
                ctx.now(),
            )?))
        },
    )
    .await
}

/// `GET /agent/api/bots/{ref}/memory/changes`.
pub async fn changes(app: &Arc<AppState>, user: &str, bot: &str) -> Kept<Value> {
    of_bot(
        app,
        user,
        bot,
        "Could not read the memory's history",
        |_, conn, owner| {
            let found = store::changes(conn, owner)?;
            Ok(Ok(json!({"status": "success", "data": found})))
        },
    )
    .await
}

/// `DELETE /agent/api/bots/{ref}/memory/changes` (not on the web): what the
/// bot was told to forget leaves the list of its changes too.
pub async fn clear_changes(app: &Arc<AppState>, user: &str, bot: &str) -> Kept<Value> {
    of_bot(
        app,
        user,
        bot,
        "Could not clear the memory's history",
        |_, conn, owner| {
            store::clear_changes(conn, owner)?;
            Ok(Ok(json!({"status": "success", "data": []})))
        },
    )
    .await
}

/// `POST /agent/api/bots/{ref}/memory/changes/{change}/undo`.
pub async fn undo(
    app: &Arc<AppState>,
    user: &str,
    bot: &str,
    change: i64,
    body: Map<String, Value>,
) -> Kept<Value> {
    let from = revision(&body, "memory", 0)?;
    of_bot(
        app,
        user,
        bot,
        "Could not undo the change",
        move |ctx, conn, owner| Ok(answered(store::undo(conn, owner, change, from, ctx.now())?)),
    )
    .await
}
