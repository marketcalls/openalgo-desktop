//! Building one run (the web's `_chat_preconditions`, the conversation
//! lookup, `builder.build_agent` and `build_session_state`).
//!
//! Database reads run on the blocking pool; every failure answers with the
//! web's status and sentence before the stream opens.

use super::approval::{approval_expired, nothing_waiting};
use super::{operator_history, paused_state, still_answering, Caller, Refusal, NOT_FOUND};
use crate::agent::also_send;
use crate::agent::attachments::Carried;
use crate::agent::bots::service::{of_turn, unreadable};
use crate::agent::bots::{self, setup, Bot};
use crate::agent::chat_apps;
use crate::agent::check_backs;
use crate::agent::contract::frames::{Frame, NoticeLevel, WireId};
use crate::agent::contract::model::{ModelError, Pricing, ResolvedModel};
use crate::agent::contract::outside::OutsideText;
use crate::agent::contract::policy::RunSettings;
use crate::agent::contract::tool::{
    AgentTool, BotScope, Capabilities, Surface, ToolCtx, ToolGroup, TurnResults,
};
use crate::agent::contract::viz::VizSink;
use crate::agent::conversations;
use crate::agent::conversations::store::{self, Conversation};
use crate::agent::engines::turn::{self as engine_turn, EngineTurn};
use crate::agent::follow_ups::{self, store::Asked};
use crate::agent::inbox;
use crate::agent::long_chats::store::{past, Past, Summary};
use crate::agent::long_chats::summary::section as summary_section;
use crate::agent::prompts::{self, chart_away, turn_context, PromptSection, SystemPrompt};
use crate::agent::quick_model;
use crate::agent::routines;
use crate::agent::run::client::{effective_effort, ModelClient};
use crate::agent::run::history;
use crate::agent::run::steering::Switches;
use crate::agent::skills::run::RunSkills;
use crate::agent::switches::Switch;
use crate::agent::tools::account::account_allowed;
use crate::agent::tools::build_tools;
use crate::agent::unattended::store::Opened;
use crate::agent::unattended::ties::{self, AskedUnder};
use crate::agent::unattended::{self, Opening, StartedFor};
use crate::agent::usage::spend_cap;
use crate::agent::watches;
use crate::agent::websearch::prompt::section as web_sources_section;
use crate::agent::websearch::settings::Config as WebSearchConfig;
use crate::db::sqlite::write_transaction;
use crate::security::Secret;
use crate::services::apikey_service::ApiKeyService;
use crate::state::AppState;
use chrono::{DateTime, Utc};
use genai::chat::ChatMessage;
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

/// The setup gate's answer when nothing is configured.
pub const NOT_CONFIGURED: &str = "No model is configured for the agent. Add a model, test its credentials and set it as the default before chatting.";

/// The answer when the trader has no OpenAlgo API key.
pub const NO_API_KEY: &str = "This deployment has no OpenAlgo API key. Generate one at /apikey so the agent's tools can reach the platform.";

pub(super) fn internal(context: &str, e: impl std::fmt::Display) -> Refusal {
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
pub(crate) fn model_of_turn(
    conversation: &Conversation,
    bot: &Bot,
    asked: Option<i64>,
) -> Option<i64> {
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
    let sets_up = setup::asked(body, surface)?;
    if matches!(raw, None | Some(Value::Null)) || raw == Some(&Value::String(String::new())) {
        let bot = match surface {
            Surface::Chat | Surface::Voice => bots::named(body.get("bot_id"))?,
            Surface::Chart => None,
        };
        let opened = match sets_up {
            true => setup::service::open(app, &caller.user, &title, bot).await?,
            false => conversations::open(app, &caller.user, &title, surface.as_str(), bot).await?,
        };
        return Ok((opened, true));
    }
    let id = whole_number(raw)
        .ok_or_else(|| Refusal::bad_request("conversation_id must be a whole number"))?;
    let conv = owned_conversation(app, id, &caller.user)
        .await?
        .ok_or_else(|| Refusal::new(404, NOT_FOUND, None))?;
    if sets_up && !conv.setting_up {
        return Err(setup::refused(setup::NEW_CHAT_ONLY));
    }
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
    /// What the model is asked; empty for an approval.
    pub question: String,
    /// The trader's own words: the question, unless OpenAlgo asks it.
    pub operator_message: String,
    /// What OpenAlgo asks a question for. An approval has what its run keeps
    /// ([`started_for`](crate::agent::run::PausedState::started_for)).
    pub started_for: Option<StartedFor>,
    pub trading_asked: bool,
    /// A paired chat app asks, and its answer is read there as text.
    pub chat_app: bool,
    /// It asks where others read along.
    pub among_others: bool,
    pub web_search: bool,
    pub chart_context: Option<Map<String, Value>>,
    /// The model and the effort the request names (an approval: or the
    /// question did); none leaves them to the chat and its bot.
    pub model_id: Option<i64>,
    pub effort: Option<String>,
    /// What rides with the question, which its model must be able to read.
    pub files: Carried,
    /// A resume: a failure reads "Could not resume the run".
    pub resuming: bool,
    /// When the request came in ([`ToolCtx::approved_at`]).
    pub asked_at: DateTime<Utc>,
}

/// One run, built.
pub struct RunParts {
    pub ctx: ToolCtx,
    pub model: ResolvedModel,
    /// The AI engine that answers in its place.
    pub engine: Option<EngineTurn>,
    /// That model is the quick one.
    pub quick: bool,
    pub effort: Option<&'static str>,
    pub system_prompt: String,
    pub tools: Vec<Arc<dyn AgentTool>>,
    pub history: Vec<ChatMessage>,
    pub client: Arc<ModelClient>,
    /// The bot's own model.
    pub bot_model: Option<i64>,
    /// What the trader is told before the answer.
    pub told_first: Vec<Frame>,
    /// The model the question, its chat or its bot names, for what follows
    /// the answer: the chat's next summary and noticing.
    pub model_id: Option<i64>,
    /// What the question was sent with, for an answer that takes messages in:
    /// only one sent with the same goes into it. None for a spoken answer and
    /// the quick model's.
    pub switches: Option<Switches>,
    /// What an approval it asks for holds under.
    pub asked_under: AskedUnder,
}

pub(crate) fn model_refusal(e: ModelError) -> Refusal {
    let kind = serde_json::to_value(e.kind()).unwrap_or(Value::Null);
    Refusal::new(e.status(), e.message(), Some(json!({"kind": kind})))
}

/// What a run reads from the database before it starts.
struct Reads {
    bot: Bot,
    /// What the bot narrows, and whether the run goes to the sandbox.
    scope: BotScope,
    before: Before,
    /// What the bot is told of what it keeps, and of its automations' reports
    /// in the chat.
    kept: Vec<PromptSection>,
    settings: RunSettings,
    analyzer: bool,
    past: Past,
    /// The trader's preferred sources for company figures, and their
    /// earlier messages in the conversation, read only for a run offered
    /// the web tools.
    web_sources: Vec<String>,
    operator_history: String,
}

/// What an approval takes over from the run that asked for it; nothing for a
/// new question.
#[derive(Default)]
struct Before {
    /// The quick model that asked.
    quick_model: Option<i64>,
    /// What OpenAlgo started the run for.
    started_for: Option<StartedFor>,
}

/// The bot of a turn (the one place it is read), what it narrows the run
/// to, and what is taken over from the run that asked for what is approved.
///
/// The chart's Assistant is the built-in bot and answers only in the chats
/// begun there; a spoken question in a bot's chat is answered by that bot. An
/// approval of a run that was bound to the sandbox stays there, and one of a
/// run that was not goes there when its bot trades there now. What a bot
/// asked for that was deleted since is not approved: its chat is the
/// built-in bot's now, which may trade where that one may not.
fn bot_of(
    conn: &Connection,
    groups: &[ToolGroup],
    key: &Turnkey,
) -> Result<(Bot, BotScope, Before), Refusal> {
    let bot = of_turn(conn, key.conversation.bot_id, &key.caller.user)?;
    if key.surface == Surface::Chart {
        key.conversation.refuse_beside_chart()?;
    }
    bot.refuse_archived()?;
    let (mut bound, mut before) = (false, Before::default());
    if key.resuming {
        let paused = store::paused_of(conn, &key.run_id, &key.caller.user)
            .map_err(unreadable)?
            .and_then(|(pending, _)| paused_state(&pending))
            .ok_or_else(nothing_waiting)?;
        if paused.bot_id != bot.id {
            return Err(approval_expired());
        }
        bound = paused.sandbox_only;
        before = Before {
            quick_model: paused.quick_model,
            started_for: paused.started_for,
        };
    }
    let mut scope = bot.scope(groups, bound);
    let typed_here =
        key.surface == Surface::Chat && key.started_for.or(before.started_for).is_none();
    scope.setting_up = typed_here && key.conversation.setting_up && setup::unfinished(&bot);
    if key.chat_app {
        scope.withheld = chat_apps::NOT_OFFERED;
    }
    scope.skills = RunSkills::read(conn, bot.skills.as_deref().unwrap_or_default(), key.surface);
    Ok((bot, scope, before))
}

/// Whether a paused run was bound to the sandbox when it paused.
fn bound_to_sandbox(pending: &str) -> bool {
    paused_state(pending).is_some_and(|p| p.sandbox_only)
}

/// Whether the orders of a run that waits for an approval go to the sandbox
/// for its bot's sake, as [`run_parts`] will decide when it is approved (the
/// approval card reads the position it shows from there).
pub(crate) fn pause_goes_to_sandbox(
    conn: &Connection,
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
        let (bot, scope, before) = match bot_of(&conn, ctx.agent.toolkits(), &key) {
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
        let session = key.conversation.session_id.as_deref();
        let past = past(&conn, key.conversation.id, session)?;
        let (web_sources, operator_history) = if key.web_search && scope.may_use("websearch") {
            (
                WebSearchConfig::read(&conn).preferred_sources,
                operator_history::read(&conn, key.conversation.id),
            )
        } else {
            (Vec::new(), String::new())
        };
        let mut kept = bots::kept::sections(ctx, &conn, &key.conversation, &scope, key.surface);
        kept.extend(coming_back(&conn, &key, &scope, before.started_for)?);
        kept.extend(routines::reports::section(&conn, key.conversation.id));
        Ok(Ok(Reads {
            bot,
            scope,
            before,
            kept,
            settings,
            analyzer,
            past,
            web_sources,
            operator_history,
        }))
    })
    .await
    .map_err(|e| internal("Agent run reads", e))?
}

/// What the chat's bot set to come back to, and what it watches for, and
/// whether this answer is also sent out of the app.
fn coming_back(
    conn: &Connection,
    key: &Turnkey,
    scope: &BotScope,
    before: Option<StartedFor>,
) -> crate::error::Result<Vec<PromptSection>> {
    let mut found = Vec::new();
    found.extend(also_send::section(conn, key.started_for.or(before))?);
    let (chat, user) = (key.conversation.id, &key.caller.user);
    if scope.may_use(check_backs::TOOLKIT) && key.surface != Surface::Voice {
        found.extend(check_backs::section(conn, chat, user)?);
    }
    if scope.may_use(watches::TOOLKIT) && key.surface != Surface::Voice {
        found.extend(watches::section(conn, chat, user)?);
    }
    Ok(found)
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

/// Every switch that keeps an ability of the run off: the platform's, and the
/// bot's own (the web's `bots.switches_off`). The bot's connector tools are
/// named only where the trader has a connector.
fn switches_of(key: &Turnkey, r: &Reads) -> Vec<Switch> {
    let (settings, bot, scope) = (&r.settings, &r.bot, &r.scope);
    let mut off = settings.switches_off.clone();
    off.extend(
        [
            (Switch::BotTrading, !bot.may_trade),
            (Switch::ChatAppTrading, key.chat_app && !key.trading_asked),
            (Switch::BotAccount, !account_allowed(scope)),
            (
                Switch::BotConnectors,
                settings.has_connectors && !scope.may_use("mcp"),
            ),
        ]
        .into_iter()
        .filter_map(|(switch, is_off)| is_off.then_some(switch)),
    );
    off.sort();
    off
}

/// The model that answers a turn.
struct Answerer {
    model: ResolvedModel,
    /// It is the quick model, for this message alone.
    quick: bool,
    /// The month's spending notice.
    notice: Option<String>,
}

/// The model the turn runs on, once it may answer it: the chosen one
/// ([`model_of_turn`]), or its provider's quick one for a short question
/// while the trader has that switched on, whoever chose the first (the web's
/// order): the setting is the account's, and it holds for one message, so a
/// bot's own model is neither changed nor left for another provider's.
async fn model_for(app: &Arc<AppState>, key: &Turnkey, r: &Reads) -> Result<Answerer, Refusal> {
    let model = app
        .agent
        .resolver()
        .resolve_for_chat(app, model_of_turn(&key.conversation, &r.bot, key.model_id))
        .await
        .map_err(model_refusal)?;
    if let Some(why) = unread_file(key, &model) {
        return Err(model_refusal(ModelError::FileUnsupported(why)));
    }
    if model.capabilities.tools_unreliable {
        tracing::warn!(
            "Agent model {} is flagged tools_unreliable; this agent is tool driven and answers from it may be poor",
            model.display_name
        );
    }
    // An approval finishes what the trader has already started, with the
    // model that asked for it. A quick one that is gone by now leaves it to
    // the chosen one.
    if key.resuming {
        let quick = match r.before.quick_model {
            Some(id) => quick_model::resolved(app, id).await,
            None => None,
        };
        return Ok(Answerer {
            quick: quick.is_some(),
            model: quick.unwrap_or(model),
            notice: None,
        });
    }
    // A bot sets itself up with the model it will run on (the web's order), and
    // an engine keeps its own record of its chats.
    let quick = match r.scope.setting_up || model.pricing == Pricing::Engine {
        true => None,
        false => {
            let (chat, files) = (key.conversation.id, key.files.count);
            quick_model::for_question(app, &model, chat, &key.question, files).await
        }
    };
    let is_quick = quick.is_some();
    let model = quick.unwrap_or(model);
    let notice = spend_cap::check(app, &model).await?;
    Ok(Answerer {
        model,
        quick: is_quick,
        notice,
    })
}

/// The turn carries a file the model cannot read: what to do about it. A
/// file is never dropped in silence, or a confident answer would hide that
/// nobody looked at it.
fn unread_file(key: &Turnkey, model: &ResolvedModel) -> Option<String> {
    let name = &model.display_name;
    if key.files.images && !model.capabilities.vision {
        return Some(format!(
            "{name} cannot read images. Remove the image, or choose a model that supports vision."
        ));
    }
    (key.files.pdfs && !model.capabilities.pdf).then(|| {
        format!("{name} cannot read PDF files. Remove the PDF, or choose a model that reads them.")
    })
}

/// What a page is told before the answer, in the web's order: the chat's
/// summary when no page was told of it yet, the quick model, the warning that
/// the spend limit is close.
fn told_first(summary: Option<Summary>, answerer: &Answerer) -> Vec<Frame> {
    let summary = summary.map(|s| Frame::Compaction {
        by: s.by,
        message_id: WireId::Number(s.id),
        summary: s.text,
    });
    let quick = answerer.quick.then(|| Frame::QuickModel {
        model: answerer.model.display_name.clone(),
    });
    let warning = answerer.notice.clone().map(|message| Frame::Notice {
        level: NoticeLevel::Warning,
        message,
    });
    [summary, quick, warning].into_iter().flatten().collect()
}

/// A run's tools. The quick model is given none that always asks for an
/// approval first, whatever toolkit it is from: it orders and saves nothing of
/// the trader's. What its bot keeps of a message it changes as any model
/// does, and asks first where that one would (`AgentTool::asks`).
fn tools_for(app: &AppState, ctx: &ToolCtx, quick: bool) -> Vec<Arc<dyn AgentTool>> {
    let mut tools = build_tools(app.agent.toolkits(), ctx);
    if quick {
        tools.retain(|t| !t.spec().needs_approval);
    }
    tools
}

/// The run's system prompt: the sections of its surface, what the trader
/// set, its bot's own, the chat's summary, and for an approval when it was
/// given. What changes with every message is not in it ([`turn_context`]).
/// `quick_keeps_out` says that only the quick model keeps the order tools
/// out: a bot that may not trade is told of its switch instead.
fn system_prompt(
    app: &AppState,
    key: &Turnkey,
    r: &Reads,
    caps: &Capabilities,
    switches_off: &[Switch],
    quick_keeps_out: bool,
) -> String {
    let mut extra = extra_sections(app, key.surface, caps, r);
    let away = key.surface == Surface::Chat && key.conversation.begun_beside_chart();
    extra.extend(away.then(chart_away::section));
    extra.extend(r.past.summary.as_ref().map(|s| summary_section(&s.text)));
    extra.extend(quick_keeps_out.then(quick_model::section));
    extra.extend(
        key.resuming
            .then(|| turn_context::approval_section(key.asked_at)),
    );
    extra.extend(key.chat_app.then(chat_apps::told));
    prompts::build_system_prompt(&SystemPrompt {
        surface: Some(key.surface),
        scope: Some(&r.scope),
        trading_enabled: caps.trading_enabled,
        analyzer_mode: r.analyzer || r.scope.sandbox_only,
        sandbox_bot: r.scope.sandbox_only,
        switches_off,
        override_text: r.settings.system_prompt_override.as_deref(),
        extra_sections: extra,
        voice_agent_name: r.settings.voice_agent_name.as_deref(),
        max_chars: Some(prompts::max_prompt_chars()),
    })
}

/// Whether every switch in front of an order is on for this turn.
fn may_trade(key: &Turnkey, r: &Reads) -> bool {
    key.trading_asked
        && r.bot.may_trade
        && r.settings.trading_enabled
        && (key.surface != Surface::Voice || r.settings.voice_trading_enabled)
}

/// How hard the model thinks: as the question asks, else as its bot does;
/// the quick model not at all.
fn effort_for(answerer: &Answerer, asked: Option<&str>, bot: &Bot) -> Option<&'static str> {
    let effort = match answerer.quick {
        true => Some("off"),
        false => asked.or(bot.reasoning_effort.as_deref()),
    };
    effective_effort(&answerer.model, effort)
}

/// What a message must be sent with to go into this answer
/// ([`RunParts::switches`]).
fn steered_with(
    surface: Surface,
    quick: bool,
    trading: bool,
    web_search: bool,
) -> Option<Switches> {
    (surface != Surface::Voice && !quick).then_some(Switches {
        trading,
        web_search,
        beside_chart: surface == Surface::Chart,
    })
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
    let answerer = model_for(app, &key, &r).await?;
    let chat = key.conversation.id;
    let engine = engine_turn::prepare(app, &answerer.model, chat, key.surface, resuming).await;
    let engine = engine.map_err(failed)?;
    let client = app
        .agent
        .client()
        .map_err(|e| failed(internal("Agent model client", e)))?;
    if r.scope.skills.any_uploaded_on() {
        remember_outside(app, &key).await.map_err(failed)?;
    }
    let quick = answerer.quick;
    let may_trade = may_trade(&key, &r);
    let caps = Capabilities {
        trading_enabled: may_trade && !quick,
        web_search_enabled: key.web_search && r.scope.may_use("websearch"),
        mcp_enabled: r.settings.mcp_enabled,
    };
    let to_sandbox = r.analyzer || r.scope.sandbox_only;
    let started_for = key.started_for.or(r.before.started_for);
    let asked_under = AskedUnder::now(app, r.analyzer, started_for.is_some());
    let switches_off = switches_of(&key, &r);
    let system_prompt = system_prompt(app, &key, &r, &caps, &switches_off, quick && may_trade);
    let model_id = model_of_turn(&key.conversation, &r.bot, key.model_id);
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
        switches_off,
        scope: r.scope,
        analyzer_mode: to_sandbox,
        operator_message: key.operator_message.into(),
        operator_history: r.operator_history,
        chart_context: key.chart_context,
        viz: VizSink::new(),
        results: TurnResults::new(),
        pages: Default::default(),
        // Also when the question could not be stored with its files.
        outside: OutsideText::from_the_start(key.files.count > 0),
        unattended: started_for,
        chat_app: key.chat_app,
        among_others: key.among_others,
        cancel,
    };
    let tools = tools_for(app, &ctx, quick);
    tracing::info!(
        "Agent built: bot={:?} model={} surface={} trading={} sandbox={} conversation={}",
        r.bot.id,
        answerer.model.display_name,
        key.surface.as_str(),
        caps.trading_enabled,
        to_sandbox,
        key.conversation.id
    );
    Ok(RunParts {
        effort: effort_for(&answerer, key.effort.as_deref(), &r.bot),
        history: history::replay(&r.past.runs),
        ctx,
        // An approval goes on with its answer: the next question tells.
        told_first: if resuming {
            Vec::new()
        } else {
            told_first(r.past.summary.filter(|s| s.unseen), &answerer)
        },
        model: answerer.model,
        engine,
        quick,
        system_prompt,
        tools,
        client,
        bot_model: r.bot.model_id,
        model_id,
        switches: steered_with(key.surface, quick, key.trading_asked, key.web_search),
        asked_under,
    })
}

/// The sections other parts add to a run's prompt (skills, external data),
/// its bot's own, what the bot keeps and, on a run offered the web tools,
/// where company figures are looked for first (the web's `_web_section`; the
/// sources are empty otherwise).
fn extra_sections(
    app: &AppState,
    surface: Surface,
    caps: &Capabilities,
    r: &Reads,
) -> Vec<PromptSection> {
    let mut extra: Vec<PromptSection> = app
        .agent
        .section_sources()
        .iter()
        .flat_map(|s| s.sections(app, surface, caps, &r.scope))
        .collect();
    extra.extend(r.bot.section());
    extra.extend(r.scope.setting_up.then(setup::section));
    extra.extend(r.kept.iter().cloned());
    extra.extend(web_sources_section(&r.web_sources));
    extra
}

/// A chat deleted while its question was being checked (the web's
/// `CONVERSATION_GONE`).
pub const CONVERSATION_GONE: &str = "This chat was deleted";

/// Store the trader's own message (never the composed input: the web
/// search boundary reads it back); its id, or none when it could not be
/// stored. What waited on them in the chat is answered or passed by with it.
/// Refused when the chat was deleted meanwhile: nothing is asked for a chat
/// that is gone.
pub async fn store_user_message(
    app: &Arc<AppState>,
    conversation: i64,
    message: &str,
    notices: Option<Value>,
) -> Result<Option<i64>, Refusal> {
    let (message, now) = (message.to_string(), app.now());
    let stored = app
        .blocking(move |ctx| {
            let question = store::NewMessage {
                role: "user",
                content: &message,
                tools: None,
                notices: notices.as_ref(),
                sent_mid_turn: false,
                origin: None,
            };
            let conn = ctx.sqlite.conn()?;
            let tx = write_transaction(&conn)?;
            let Some(row) = store::insert_message(&tx, conversation, &question, now)? else {
                return Ok(None);
            };
            let past = inbox::trader_wrote(&tx, conversation, now)?;
            tx.commit()?;
            Ok(Some((row.id, past)))
        })
        .await;
    match stored {
        Ok(Some((id, past))) => {
            ties::passed_by(app, past).await;
            Ok(Some(id))
        }
        Ok(None) => Err(Refusal::new(404, CONVERSATION_GONE, None)),
        Err(e) => {
            tracing::error!("Could not store the agent question: {}", e);
            Ok(None)
        }
    }
}

/// The last message the trader typed in a chat.
pub async fn last_typed(app: &Arc<AppState>, conversation: i64) -> Result<String, Refusal> {
    app.blocking(move |ctx| unattended::store::last_typed(&*ctx.sqlite.conn()?, conversation))
        .await
        .map_err(|e| internal("Agent trader's words", e))
}

/// Store the message OpenAlgo starts an answer with, as its own; the
/// message's id. Refused when an approval is open in the chat, and when it
/// could not be stored: an answer to nothing would be in the chat.
pub async fn store_opening(
    app: &Arc<AppState>,
    opening: &Opening,
    notices: Option<Value>,
) -> Result<i64, Refusal> {
    let (opening, now) = (opening.clone(), app.now());
    let opened = app
        .blocking(move |ctx| {
            unattended::store::open(&*ctx.sqlite.conn()?, &opening, notices.as_ref(), now)
        })
        .await
        .map_err(|e| internal("Agent opening message", e))?;
    match opened {
        Opened::Stored(id) => Ok(id),
        Opened::WaitsForTrader => Err(still_answering()),
        Opened::NoChat => Err(Refusal::new(404, CONVERSATION_GONE, None)),
    }
}

/// Store waiting messages as the chat's next question and take them off its
/// list, in one step; the question's id. Refused when an approval came up in
/// the chat meanwhile, or the list no longer has them, and when it could not
/// be stored: they would be asked again.
pub async fn ask_waiting(
    app: &Arc<AppState>,
    conversation: i64,
    ids: &[i64],
    message: &str,
    notices: Option<Value>,
) -> Result<i64, Refusal> {
    let (ids, message, now) = (ids.to_vec(), message.to_string(), app.now());
    let asked = app
        .blocking(move |ctx| {
            follow_ups::store::ask(
                &*ctx.sqlite.conn()?,
                conversation,
                &ids,
                &message,
                notices.as_ref(),
                now,
            )
        })
        .await
        .map_err(|e| internal("Agent waiting question", e))?;
    match asked {
        Asked::Stored(id) => Ok(id),
        Asked::WaitsForTrader => Err(still_answering()),
        Asked::NotWaiting => Err(Refusal::new(404, follow_ups::NO_LONGER_WAITING, None)),
        Asked::NoChat => Err(Refusal::new(404, CONVERSATION_GONE, None)),
    }
}
