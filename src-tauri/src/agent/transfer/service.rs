//! What the routes of an export and an import call
//! (`/agent/api/transfer/*`, the web's `blueprints/agent_transfer.py`).
//!
//! A check and an import read the whole file again: the server keeps nothing
//! of an upload between them. One export, check or import runs at a time
//! ([`Turns`]), because one may hold a few hundred megabytes while it runs.

use super::assistant;
use super::choices::Choices;
use super::exporter::{self, Exported, Scope};
use super::importer::{self, Done};
use super::intake::{package_of, Upload};
use super::mask::{Masker, UNREADABLE};
use super::package::{Checked, Package, Stop};
use super::plan::{planned, Here};
use crate::agent::bots::of_ref;
use crate::agent::bots::service::not_found;
use crate::agent::bots::store::{exists, Owner};
use crate::agent::events;
use crate::agent::reply::Refusal;
use crate::services::analyzer_service::AnalyzerService;
use crate::state::AppState;
use serde_json::{json, Value};
use std::sync::Arc;
use tokio::sync::Semaphore;

const UNREAD: &str = "Could not read the agent's store. Try again.";
const NOT_EXPORTED: &str = "The agent could not be exported. Try again.";
const NOT_IMPORTED: &str = "The import could not be saved. Nothing was imported; try again.";
const CHANGED: &str = "Your agent changed since you read this review, so nothing was imported. Here is the review as it is now: read it, then import.";
const NO_REVIEW: &str = "Read the review of the file first, then import it.";

/// Lets one export, check or import run at a time. Work that runs keeps its
/// turn when the page that asked is gone, until it ends.
pub struct Turns(Arc<Semaphore>);

impl Default for Turns {
    fn default() -> Self {
        Turns(Arc::new(Semaphore::new(1)))
    }
}

type Answer<T> = std::result::Result<T, Refusal>;

fn refusal(stop: Stop, what: &'static str) -> Refusal {
    match stop {
        Stop::Refused(why) => Refusal::bad_request(why),
        Stop::Failed(e) => {
            tracing::error!("Moving the agent: {}: {}", what, e);
            Refusal::new(500, what, None)
        }
    }
}

/// Do one piece of work in its turn, on the blocking pool; `what` is the
/// sentence for a failure.
async fn in_turn<T: Send + 'static>(
    app: &Arc<AppState>,
    what: &'static str,
    work: impl FnOnce(&AppState, &Masker) -> Checked<T> + Send + 'static,
) -> Answer<T> {
    let turn = app.agent.transfers().0.clone().acquire_owned().await;
    let done = app
        .blocking(move |ctx| {
            let _turn = turn;
            let Some(masker) = Masker::read(ctx) else {
                return Ok(Err(Refusal::new(503, UNREADABLE, None)));
            };
            Ok(work(ctx, &masker).map_err(|stop| refusal(stop, what)))
        })
        .await;
    done.unwrap_or_else(|e| Err(refusal(Stop::Failed(e), what)))
}

/// The bot a request names, or none for all of them; 404 for one the trader
/// does not have.
async fn named(
    app: &Arc<AppState>,
    user: &str,
    raw: Option<String>,
) -> Answer<Option<Option<i64>>> {
    let Some(raw) = raw else { return Ok(None) };
    let bot = of_ref(&raw)?;
    let owner = Owner {
        user: user.to_string(),
        bot,
    };
    let there = app
        .blocking(move |ctx| exists(&*ctx.sqlite.conn()?, &owner))
        .await
        .map_err(|e| refusal(Stop::Failed(e), UNREAD))?;
    there.then_some(Some(bot)).ok_or_else(not_found)
}

/// `GET summary`: what an export would hold, counted, with the chats of one
/// bot when `bot` names one.
pub async fn summary(app: &Arc<AppState>, user: &str, bot: Option<String>) -> Answer<Value> {
    let bot = named(app, user, bot).await?;
    let user = user.to_string();
    let found = app
        .blocking(move |ctx| {
            let conn = ctx.sqlite.conn()?;
            Ok(exporter::summary(ctx, &conn, &user, bot).map_err(|stop| refusal(stop, UNREAD)))
        })
        .await
        .map_err(|e| refusal(Stop::Failed(e), UNREAD))??;
    Ok(json!({"status": "success", "data": found}))
}

/// `GET export`: the agent file, of all bots or of the one `bot` names.
pub async fn export(
    app: &Arc<AppState>,
    user: &str,
    bot: Option<String>,
    memory: bool,
    chats: bool,
) -> Answer<Exported> {
    let scope = Scope {
        bot: named(app, user, bot).await?,
        memory,
        chats,
    };
    let user = user.to_string();
    in_turn(app, NOT_EXPORTED, move |ctx, masker| {
        let conn = ctx.sqlite.conn()?;
        exporter::export(ctx, &conn, &user, scope, masker)
    })
    .await
}

/// `GET prompt`: what to paste into another assistant.
pub fn prompt() -> Value {
    json!({"status": "success", "data": {
        "prompt": assistant::prompt(),
        "format": assistant::FORMAT,
    }})
}

/// An upload and what the trader chose for it.
pub struct Asked {
    pub upload: Upload,
    /// As the request has them.
    pub choices: String,
}

fn read(ctx: &AppState, asked: Asked, masker: &Masker) -> Checked<(Package, Choices)> {
    let choices = Choices::parse(&asked.choices)?;
    Ok((package_of(asked.upload, masker, ctx.now())?, choices))
}

/// `POST check`: what importing the file would add, merge and skip. Nothing
/// is stored.
pub async fn check(app: &Arc<AppState>, user: &str, asked: Asked) -> Answer<Value> {
    let user = user.to_string();
    let review = in_turn(app, UNREAD, move |ctx, masker| {
        let (package, choices) = read(ctx, asked, masker)?;
        let conn = ctx.sqlite.conn()?;
        // One reading of the store, so the review is of one moment.
        let tx = conn.unchecked_transaction()?;
        let here = Here::read(ctx, &tx, &user, masker, &package.sha256)?;
        Ok(planned(&tx, &here, &package, &choices)?.to_json(&here))
    })
    .await?;
    Ok(json!({"status": "success", "data": review}))
}

/// `POST import`: all of it in one transaction, if what it comes to is still
/// the `review` the trader read.
pub async fn import(
    app: &Arc<AppState>,
    user: &str,
    asked: Asked,
    review: Option<String>,
) -> Answer<Value> {
    let review = review.ok_or_else(|| Refusal::bad_request(NO_REVIEW))?;
    let user = user.to_string();
    let done = in_turn(app, NOT_IMPORTED, move |ctx, masker| {
        let (package, choices) = read(ctx, asked, masker)?;
        let conn = ctx.sqlite.conn()?;
        let done = importer::run(ctx, &conn, &user, masker, (&package, &choices, &review))?;
        if matches!(done, Done::Imported { .. }) {
            ctx.agent.mcp().reload();
            tracing::info!("An agent file was imported ({})", package.kind.as_str());
        }
        Ok(done)
    })
    .await?;
    match done {
        Done::Changed(review) => Err(Refusal::new(409, CHANGED, Some(json!({"data": review})))),
        Done::Imported { told, sandbox } => {
            events::bots_changed(app);
            events::routines_changed(app);
            let bots = told["bots"].as_array().into_iter().flatten();
            for chat in bots.filter_map(|bot| bot["watch_chat"].as_i64()) {
                events::watches_changed(app, chat);
            }
            if sandbox {
                AnalyzerService::follow_bots(app).await;
            }
            Ok(json!({"status": "success", "data": told}))
        }
    }
}
