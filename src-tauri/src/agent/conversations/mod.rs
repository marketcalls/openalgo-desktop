//! Conversations, messages and the runs behind them (the web's
//! `database/agent_db.py` conversation part, agno's session store, and the
//! conversation routes of `blueprints/agent.py`).
//!
//! - [`store`]: the tables and their SQL (migrations `097_agent_core` and
//!   `117_agent_chat_identity`), and the chats begun beside the chart
//!   ([`store::beside_chart`]).
//! - [`search`]: finding a question or an answer in past chats.
//! - The functions here are what the routes call: each reads its query or
//!   body, runs the store on the blocking pool and answers the web's shape.

pub mod search;
pub mod store;

use crate::agent::bots;
use crate::agent::chat::{self, Caller};
use crate::agent::contract::tool::Surface;
use crate::agent::engines::{pins, rows};
use crate::agent::follow_ups;
use crate::agent::inbox;
use crate::agent::models;
use crate::agent::reply::{Refusal, NOT_FOUND};
use crate::agent::unattended::ties;
use crate::db::sqlite::write_transaction;
use crate::state::AppState;
use serde_json::{json, Map, Value};
use std::sync::Arc;
use store::beside_chart::OPENED_BESIDE_CHART;
use store::OfBot;

/// Messages a conversation answers with, newest kept (the web's
/// `list_messages` limit).
pub const MAX_MESSAGES: i64 = 500;

/// The most messages it answers with when the page asks for an older one (the
/// web's `MAX_MESSAGES_THROUGH`).
pub const MAX_MESSAGES_THROUGH: i64 = 5000;

/// The surfaces a conversation may belong to.
pub const SURFACES: [&str; 3] = ["chat", "chart", "voice"];

/// Why a message above an automation's report cannot be asked again (the web's
/// `REPORT_KEPT`).
const REPORT_KEPT: &str =
    "An automation's report was written into this chat after that message, and reports are \
     never removed. Reload the chat, then try again from a message after the report.";

fn surface_error() -> Refusal {
    Refusal::bad_request("surface must be one of: chat, chart, voice")
}

fn failed(what: &'static str) -> impl Fn(crate::error::AppError) -> Refusal {
    move |e| {
        tracing::error!("Agent conversations: {} failed: {}", what, e);
        Refusal::new(500, what, None)
    }
}

/// The surfaces a listing names, `chat,voice`; every one when it names none.
fn surfaces_of(asked: Option<&str>) -> Result<Vec<String>, Refusal> {
    let surfaces: Vec<String> = asked
        .unwrap_or("")
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    if surfaces.iter().any(|s| !SURFACES.contains(&s.as_str())) {
        return Err(surface_error());
    }
    Ok(surfaces)
}

fn limit_of(asked: Option<&str>, usual: i64, most: i64) -> Result<i64, Refusal> {
    let Some(raw) = asked else {
        return Ok(usual);
    };
    raw.trim()
        .parse::<i64>()
        .map(|n| n.clamp(1, most))
        .map_err(|_| Refusal::bad_request("limit must be a whole number"))
}

/// Whose chats a listing names: one bot's (`bot_id`, its id or `builtin`),
/// or every bot's.
fn bot_of(asked: Option<&str>) -> Result<OfBot, Refusal> {
    let asked = asked.unwrap_or("").trim();
    if asked.is_empty() {
        return Ok(OfBot::Any);
    }
    bots::of_ref(asked)
        .map(OfBot::One)
        .map_err(|_| Refusal::bad_request("bot_id must be a bot's id or builtin"))
}

/// Which chats a listing names, as its query does.
#[derive(Debug, Clone, Copy, Default)]
pub struct Listed<'a> {
    pub surface: Option<&'a str>,
    pub bot: Option<&'a str>,
    /// Only those begun there: `trading` is the panel beside the chart.
    pub opened_on: Option<&'a str>,
    pub limit: Option<&'a str>,
}

/// `GET /agent/api/conversations?surface=chat,voice&bot_id=builtin&limit=100`,
/// and `opened_on=trading` for those begun beside the chart.
pub async fn list(app: &Arc<AppState>, user: &str, which: Listed<'_>) -> Result<Value, Refusal> {
    let surfaces = surfaces_of(which.surface)?;
    let bot = bot_of(which.bot)?;
    if which.opened_on.is_some_and(|at| at != OPENED_BESIDE_CHART) {
        return Err(Refusal::bad_request("opened_on must be one of: trading"));
    }
    let opened_on = which.opened_on.map(str::to_string);
    let limit = limit_of(which.limit, 100, 200)?;
    let user = user.to_string();
    let (rows, waiting) = app
        .blocking(move |ctx| {
            let conn = ctx.sqlite.conn()?;
            let rows = store::list_conversations(
                &conn,
                &user,
                &surfaces,
                bot,
                opened_on.as_deref(),
                limit,
            )?;
            Ok((rows, follow_ups::store::counts(&conn)?))
        })
        .await
        // The web answers an empty list when the read fails.
        .unwrap_or_else(|e| {
            tracing::error!("Could not list agent conversations: {}", e);
            Default::default()
        });
    let running = app.agent.runs().running_ids();
    let rows: Vec<Value> = rows
        .iter()
        .map(|c| {
            let mut row = shown(c, running.contains(&c.id));
            row["queued"] = json!(waiting.get(&c.id).copied().unwrap_or(0));
            row
        })
        .collect();
    Ok(json!({"status": "success", "data": rows}))
}

/// `GET /agent/api/conversations/search?q=nifty&surface=chat,voice&limit=40`:
/// the questions and answers that contain `q`, newest first. A search that
/// could not be made says so (the web answers with nothing found).
pub async fn search(
    app: &Arc<AppState>,
    user: &str,
    asked: &str,
    surface: Option<&str>,
    limit: Option<&str>,
) -> Result<Value, Refusal> {
    let surfaces = surfaces_of(surface)?;
    let limit = limit_of(limit, search::LIMIT, search::MAX_LIMIT)?;
    let (user, asked) = (user.to_string(), asked.to_string());
    let hits = app
        .blocking(move |ctx| search::search(&*ctx.sqlite.conn()?, &user, &asked, &surfaces, limit))
        .await
        .map_err(failed(
            "Could not search your chats. Try again in a moment.",
        ))?;
    Ok(json!({"status": "success", "data": hits}))
}

/// A conversation as the page reads it: whether it is answering now.
fn shown(c: &store::Conversation, running: bool) -> Value {
    let mut row = c.to_json();
    row["running"] = Value::Bool(running);
    row
}

/// What a chat of a bot other than the built-in one is told on a surface
/// that is the built-in bot's (the web's `TRADING_PANEL_BOT`).
pub const TRADING_PANEL_BOT: &str = "The agent panel on the Charts page is the OpenAlgo bot. Open this chat on the Agent page to ask its own bot.";

/// What a chat begun on the Agent page is told beside the chart (the web's
/// `NOT_A_PANEL_CHAT`).
pub const NOT_A_PANEL_CHAT: &str = "This chat was opened on the Agent page. Continue it there; the agent panel on the Charts page continues only the chats opened beside the chart.";

/// `POST /agent/api/conversations` `{surface, title, bot_id}` (201).
pub async fn create(
    app: &Arc<AppState>,
    user: &str,
    body: &Map<String, Value>,
) -> Result<Value, Refusal> {
    let surface = crate::agent::chat::request::text_of(body, "surface")
        .trim()
        .to_lowercase();
    let surface = if surface.is_empty() {
        "chat".to_string()
    } else {
        surface
    };
    if !SURFACES.contains(&surface.as_str()) {
        return Err(surface_error());
    }
    let title: String = crate::agent::chat::request::text_of(body, "title")
        .trim()
        .chars()
        .take(300)
        .collect();
    let bot_id = bots::named(body.get("bot_id"))?;
    if bot_id.is_some() && surface == "chart" {
        return Err(Refusal::bad_request(TRADING_PANEL_BOT));
    }
    let row = open(app, user, &title, &surface, bot_id).await?;
    Ok(json!({"status": "success", "data": row.to_json()}))
}

/// Open a conversation for one bot. A bot that is gone or archived gets
/// none.
pub(crate) async fn open(
    app: &Arc<AppState>,
    user: &str,
    title: &str,
    surface: &str,
    bot_id: Option<i64>,
) -> Result<store::Conversation, Refusal> {
    let new = store::NewConversation {
        user: user.into(),
        title: Some(title.to_string()).filter(|t| !t.is_empty()),
        surface: surface.into(),
        bot_id,
    };
    let now = app.now();
    app.blocking(move |ctx| {
        let conn = ctx.sqlite.conn()?;
        // One transaction, so no chat is opened for a bot being deleted,
        // whose chats have just moved to the built-in one.
        let tx = write_transaction(&conn)?;
        if let Err(refused) = bots::service::for_new_chat(&tx, new.bot_id, &new.user)? {
            return Ok(Err(refused));
        }
        let opened = store::insert_conversation(&tx, &new, now)?;
        tx.commit()?;
        Ok(Ok(opened))
    })
    .await
    .map_err(failed("Could not create the conversation"))?
}

fn message_id_of(asked: Option<&str>) -> Result<Option<i64>, Refusal> {
    let Some(raw) = asked.map(str::trim).filter(|raw| !raw.is_empty()) else {
        return Ok(None);
    };
    Some(raw)
        .filter(|raw| raw.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|raw| raw.parse().ok())
        .map(Some)
        .ok_or_else(|| Refusal::bad_request("through must be a message id"))
}

/// `GET /agent/api/conversations/{id}?through=17`: the conversation and its
/// messages, oldest first and back to message `through` when one is named
/// (as a search result opens it), whether an answer is being written that they do not have
/// yet, and what waits on the trader in it (`open_requests`).
///
/// An answer stored while this reads is read again (the web's
/// `read_settled`), so a page neither misses it nor follows it and draws
/// it twice.
pub async fn get(
    app: &Arc<AppState>,
    user: &str,
    id: i64,
    through: Option<&str>,
) -> Result<Value, Refusal> {
    let through = message_id_of(through)?;
    let runs = app.agent.runs();
    let was_running = runs.is_running(id);
    let mut read = read_one(app, user, id, through).await?;
    let running = was_running && runs.is_running(id);
    if was_running && !running {
        read = read_one(app, user, id, through).await?;
    }
    let mut data = shown(&read.conv, running);
    data["engine_kind"] = json!(read.engine);
    Ok(json!({
        "status": "success",
        "data": data,
        "messages": read.messages.iter().map(store::Message::to_json).collect::<Vec<_>>(),
        "open_requests": read.waiting,
    }))
}

/// One conversation as it is opened.
struct Read {
    conv: store::Conversation,
    /// The AI engine it runs on.
    engine: Option<String>,
    messages: Vec<store::Message>,
    waiting: Vec<Value>,
}

async fn read_one(
    app: &Arc<AppState>,
    user: &str,
    id: i64,
    through: Option<i64>,
) -> Result<Read, Refusal> {
    let (user, now) = (user.to_string(), app.now());
    app.blocking(move |ctx| {
        let conn = ctx.sqlite.conn()?;
        let Some(conv) = store::get_conversation(&conn, id, &user)? else {
            return Ok(None);
        };
        let rows = match through {
            Some(m) => store::rows_back_to(&conn, id, m, MAX_MESSAGES, MAX_MESSAGES_THROUGH)?,
            None => MAX_MESSAGES,
        };
        let messages = store::list_messages(&conn, id, rows)?;
        let waiting = inbox::store::waiting_in(&conn, id, now)?;
        let waiting = waiting.iter().map(inbox::store::Item::to_json).collect();
        Ok(Some(Read {
            conv,
            engine: pins::of(&conn, id)?.map(|pin| pin.kind),
            messages,
            waiting,
        }))
    })
    .await
    .map_err(failed("Could not read the conversation"))?
    .ok_or_else(|| Refusal::new(404, NOT_FOUND, None))
}

/// The model of a chat's bot, if it has one of its own.
fn bot_model(
    conn: &rusqlite::Connection,
    bot: Option<i64>,
    user: &str,
) -> crate::error::Result<Option<models::store::ModelRow>> {
    let model = bots::store::get(conn, bot, user)?.and_then(|bot| bot.model_id);
    model.map_or(Ok(None), |id| models::store::get(conn, id))
}

/// `PUT /agent/api/conversations/{id}/model` `{model_id}`: move a chat to
/// another model, or with null back to its bot's. The next question runs
/// on it; an answer being written is not touched. A chat that runs on an AI
/// engine stays on it, and one that does not takes none.
pub async fn set_model(
    app: &Arc<AppState>,
    user: &str,
    id: i64,
    body: &Map<String, Value>,
) -> Result<Value, Refusal> {
    let model_id = match body.get("model_id") {
        None | Some(Value::Null) => None,
        Some(named) => Some(named.as_i64().ok_or_else(|| {
            Refusal::bad_request("model_id must be a model's id, or null for the default model")
        })?),
    };
    let user = user.to_string();
    let moved = app
        .blocking(move |ctx| {
            let conn = ctx.sqlite.conn()?;
            let Some(conv) = store::get_conversation(&conn, id, &user)? else {
                return Ok(Err(Refusal::new(404, NOT_FOUND, None)));
            };
            let named = match model_id {
                Some(model) => models::store::get(&conn, model)?.filter(|m| m.enabled),
                None => bot_model(&conn, conv.bot_id, &user)?,
            };
            if model_id.is_some() && named.is_none() {
                return Ok(Err(Refusal::bad_request("model_id names no enabled model")));
            }
            if let Some(model) = named {
                let engine = rows::of(&model.provider_kind, &model.model_name);
                let wanted = engine.map(|(engine, _)| engine.kind);
                if let Some(why) = pins::refusal(&conn, id, wanted)? {
                    return Ok(Err(Refusal::new(409, why, None)));
                }
            }
            store::set_model(&conn, id, &user, model_id)
                .map(|row| row.ok_or_else(|| Refusal::new(404, NOT_FOUND, None)))
        })
        .await
        .map_err(failed("Could not change the conversation's model"))??;
    let running = app.agent.runs().is_running(id);
    Ok(json!({"status": "success", "data": shown(&moved, running)}))
}

/// `DELETE /agent/api/conversations/{id}`. Its answer stops first: it would
/// go on, and bill, for a chat that is gone (web openalgo#2749).
pub async fn delete(app: &Arc<AppState>, user: &str, id: i64) -> Result<Value, Refusal> {
    let user = user.to_string();
    let (runs, folds) = (app.agent.runs(), app.agent.folds());
    let removed = app
        .blocking(move |ctx| {
            let conn = ctx.sqlite.conn()?;
            if store::get_conversation(&conn, id, &user)?.is_none() {
                return Ok(false);
            }
            runs.stop(id);
            folds.stop(id);
            let removed = store::delete_conversation(&conn, id, &user)?;
            // One that began between the stop and the delete.
            runs.stop(id);
            folds.stop(id);
            if removed {
                ctx.agent.media().forget_chat(ctx, id);
                ctx.agent.apps().forget_chat(ctx, id);
            }
            Ok(removed)
        })
        .await
        .map_err(failed("Could not delete the conversation"))?;
    if !removed {
        return Err(Refusal::new(404, NOT_FOUND, None));
    }
    app.agent.follow_ups().forget_chat(id);
    inbox::tell(app, inbox::After::changed(true));
    Ok(json!({"status": "success", "message": "Conversation deleted"}))
}

/// `DELETE /agent/api/conversations/{id}/messages/{message_id}`: remove a
/// message and everything after it from both stores, the transcript and
/// the runs the model replays, so an edited question is not answered from
/// the history it replaced. What waited on the trader in the chat is passed
/// by. No answer may begin or run there meanwhile; one that was just stopped
/// is waited for. An automation's report is never removed: what would reach
/// one is refused whole.
pub async fn truncate(
    app: &Arc<AppState>,
    caller: &Caller,
    id: i64,
    message_id: i64,
) -> Result<Value, Refusal> {
    let user = caller.user.clone();
    let _held = chat::hold(app, caller, id, "", Surface::Chat).await?;
    let folds = app.agent.folds();
    let done = app
        .blocking(move |ctx| {
            let conn = ctx.sqlite.conn()?;
            if store::get_conversation(&conn, id, &user)?.is_none() {
                return Ok(None);
            }
            // A summary being written may hold what is being removed.
            folds.stop(id);
            let done = store::truncate_from(&conn, id, message_id, ctx.now())?;
            let store::Truncated::Removed(removed, past) = done else {
                return Ok(Some(None));
            };
            // One that began between the stop and the removal.
            folds.stop(id);
            let runs: Vec<String> = removed
                .iter()
                .filter_map(|m| m.notices.as_array())
                .flatten()
                .filter(|e| e.get("type").and_then(Value::as_str) == Some("run"))
                .filter_map(|e| e.get("run_id").and_then(Value::as_str))
                .filter(|r| !r.is_empty())
                .map(str::to_string)
                .collect();
            // A run that will not go stays out of nothing worse than the
            // history window; the transcript is already right.
            let forgotten = store::delete_runs(&conn, &runs).unwrap_or_else(|e| {
                tracing::error!("Could not forget agent runs: {}", e);
                0
            });
            Ok(Some(Some((removed.len(), forgotten, past))))
        })
        .await
        .map_err(failed("Could not truncate the conversation"))?;
    let done = done.ok_or_else(|| Refusal::new(404, NOT_FOUND, None))?;
    let (removed, forgotten, past) = done.ok_or_else(|| Refusal::new(409, REPORT_KEPT, None))?;
    ties::passed_by(app, past).await;
    tracing::info!(
        "Truncated conversation {} from message {}: {} messages, {} runs forgotten",
        id,
        message_id,
        removed,
        forgotten
    );
    Ok(json!({"status": "success", "removed": removed, "runs_forgotten": forgotten}))
}
