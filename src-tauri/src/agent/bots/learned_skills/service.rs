//! What the model's tool and the bot's sheet do with learned skills. Every
//! read and write is one piece of work on the blocking pool.

use super::plan::{planned, Action, Effect, Plan, Request};
use super::store::{self, Outcome};
use super::Skill;
use crate::agent::bots::lasting::{self, mark, Asker, Told, Why};
use crate::agent::bots::memory::service::revision;
use crate::agent::bots::memory::store::{Actor, Change};
use crate::agent::bots::memory::Refused;
use crate::agent::bots::service::{not_found, of_bot, Kept};
use crate::agent::bots::store::Owner;
use crate::agent::reply::Refusal;
use crate::db::sqlite::write_transaction;
use crate::error::Result;
use crate::state::AppState;
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use std::sync::Arc;

const UNREAD: &str = "Your skills cannot be read right now: tell the trader so.";
const UNSAVED: &str = "The skill could not be saved: tell the trader nothing changed.";

const MOVED: &str = "The skill changed since it was read";
const NOT_LATEST: &str = "Only the latest change can be undone";
const NO_CHANGE: &str = "That change is not in this bot's skill history";

/// What `request` makes of the bot's skills, where the trader has to be able
/// to read it.
fn made_of(
    conn: &Connection,
    asker: &Asker,
    request: &Request,
) -> Result<std::result::Result<Plan, Refused>> {
    let plan = planned(&store::list(conn, &asker.owner)?, request);
    Ok(match plan {
        Ok(Plan::Change(made)) if asker.waits(conn) => {
            made.effect.legible().map(|()| Plan::Change(made))
        }
        other => other,
    })
}

/// What the trader is asked before `request` is carried out
/// ([`lasting::question`]).
pub async fn asks(app: &Arc<AppState>, asker: Asker, request: Request) -> Option<(Effect, Why)> {
    lasting::question(app, asker, move |_, conn, asker| {
        Ok(match made_of(conn, asker, &request)? {
            Ok(Plan::Change(made)) => Some(made.effect),
            _ => None,
        })
    })
    .await
}

/// Carry out one `skill_manage` call.
pub async fn manage(
    app: &Arc<AppState>,
    asker: Asker,
    request: Request,
) -> std::result::Result<Told, Refused> {
    let unable = match request.action {
        Action::Read => UNREAD,
        _ => UNSAVED,
    };
    app.blocking(move |ctx| {
        let conn = ctx.sqlite.conn()?;
        if request.action == Action::Read {
            return Ok(made_of(&conn, &asker, &request)?.map(|plan| match plan {
                Plan::Told(reply) => only(reply),
                Plan::Change(made) => only(made.reply),
            }));
        }
        write(ctx, &conn, &asker, &request)
    })
    .await
    .unwrap_or_else(|e| {
        tracing::error!("An agent bot's skills could not be read or saved: {}", e);
        Err(Refused::new(unable))
    })
}

/// An answer with nothing stored.
fn only(reply: String) -> Told {
    Told {
        reply,
        notice: None,
    }
}

/// The skills are read and written in one transaction, so nothing comes
/// between (the web tries again instead).
fn write(
    app: &AppState,
    conn: &Connection,
    asker: &Asker,
    request: &Request,
) -> Result<std::result::Result<Told, Refused>> {
    let tx = write_transaction(conn)?;
    let made = match made_of(&tx, asker, request)? {
        Ok(Plan::Change(made)) => made,
        Ok(Plan::Told(reply)) => return Ok(Ok(only(reply))),
        Err(refused) => return Ok(Err(refused)),
    };
    if let Err(refused) = asker.may_store(&tx, &mark(&made.effect)) {
        return Ok(Err(refused));
    }
    let notice = Some(format!("Its skills changed. {}", made.summary));
    let change = Change {
        actor: Actor::Bot,
        summary: made.summary,
        conversation_id: asker.conversation,
    };
    let (name, after) = (&made.effect.name, made.effect.after.as_ref());
    let outcome = store::write_in(
        &tx,
        &asker.owner,
        name,
        after,
        made.revision,
        &change,
        app.now(),
    )?;
    let reply = match outcome {
        Outcome::Saved => made.reply,
        Outcome::SavedOff => format!(
            "{} It starts off: the trader switched off the skill of this name you deleted. Tell them they can turn it on in your Skills settings.",
            made.reply
        ),
        Outcome::NoBot => {
            return Ok(Err(Refused::new(
                "This bot was deleted, and its skills with it: tell the trader nothing was saved.",
            )))
        }
        // The skills were read in this transaction, so nothing came between.
        other => {
            tracing::error!("An agent bot's skill was not saved: {:?}", other);
            return Ok(Err(Refused::new(UNSAVED)));
        }
    };
    tx.commit()?;
    Ok(Ok(Told { reply, notice }))
}

fn listing(conn: &Connection, owner: &Owner) -> Result<Value> {
    let one = |skill: Skill| {
        json!({
            "name": skill.name,
            "description": skill.rules.description,
            "body": skill.rules.body,
            "revision": skill.revision,
            "enabled": skill.enabled,
        })
    };
    let skills: Vec<Value> = store::list(conn, owner)?.into_iter().map(one).collect();
    Ok(json!({"status": "success", "data": skills}))
}

/// The skills as they now are, or why nothing was stored.
fn answered(conn: &Connection, owner: &Owner, outcome: Outcome) -> Result<Kept<Value>> {
    Ok(match outcome {
        Outcome::Saved | Outcome::SavedOff => Ok(listing(conn, owner)?),
        Outcome::Moved => Err(Refusal::new(409, MOVED, None)),
        Outcome::NotLatest => Err(Refusal::new(409, NOT_LATEST, None)),
        Outcome::NoChange => Err(Refusal::new(404, NO_CHANGE, None)),
        Outcome::NoBot => Err(not_found()),
    })
}

/// `GET /agent/api/bots/{ref}/skills`.
pub async fn show(app: &Arc<AppState>, user: &str, bot: &str) -> Kept<Value> {
    of_bot(
        app,
        user,
        bot,
        "Could not read the skills",
        |_, conn, owner| Ok(Ok(listing(conn, owner)?)),
    )
    .await
}

/// `PATCH /agent/api/bots/{ref}/skills/{name}`: turn a skill on or off.
pub async fn switch(
    app: &Arc<AppState>,
    user: &str,
    bot: &str,
    name: String,
    body: Map<String, Value>,
) -> Kept<Value> {
    let enabled = body
        .get("enabled")
        .and_then(Value::as_bool)
        .ok_or_else(|| Refusal::bad_request("enabled must be true or false"))?;
    of_bot(
        app,
        user,
        bot,
        "Could not switch the skill",
        move |_, conn, owner| {
            Ok(match store::switch(conn, owner, &name, enabled)? {
                true => Ok(listing(conn, owner)?),
                false => Err(Refusal::new(
                    404,
                    "This bot has no skill with that name",
                    None,
                )),
            })
        },
    )
    .await
}

/// `DELETE /agent/api/bots/{ref}/skills/{name}`, at the revision the trader
/// saw.
pub async fn remove(
    app: &Arc<AppState>,
    user: &str,
    bot: &str,
    name: String,
    body: Map<String, Value>,
) -> Kept<Value> {
    let from = revision(&body, "skill", 1)?;
    of_bot(
        app,
        user,
        bot,
        "Could not save the skill",
        move |ctx, conn, owner| {
            let change = Change {
                actor: Actor::Person,
                summary: format!("Deleted {}", name),
                conversation_id: None,
            };
            let outcome = store::write(conn, owner, &name, None, from, &change, ctx.now())?;
            answered(conn, owner, outcome)
        },
    )
    .await
}

/// `GET /agent/api/bots/{ref}/skills/changes`.
pub async fn changes(app: &Arc<AppState>, user: &str, bot: &str) -> Kept<Value> {
    of_bot(
        app,
        user,
        bot,
        "Could not read the skills' history",
        |_, conn, owner| {
            let found = store::changes(conn, owner)?;
            Ok(Ok(json!({"status": "success", "data": found})))
        },
    )
    .await
}

/// `POST /agent/api/bots/{ref}/skills/changes/{change}/undo`.
pub async fn undo(app: &Arc<AppState>, user: &str, bot: &str, change: i64) -> Kept<Value> {
    of_bot(
        app,
        user,
        bot,
        "Could not undo the change",
        move |ctx, conn, owner| {
            let outcome = store::undo(conn, owner, change, ctx.now())?;
            answered(conn, owner, outcome)
        },
    )
    .await
}
