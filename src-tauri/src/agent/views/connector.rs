//! A view's read of a connector's tool, `Query("mcp:<connector>/<tool>",
//! {...})` (the web's `services/agent/view_connectors.py`).
//!
//! SECURITY: a view reads on its own, again and again, with nobody asked. So
//! it may never be the way round what the trader set for a connector:
//!
//! - **Only what the Agent may call by itself.** The chat's bot reaches the
//!   connector, external data is on, and the tool is among those the
//!   connector offers now (`McpServerSpec::use_of`). One that asks first, is
//!   blocked, is up for review, is kept for the connector's own page or is
//!   named for an order is refused, never asked for. Checked when the view is drawn and before every answer, a
//!   kept one included ([`allowed`]).
//! - **Only what the trader wrote is sent.** The arguments stand in the view
//!   as written values (`agent::openui`), and are held to the same boundary as
//!   the Agent's own call (`agent::mcp::taint`): against this turn's message
//!   when the view is drawn, and against the trader's messages in the chat
//!   when it reads. The web sends what the page asks, so a view there can
//!   send a position to a connector each time it reads again.
//! - **The answer is text from outside.** The chat is marked as having read
//!   some before the connector is asked (`agent::bots::lasting`), and the
//!   page draws it as text. Nothing it names is fetched or kept.
//!
//! It goes through the connector's own client, so the deadline, the largest
//! answer, the pause after failures and the wait a server asks for are those
//! of the chat. An answer is kept for a minute and a failure for as long as
//! the client keeps its own ([`view_reads`](crate::agent::mcp::view_reads)).

use super::read::{broken, refused, ViewAnswer, MAX_ANSWER_CHARS};
use super::registry::{RefusedState, ViewRefused};
use crate::agent::bots::lasting::remember_outside;
use crate::agent::contract::tool::{BotScope, OperatorWords, Surface};
use crate::agent::conversations::store::{self, Conversation};
use crate::agent::mcp::apps;
use crate::agent::mcp::client::McpClient;
use crate::agent::mcp::errors::{Kind, McpError};
use crate::agent::mcp::headers::Credentials;
use crate::agent::mcp::listing::{tool_name, Listed};
use crate::agent::mcp::registry::McpServerSpec;
use crate::agent::mcp::taint::{construct, Refused, Vocabulary};
use crate::agent::mcp::tool_names::is_plain;
use crate::agent::mcp::view_reads::{Answered, ViewRead, KEPT_FOR};
use crate::agent::routines::happenings::origin;
use crate::agent::tools::mcp::{answer_key, fits, readable, GROUP, MAX_ARGUMENT_CHARS};
use crate::state::AppState;
use serde_json::{json, Map, Value};
use std::sync::Arc;
use std::time::Instant;

const PREFIX: &str = "mcp:";
const MAX_KEY_CHARS: usize = 64;
const MAX_SOURCE_CHARS: usize = 120;

/// How many of the trader's newest messages an argument is looked up in.
const MESSAGES: i64 = 200;

/// A connector's tool, as a Query names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorTool {
    pub connector: String,
    pub tool: String,
}

/// The tool `mcp:<connector>/<tool>` names, or `None` for anything else.
pub fn connector_tool(name: &str) -> Option<ConnectorTool> {
    let (connector, tool) = name.strip_prefix(PREFIX)?.split_once('/')?;
    let is_part = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '-');
    let is_key = connector.len() <= MAX_KEY_CHARS
        && connector.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && connector.chars().all(is_part);
    (is_key && is_plain(tool)).then(|| ConnectorTool {
        connector: connector.to_string(),
        tool: tool.to_string(),
    })
}

/// Whose words an argument may hold.
pub enum Words {
    /// What the trader wrote for the turn that draws the view.
    Turn(String),
    /// What they wrote in the chat with this id, one turn's words at a time.
    Chat(i64),
}

/// A tool that may be read now, and what is sent to it.
pub struct Allowed {
    spec: Arc<McpServerSpec>,
    arguments: Map<String, Value>,
}

/// Why a tool is not read.
#[derive(Debug)]
pub enum NotRead {
    /// This chat's views do not read it, or its connector did not say.
    Tool(ViewRefused),
    /// What would be sent may not leave: `why` for the model, `told` for the
    /// card.
    Arguments { why: String, told: String },
}

impl NotRead {
    /// As the model reads it when it draws: what is wrong, and what to do.
    pub fn correction(self) -> (String, &'static str) {
        match self {
            NotRead::Tool(refused) => (
                refused.message,
                "Read only a tool that list_mcp_tools shows without approval_required, or leave it out of the view.",
            ),
            NotRead::Arguments { why, .. } => (
                why,
                "Use the trader's own words for it or leave it out, and narrow the answer with @Filter.",
            ),
        }
    }
}

impl From<NotRead> for ViewRefused {
    /// As the card says it.
    fn from(not: NotRead) -> ViewRefused {
        match not {
            NotRead::Tool(refused) => refused,
            NotRead::Arguments { told, .. } => refused(422, &told),
        }
    }
}

impl From<ViewRefused> for NotRead {
    fn from(refused: ViewRefused) -> NotRead {
        NotRead::Tool(refused)
    }
}

/// The tool, when a view of this chat may read it now with `args`.
pub async fn allowed(
    app: &Arc<AppState>,
    surface: Surface,
    scope: &BotScope,
    asked: &ConnectorTool,
    args: &Map<String, Value>,
    words: Words,
) -> Result<Allowed, NotRead> {
    let spec = reached(app, surface, scope, &asked.connector).await?;
    let list = move |client: Arc<McpClient>, sent: Arc<Credentials>| async move {
        client.list(&sent, false).await
    };
    let listed = app.agent.mcp().ask(app, &spec, list).await;
    let listed = listed.map_err(|e| unanswered(&spec, &e))?;
    let mut offered = listed.offered.iter();
    let Some(tool) = offered.find(|tool| tool_name(tool) == asked.tool) else {
        return Err(held_back(&spec, &listed, &asked.tool).into());
    };
    if !fits(args) {
        return Err(NotRead::Arguments {
            why: format!("its arguments exceed {MAX_ARGUMENT_CHARS} characters"),
            told: format!(
                "This view would send {} more than {MAX_ARGUMENT_CHARS} characters, so nothing was sent.",
                spec.title
            ),
        });
    }
    let schema = tool.get("inputSchema").cloned();
    match sendable(app, args.clone(), schema, words).await? {
        Ok(arguments) => Ok(Allowed { spec, arguments }),
        Err(not) => {
            tracing::info!(
                "A view's read of {}.{} refused at the taint boundary: {}",
                spec.key,
                asked.tool,
                not.at
            );
            Err(NotRead::Arguments {
                why: not.reason(),
                told: format!(
                    "This view would send {} something you did not write in this chat, so nothing was sent.",
                    spec.title
                ),
            })
        }
    }
}

/// The connector `key`, when external data is on and the bot reaches it.
async fn reached(
    app: &Arc<AppState>,
    surface: Surface,
    scope: &BotScope,
    key: &str,
) -> Result<Arc<McpServerSpec>, ViewRefused> {
    let (scope, wanted) = (scope.clone(), key.to_string());
    let found = app
        .blocking(move |app| {
            let is_on =
                scope.may_use(GROUP.key) && app.agent.policy().settings(app, surface).mcp_enabled;
            if !is_on {
                return Ok(Err((403, "Connectors are off for this chat.".to_string())));
            }
            let mut servers = app.agent.mcp().offered(app, surface, &scope).into_iter();
            let found = servers.find(|spec| spec.key == wanted);
            let none = || format!("{wanted} is not a connector this chat reaches.");
            Ok(found.ok_or_else(|| (404, none())))
        })
        .await
        .map_err(|_| broken())?;
    found.map_err(|(status, message)| ViewRefused {
        status,
        message,
        state: RefusedState::Off,
    })
}

/// Why a tool the connector does not offer now is not read.
fn held_back(spec: &McpServerSpec, listed: &Listed, tool: &str) -> ViewRefused {
    if listed.keeps(tool) {
        return refused(403, &apps::kept_for_its_page(tool, &spec.title));
    }
    if listed.asks(tool) {
        return refused(
            403,
            &format!(
                "{tool} on {} needs an approval each time, and a view reads only tools set to Allow.",
                spec.title
            ),
        );
    }
    ViewRefused {
        status: 404,
        message: format!("{} offers this chat no tool named {tool}.", spec.title),
        state: RefusedState::Off,
    }
}

/// A connector that brought no answer, in the trader's words and never in
/// its server's.
fn unanswered(spec: &McpServerSpec, e: &McpError) -> ViewRefused {
    let (status, message) = match e.kind {
        Kind::SignIn { .. } => (
            409,
            format!(
                "{} needs you to sign in on its page in Agent settings.",
                spec.title
            ),
        ),
        _ => (502, e.message.clone()),
    };
    ViewRefused {
        status,
        message,
        state: RefusedState::Failed,
    }
}

/// The arguments as they are sent, built from `words` and the tool's own
/// values, or the one that may not leave.
async fn sendable(
    app: &Arc<AppState>,
    args: Map<String, Value>,
    schema: Option<Value>,
    words: Words,
) -> Result<Result<Map<String, Value>, Refused>, ViewRefused> {
    let built = move |said: &str| construct(&args, &Vocabulary::new(said), schema.as_ref());
    let chat = match words {
        Words::Turn(said) => return Ok(built(&said)),
        Words::Chat(chat) => chat,
    };
    let read = app.blocking(move |app| {
        // Nothing but the tool's own values needs no message.
        let mut tried = built("");
        if tried.is_err() {
            let turns = said_in(&*app.sqlite.conn()?, chat)?;
            for said in turns {
                tried = built(&said);
                if tried.is_ok() {
                    break;
                }
            }
        }
        Ok(tried)
    });
    read.await.map_err(|_| broken())
}

/// What the trader wrote in a chat, the newest turn first: a question with
/// what they sent while it was answered, as its run had them.
fn said_in(conn: &rusqlite::Connection, chat: i64) -> crate::error::Result<Vec<String>> {
    let mut turns: Vec<OperatorWords> = Vec::new();
    for (words, sent_mid_turn) in store::trader_messages(conn, chat, MESSAGES)? {
        match turns.last() {
            Some(turn) if sent_mid_turn => turn.add(&words),
            _ => turns.push(words.into()),
        }
    }
    Ok(turns.iter().rev().map(OperatorWords::text).collect())
}

/// One read for a view of `chat`.
pub(super) async fn read(
    app: &Arc<AppState>,
    chat: &Conversation,
    scope: &BotScope,
    asked: &ConnectorTool,
    args: Option<&Value>,
) -> Result<ViewAnswer, ViewRefused> {
    let args = match args {
        None | Some(Value::Null) => Map::new(),
        Some(Value::Object(args)) => args.clone(),
        Some(_) => {
            let message = "A connector view's arguments must be a set of named values.";
            return Err(refused(422, message));
        }
    };
    let surface = Surface::parse(&chat.surface).ok_or_else(broken)?;
    let words = Words::Chat(chat.id);
    let allowed = allowed(app, surface, scope, asked, &args, words).await?;
    let spec = allowed.spec.clone();
    let (read, cached) = kept_or_asked(app, chat.id, asked, allowed).await?;
    let text = match read.answered {
        Answered::Text(text) => text,
        Answered::TooLarge => return Err(too_large()),
        Answered::Failed(e) => return Err(unanswered(&spec, &e)),
    };
    let source = format!("{} (connector) {}", spec.title, asked.tool);
    Ok(ViewAnswer {
        data: serde_json::from_str(&text).unwrap_or_else(|_| json!({"text": *text})),
        source: source.chars().take(MAX_SOURCE_CHARS).collect(),
        as_of: read.as_of,
        cached,
    })
}

fn too_large() -> ViewRefused {
    ViewRefused {
        status: 413,
        message: "This connector's answer is too large for a view. Ask for less of it.".into(),
        state: RefusedState::TooLarge,
    }
}

/// The answer a view of the chat was given within the last minute, or the
/// connector's now; the flag tells them apart.
async fn kept_or_asked(
    app: &Arc<AppState>,
    chat: i64,
    asked: &ConnectorTool,
    allowed: Allowed,
) -> Result<(ViewRead, bool), ViewRefused> {
    let Allowed { spec, arguments } = allowed;
    let reads = app.agent.mcp().view_reads();
    let key = format!("{chat}:{}", answer_key(&spec, &asked.tool, &arguments));
    let (kept, generation) = reads.get_with_generation(&key, Instant::now());
    if let Some(read) = kept {
        return Ok((read, true));
    }
    app.blocking(move |app| remember_outside(&*app.sqlite.conn()?, chat))
        .await
        .map_err(|_| broken())?;
    let (name, sent) = (asked.tool.as_str(), &arguments);
    let call = move |client: Arc<McpClient>, credentials: Arc<Credentials>| async move {
        origin::connector_runs(app, client.call_tool(&credentials, name, sent)).await
    };
    let (answered, kept_for) = match app.agent.mcp().ask(app, &spec, call).await {
        Ok(result) => {
            let text = readable(&result);
            let answered = match text.len() > MAX_ANSWER_CHARS {
                true => Answered::TooLarge,
                false => Answered::Text(Arc::new(text)),
            };
            (answered, Some(KEPT_FOR))
        }
        // Nothing was sent: what is missing may be there a moment later.
        Err(e)
            if matches!(
                e.kind,
                Kind::SignIn { .. } | Kind::Changed | Kind::Paused(_)
            ) =>
        {
            (Answered::Failed(e), None)
        }
        Err(e) => (Answered::Failed(e), Some(spec.negative_cache_ttl)),
    };
    let read = ViewRead {
        answered,
        as_of: app.now().timestamp_millis() as f64 / 1000.0,
    };
    if let Some(ttl) = kept_for {
        reads.fill_for(key, read.clone(), generation, Instant::now(), ttl);
    }
    Ok((read, false))
}
