//! Building one run (the web's `_chat_preconditions`, the conversation
//! lookup, `builder.build_agent` and `build_session_state`).
//!
//! Database reads run on the blocking pool; every failure answers with the
//! web's status and sentence before the stream opens.

use super::{operator_history, paused_state, Caller, Refusal, NOT_FOUND};
use crate::agent::bots::service::{of_turn, unreadable};
use crate::agent::bots::{self, Bot};
use crate::agent::contract::approval::{Decision, DecisionScope};
use crate::agent::contract::model::{ModelError, ResolvedModel};
use crate::agent::contract::tool::{
    AgentTool, BotScope, Capabilities, Surface, ToolCtx, ToolGroup,
};
use crate::agent::contract::viz::VizSink;
use crate::agent::conversations::store::{self, Claim, Conversation};
use crate::agent::conversations::{self, TRADING_PANEL_BOT};
use crate::agent::prompts::{self, PromptSection, SystemPrompt};
use crate::agent::run::client::{effective_effort, ModelClient};
use crate::agent::run::{history, PausedState};
use crate::agent::skills::run::RunSkills;
use crate::agent::tools::build_tools;
use crate::agent::usage::spend_cap;
use crate::agent::websearch::prompt::section as web_sources_section;
use crate::agent::websearch::settings::Config as WebSearchConfig;
use crate::security::Secret;
use crate::services::apikey_service::ApiKeyService;
use crate::state::AppState;
use chrono::{DateTime, Utc};
use genai::chat::ChatMessage;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

/// The setup gate's answer when nothing is configured.
pub const NOT_CONFIGURED: &str = "No model is configured for the agent. Add a model, test its credentials and set it as the default before chatting.";

/// The answer when the trader has no OpenAlgo API key.
pub const NO_API_KEY: &str = "This deployment has no OpenAlgo API key. Generate one at /apikey so the agent's tools can reach the platform.";

fn internal(context: &str, e: impl std::fmt::Display) -> Refusal {
    tracing::error!("{}: {}", context, e);
    Refusal::new(500, "Could not start the agent", None)
}

/// The setup gate and the trader's API key, refused with 409 when either
/// is missing (the browser is not the only thing enforcing the gate).
pub async fn preconditions(app: &Arc<AppState>) -> Result<Secret, Refusal> {
    let resolver = app.agent.resolver();
    let (configured, key) = app
        .blocking(move |ctx| {
            let configured = resolver.is_configured(ctx);
            // Read only to learn whether one exists and to hand it to the
            // tools; never logged (the error is reduced to its kind).
            let key = ApiKeyService::current(ctx).unwrap_or_else(|e| {
                // Only the kind of failure: a decryption error's own text
                // could quote what it choked on.
                let kind = e.to_string();
                tracing::error!(
                    "Could not read the OpenAlgo API key: {}",
                    kind.split(':').next().unwrap_or("error")
                );
                None
            });
            Ok((configured, key))
        })
        .await
        .map_err(|e| internal("Agent preconditions", e))?;
    if !configured {
        return Err(Refusal::new(
            409,
            NOT_CONFIGURED,
            Some(json!({"kind": "config", "configured": false})),
        ));
    }
    key.ok_or_else(|| Refusal::new(409, NO_API_KEY, Some(json!({"kind": "config"}))))
}

/// Python's `int()` of a JSON value.
pub fn whole_number(v: Option<&Value>) -> Option<i64> {
    match v? {
        Value::Number(n) => n
            .as_i64()
            .or_else(|| n.as_f64().filter(|f| f.fract() == 0.0).map(|f| f as i64)),
        Value::String(s) => s.trim().parse().ok(),
        Value::Bool(b) => Some(i64::from(*b)),
        _ => None,
    }
}

/// The model the request named (the web's `_as_model_id`): absent or blank
/// is the default; anything that is not an id answers like an unknown one.
pub fn model_id_of(body: &Map<String, Value>) -> Result<Option<i64>, Refusal> {
    let not_an_id = |shown: String| {
        Refusal::new(
            404,
            format!("{} is not a model id", shown),
            Some(json!({"kind": "config"})),
        )
    };
    match body.get("model_id") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Err(not_an_id(if *b { "True".into() } else { "False".into() })),
        Some(Value::Number(n)) => n.as_i64().map(Some).ok_or_else(|| not_an_id(n.to_string())),
        Some(Value::String(s)) if s.trim().is_empty() => Ok(None),
        Some(Value::String(s)) => s
            .trim()
            .parse()
            .map(Some)
            .map_err(|_| not_an_id(format!("'{}'", s.trim()))),
        Some(other) => Err(not_an_id(other.to_string())),
    }
}

/// The model a question or an approval in `conversation` runs on: the one
/// the request names, else the chat's own (web openalgo#2683), else its
/// bot's, else none, the default. A chat or a bot whose model was switched
/// off is refused, never moved to another one in silence.
fn model_of_turn(conversation: &Conversation, bot: &Bot, asked: Option<i64>) -> Option<i64> {
    asked.or(conversation.model_id).or(bot.model_id)
}

/// Keep the model a chat's first question named as the chat's own, unless it
/// is its bot's (`bot_model`): the chat then follows its bot. A chat that
/// could not keep it answers all the same.
pub async fn keep_first_model(
    app: &Arc<AppState>,
    conversation: i64,
    named: Option<i64>,
    bot_model: Option<i64>,
) {
    let Some(model) = named.filter(|_| named != bot_model) else {
        return;
    };
    let kept = app
        .blocking(move |ctx| store::keep_first_model(&*ctx.sqlite.conn()?, conversation, model))
        .await;
    if let Err(e) = kept {
        tracing::warn!(
            "Conversation {} could not keep its model: {}",
            conversation,
            e
        );
    }
}

pub async fn owned_conversation(
    app: &Arc<AppState>,
    id: i64,
    user: &str,
) -> Result<Option<Conversation>, Refusal> {
    let user = user.to_string();
    app.blocking(move |ctx| store::get_conversation(&*ctx.sqlite.conn()?, id, &user))
        .await
        .map_err(|e| internal("Agent conversation read", e))
}

/// The conversation a new turn goes to: a new one titled by the message, of
/// the bot the request names, typed or spoken (beside the chart, always the
/// built-in one), or the named one (404 when it is not the trader's). The
/// flag says whether this request opened it.
pub async fn conversation_for(
    app: &Arc<AppState>,
    caller: &Caller,
    body: &Map<String, Value>,
    message: &str,
    surface: Surface,
) -> Result<(Conversation, bool), Refusal> {
    let title: String = message.chars().take(80).collect();
    let raw = body.get("conversation_id");
    if matches!(raw, None | Some(Value::Null)) || raw == Some(&Value::String(String::new())) {
        let bot = match surface {
            Surface::Chat | Surface::Voice => bots::named(body.get("bot_id"))?,
            Surface::Chart => None,
        };
        let opened = conversations::open(app, &caller.user, &title, surface.as_str(), bot).await?;
        return Ok((opened, true));
    }
    let id = whole_number(raw)
        .ok_or_else(|| Refusal::bad_request("conversation_id must be a whole number"))?;
    let conv = owned_conversation(app, id, &caller.user)
        .await?
        .ok_or_else(|| Refusal::new(404, NOT_FOUND, None))?;
    if conv.title.as_deref().unwrap_or("").is_empty() {
        let (user, now) = (caller.user.clone(), app.now());
        let _ = app
            .blocking(move |ctx| {
                store::update_conversation(&*ctx.sqlite.conn()?, id, &user, Some(&title), None, now)
            })
            .await;
    }
    Ok((conv, false))
}

/// Remove a conversation this request opened when the run could not be
/// built, so a failed attempt leaves no empty row.
pub async fn discard_conversation(app: &Arc<AppState>, id: i64, user: &str) {
    let user = user.to_string();
    if let Err(e) = app
        .blocking(move |ctx| store::delete_conversation(&*ctx.sqlite.conn()?, id, &user))
        .await
    {
        tracing::error!("Could not discard the empty conversation {}: {}", id, e);
    }
}

/// Everything one run is built from.
#[derive(Clone)]
pub struct Turnkey {
    pub caller: Caller,
    /// The run's id: a new one, or the paused run's own.
    pub run_id: String,
    pub conversation: Conversation,
    pub surface: Surface,
    pub api_key: Secret,
    pub operator_message: String,
    pub trading_asked: bool,
    pub web_search: bool,
    pub chart_context: Option<Map<String, Value>>,
    pub runtime_lines: Vec<String>,
    /// The model and the effort the request names (an approval: or the
    /// question did); none leaves them to the chat and its bot.
    pub model_id: Option<i64>,
    pub effort: Option<String>,
    pub require_vision: bool,
    /// A resume: a failure reads "Could not resume the run".
    pub resuming: bool,
    /// When the request came in ([`ToolCtx::approved_at`]).
    pub asked_at: DateTime<Utc>,
}

/// One run, built.
pub struct RunParts {
    pub ctx: ToolCtx,
    pub model: ResolvedModel,
    pub effort: Option<&'static str>,
    pub system_prompt: String,
    pub tools: Vec<Arc<dyn AgentTool>>,
    pub history: Vec<ChatMessage>,
    pub client: Arc<ModelClient>,
    /// The bot's own model.
    pub bot_model: Option<i64>,
    /// The model the question, its chat or its bot names.
    pub model_id: Option<i64>,
    /// Shown before the answer: the spend limit is close.
    pub notice: Option<String>,
}

fn model_refusal(e: ModelError) -> Refusal {
    let kind = serde_json::to_value(e.kind()).unwrap_or(Value::Null);
    Refusal::new(e.status(), e.message(), Some(json!({"kind": kind})))
}

/// What a run reads from the database before it starts.
struct Reads {
    bot: Bot,
    /// What the bot narrows, and whether the run goes to the sandbox.
    scope: BotScope,
    /// What the bot is told of what it keeps.
    kept: Vec<PromptSection>,
    settings: crate::agent::contract::policy::RunSettings,
    analyzer: bool,
    history: Vec<String>,
    /// The trader's preferred sources for company figures, and their
    /// earlier messages in the conversation, read only for a run offered
    /// the web tools.
    web_sources: Vec<String>,
    operator_history: String,
}

/// The bot of a turn (the one place it is read) and what it narrows the run
/// to.
///
/// The chart's Assistant is the built-in bot, so it answers in no other's
/// chat; a spoken question in a bot's chat is answered by that bot. An
/// approval of a run that was bound to the sandbox stays there, and one of a
/// run that was not goes there when its bot trades there now. What a bot
/// asked for that was deleted since is not approved: its chat is the
/// built-in bot's now, which may trade where that one may not.
fn bot_of(
    conn: &rusqlite::Connection,
    groups: &[ToolGroup],
    key: &Turnkey,
) -> Result<(Bot, BotScope), Refusal> {
    let bot = of_turn(conn, key.conversation.bot_id, &key.caller.user)?;
    if key.surface == Surface::Chart && bot.id.is_some() {
        return Err(Refusal::bad_request(TRADING_PANEL_BOT));
    }
    bot.refuse_archived()?;
    let mut bound = false;
    if key.resuming {
        let paused = store::paused_of(conn, &key.run_id, &key.caller.user)
            .map_err(unreadable)?
            .and_then(|(pending, _)| paused_state(&pending))
            .ok_or_else(nothing_waiting)?;
        if paused.bot_id != bot.id {
            return Err(approval_expired());
        }
        bound = paused.sandbox_only;
    }
    let mut scope = bot.scope(groups, bound);
    scope.skills = RunSkills::read(conn, bot.skills.as_deref().unwrap_or_default(), key.surface);
    Ok((bot, scope))
}

/// Whether a paused run was bound to the sandbox when it paused.
fn bound_to_sandbox(pending: &str) -> bool {
    paused_state(pending).is_some_and(|p| p.sandbox_only)
}

/// Whether the orders of a run that waits for an approval go to the sandbox
/// for its bot's sake, as [`run_parts`] will decide when it is approved (the
/// approval card reads the position it shows from there).
pub(crate) fn pause_goes_to_sandbox(
    conn: &rusqlite::Connection,
    run_id: &str,
    user: &str,
) -> crate::error::Result<bool> {
    let Some((pending, bot)) = store::paused_of(conn, run_id, user)? else {
        return Ok(false);
    };
    if bound_to_sandbox(&pending) {
        return Ok(true);
    }
    let bot = bots::store::get(conn, bot, user)?;
    bot.map(|b| b.sandbox)
        .ok_or_else(|| crate::error::AppError::NotFound("The run's bot is gone".into()))
}

async fn reads(app: &Arc<AppState>, key: &Turnkey) -> Result<Reads, Refusal> {
    let key = key.clone();
    let policy = app.agent.policy();
    app.blocking(move |ctx| {
        let conn = ctx.sqlite.conn()?;
        let (bot, scope) = match bot_of(&conn, ctx.agent.toolkits(), &key) {
            Ok(found) => found,
            Err(refused) => return Ok(Err(refused)),
        };
        let mut settings = policy.settings(ctx, key.surface);
        // No connector its bot may reach is no external data, as none
        // switched on is.
        settings.mcp_enabled = settings.mcp_enabled
            && scope.may_use("mcp")
            && !ctx.agent.mcp().offered(ctx, key.surface, &scope).is_empty();
        // Live is the safe reading of an unreadable analyzer switch: an
        // order that needs analyzer mode is then refused, never let through.
        let analyzer = ctx.sqlite.get_analyze_mode().unwrap_or(false);
        let history = match &key.conversation.session_id {
            Some(s) => store::history(&conn, s, history::HISTORY_RUNS)?,
            None => Vec::new(),
        };
        let (web_sources, operator_history) = if key.web_search && scope.may_use("websearch") {
            (
                WebSearchConfig::read(&conn).preferred_sources,
                operator_history::read(&conn, key.conversation.id),
            )
        } else {
            (Vec::new(), String::new())
        };
        let kept = bots::kept::sections(ctx, &conn, &key.caller.user, &scope, key.surface);
        Ok(Ok(Reads {
            bot,
            scope,
            kept,
            settings,
            analyzer,
            history,
            web_sources,
            operator_history,
        }))
    })
    .await
    .map_err(|e| internal("Agent run reads", e))?
}

/// Mark the chat of a run whose prompt holds text from outside, before the
/// model is asked. A chat that cannot be marked is not answered: its later
/// answers would trust what this one was told.
async fn remember_outside(app: &Arc<AppState>, key: &Turnkey) -> Result<(), Refusal> {
    let chat = key.conversation.id;
    app.blocking(move |ctx| bots::lasting::remember_outside(&*ctx.sqlite.conn()?, chat))
        .await
        .map_err(|e| internal("Agent chat mark", e))
}

/// The model the turn runs on, once it may answer it, with the month's
/// spending notice.
async fn model_for(
    app: &Arc<AppState>,
    key: &Turnkey,
    model_id: Option<i64>,
) -> Result<(ResolvedModel, Option<String>), Refusal> {
    let model = app
        .agent
        .resolver()
        .resolve(app, model_id)
        .await
        .map_err(model_refusal)?;
    if key.require_vision && !model.capabilities.vision {
        return Err(model_refusal(ModelError::VisionUnsupported(format!(
            "{} cannot read images. Remove the image, or choose a model that supports vision.",
            model.display_name
        ))));
    }
    if model.capabilities.tools_unreliable {
        tracing::warn!(
            "Agent model {} is flagged tools_unreliable; this agent is tool driven and answers from it may be poor",
            model.display_name
        );
    }
    // An approval finishes what the trader has already started.
    let notice = if key.resuming {
        None
    } else {
        spend_cap::check(app, &model).await?
    };
    Ok((model, notice))
}

/// Read the turn's bot and the Agent's settings, once, and build the run
/// from them: the model, the context, the tools, the prompt and the
/// history. `cancel` is the answer's stop signal.
pub async fn run_parts(
    app: &Arc<AppState>,
    key: Turnkey,
    cancel: CancellationToken,
) -> Result<RunParts, Refusal> {
    let resuming = key.resuming;
    let failed = |r: Refusal| {
        if resuming && r.status == 500 {
            Refusal::new(500, "Could not resume the run", None)
        } else {
            r
        }
    };
    let r = reads(app, &key).await.map_err(failed)?;
    let model_id = model_of_turn(&key.conversation, &r.bot, key.model_id);
    let (model, notice) = model_for(app, &key, model_id).await?;
    let client = app
        .agent
        .client()
        .map_err(|e| failed(internal("Agent model client", e)))?;
    if r.scope.skills.any_uploaded_on() {
        remember_outside(app, &key).await.map_err(failed)?;
    }
    let trading = key.trading_asked
        && r.bot.may_trade
        && r.settings.trading_enabled
        && (key.surface != Surface::Voice || r.settings.voice_trading_enabled);
    let caps = Capabilities {
        trading_enabled: trading,
        web_search_enabled: key.web_search && r.scope.may_use("websearch"),
        mcp_enabled: r.settings.mcp_enabled,
    };
    let to_sandbox = r.analyzer || r.scope.sandbox_only;
    let ctx = ToolCtx {
        app: app.clone(),
        surface: key.surface,
        conversation_id: Some(key.conversation.id),
        run_id: key.run_id,
        session_id: key
            .conversation
            .session_id
            .clone()
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
        approved_at: key.asked_at,
        user_id: key.caller.user.clone(),
        api_key: key.api_key,
        caps,
        scope: r.scope,
        analyzer_mode: to_sandbox,
        operator_message: key.operator_message,
        operator_history: r.operator_history,
        chart_context: key.chart_context,
        viz: VizSink::new(),
        outside: Default::default(),
        cancel,
    };
    let tools = build_tools(app.agent.toolkits(), &ctx);
    let extra = extra_sections(&ctx, &r.bot, r.kept, &r.web_sources);
    let system_prompt = prompts::build_system_prompt(&SystemPrompt {
        surface: Some(key.surface),
        trading_enabled: trading,
        analyzer_mode: to_sandbox,
        sandbox_bot: ctx.scope.sandbox_only,
        bot_orders_off: r.settings.trading_enabled && !r.bot.may_trade,
        now: Some(app.now().with_timezone(&chrono_tz::Asia::Kolkata)),
        override_text: r.settings.system_prompt_override.as_deref(),
        extra_sections: extra,
        extra_runtime_lines: key.runtime_lines,
        voice_agent_name: r.settings.voice_agent_name.as_deref(),
        max_chars: Some(prompts::max_prompt_chars()),
        addresses: Some(addresses(app)),
    });
    tracing::info!(
        "Agent built: bot={:?} model={} surface={} trading={} sandbox={} conversation={}",
        r.bot.id,
        model.display_name,
        key.surface.as_str(),
        trading,
        to_sandbox,
        key.conversation.id
    );
    Ok(RunParts {
        effort: effective_effort(
            &model,
            key.effort.as_deref().or(r.bot.reasoning_effort.as_deref()),
        ),
        history: history::replay(&r.history),
        ctx,
        model,
        system_prompt,
        tools,
        client,
        bot_model: r.bot.model_id,
        model_id,
        notice,
    })
}

/// The sections other parts add to a run's prompt (skills, external data),
/// its bot's own, what the bot keeps and, on a run offered the web tools,
/// where company figures are looked for first (the web's `_web_section`;
/// `web_sources` is empty otherwise).
fn extra_sections(
    ctx: &ToolCtx,
    bot: &Bot,
    kept: Vec<PromptSection>,
    web_sources: &[String],
) -> Vec<PromptSection> {
    let app = &ctx.app;
    let mut extra: Vec<PromptSection> = app
        .agent
        .section_sources()
        .iter()
        .flat_map(|s| s.sections(app, ctx.surface, &ctx.caps, &ctx.scope))
        .collect();
    extra.extend(bot.section());
    extra.extend(kept);
    extra.extend(web_sources_section(web_sources));
    extra
}

/// The app's own addresses for generated code: the configured App and
/// market data ports, on this computer.
fn addresses(app: &AppState) -> (String, String) {
    let c = app.server_config();
    (
        format!("http://127.0.0.1:{}", app.listening_port()),
        format!("ws://127.0.0.1:{}", c.ws_port),
    )
}

/// A chat deleted while its question was being checked (the web's
/// `CONVERSATION_GONE`).
pub const CONVERSATION_GONE: &str = "This chat was deleted";

/// Store the trader's own message (never the composed input: the web
/// search boundary reads it back); its id, or none when it could not be
/// stored. Refused when the chat was deleted meanwhile: nothing is asked
/// for a chat that is gone.
pub async fn store_user_message(
    app: &Arc<AppState>,
    conversation: i64,
    message: &str,
    notices: Option<Value>,
) -> Result<Option<i64>, Refusal> {
    let (message, now) = (message.to_string(), app.now());
    let stored = app
        .blocking(move |ctx| {
            store::add_message(
                &*ctx.sqlite.conn()?,
                conversation,
                "user",
                &message,
                None,
                notices.as_ref(),
                now,
            )
        })
        .await;
    match stored {
        Ok(Some(m)) => Ok(Some(m.id)),
        Ok(None) => Err(Refusal::new(404, CONVERSATION_GONE, None)),
        Err(e) => {
            tracing::error!("Could not store the agent question: {}", e);
            Ok(None)
        }
    }
}

/// The trader's last question in a conversation (the resume rebuilds the
/// run from it); empty when there is none.
pub async fn last_user_row(app: &Arc<AppState>, conversation: i64) -> store::Message {
    app.blocking(move |ctx| store::last_message_of_role(&*ctx.sqlite.conn()?, conversation, "user"))
        .await
        .ok()
        .flatten()
        .unwrap_or(store::Message {
            id: 0,
            conversation_id: conversation,
            role: "user".into(),
            content: String::new(),
            tools: json!([]),
            notices: json!([]),
            created_at: String::new(),
        })
}

/// The answer when a resume finds the approval gone.
pub const EXPIRED: &str = "This approval has expired, so nothing was placed. Ask again.";
pub const ALREADY_ANSWERED: &str =
    "This approval was already answered, so nothing more was placed.";
pub const NOTHING_WAITING: &str = "Nothing is waiting for your approval on this answer.";

fn approval_expired() -> Refusal {
    Refusal::new(409, EXPIRED, Some(json!({"kind": "expired"})))
}

fn nothing_waiting() -> Refusal {
    Refusal::new(409, NOTHING_WAITING, Some(json!({"kind": "input"})))
}

/// Claim the paused run for this resume (one approval resumes it once)
/// and load its messages.
pub async fn claim(
    app: &Arc<AppState>,
    run_id: &str,
    user: &str,
    conversation_id: i64,
) -> Result<(PausedState, Vec<ChatMessage>), Refusal> {
    let (run, user, now) = (run_id.to_string(), user.to_string(), app.now());
    let (claim, messages) = app
        .blocking(move |ctx| {
            let conn = ctx.sqlite.conn()?;
            let claim = match store::claim_paused(&conn, &run, &user, now)? {
                // Another conversation's run: not this resume's to take.
                Claim::Claimed(row) if row.conversation_id != conversation_id => {
                    store::unclaim_paused(&conn, &run)?;
                    Claim::NotFound
                }
                other => other,
            };
            let messages = match &claim {
                Claim::Claimed(_) => store::run_messages(&conn, &run)?,
                _ => None,
            };
            Ok((claim, messages))
        })
        .await
        .map_err(|e| internal("Agent approval claim", e))?;
    match claim {
        Claim::Claimed(row) => {
            let state = paused_state(&row.pending).ok_or_else(nothing_waiting)?;
            let messages = messages
                .and_then(|m| serde_json::from_str::<Vec<ChatMessage>>(&m).ok())
                .unwrap_or_default();
            Ok((state, messages))
        }
        Claim::NotFound => Err(nothing_waiting()),
        Claim::Expired => Err(approval_expired()),
        Claim::AlreadyAnswered => Err(Refusal::new(
            409,
            ALREADY_ANSWERED,
            Some(json!({"kind": "input"})),
        )),
    }
}

/// Hand the decisions to the approval hook before the run resumes, so an
/// approval is in the trail even if the resumed run then fails.
pub async fn record_decisions(
    app: &Arc<AppState>,
    caller: &Caller,
    ctx: &ToolCtx,
    paused: &PausedState,
    decisions: &HashMap<String, bool>,
    names: &HashMap<String, String>,
    note: Option<&str>,
) {
    let list: Vec<Decision> = decisions
        .iter()
        .map(|(id, approved)| {
            let call = paused
                .calls
                .iter()
                .find(|c| &c.call.call_id == id || &c.requirement.id == id);
            Decision {
                tool_call_id: id.clone(),
                tool_name: call
                    .map(|c| c.requirement.tool_name.clone())
                    .or_else(|| names.get(id).cloned())
                    .unwrap_or_else(|| "pending_tool".into()),
                // What a bot keeps is told in its own history, which goes
                // with the bot; the trail is kept (`bots::lasting`).
                args: call
                    .filter(|c| c.mark.is_none())
                    .map(|c| c.requirement.args.clone())
                    .unwrap_or_default(),
                approved: *approved,
            }
        })
        .collect();
    let scope = DecisionScope {
        conversation_id: ctx.conversation_id,
        run_id: ctx.run_id.clone(),
        actor: caller.user.clone(),
        note: note.map(str::to_string),
    };
    app.agent.approvals().decided(app, &scope, &list).await;
}
