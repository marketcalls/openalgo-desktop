//! One read of a card, for the signed-in trader's own conversation (the
//! web's `services/agent/view_reads.py`).
//!
//! A connector's tool is read by [`connector`]. Of everything else nothing is
//! kept between two reads: a card shows what the broker answers now, so the
//! account's figures are never older than the order that changed them
//! (openalgo#2845). The web keeps an answer for a few seconds and drops the
//! account's on every order event.

use super::connector::{self, connector_tool};
use super::registry::{view, Figures, RefusedState, View, ViewRefused};
use super::shapes;
use crate::agent::bots::{service::of_turn, Bot};
use crate::agent::chat::build::owned_conversation;
use crate::agent::contract::tool::{AgentTool, ToolCtx, ToolOutcome};
use crate::agent::contract::viz::VizSink;
use crate::agent::tool_guard;
use crate::agent::tools::account;
use crate::agent::tools::answer::result_json;
use crate::agent::tools::market::normalise::daily_interval;
use crate::agent::tools::market::BrokerIntervals;
use crate::agent::tools::numbers::{as_number, epoch_seconds};
use crate::agent::tools::price_reference::{reference_close, DailyReader};
use crate::security::Secret;
use crate::services::apikey_service::ApiKeyService;
use crate::state::AppState;
use serde_json::{json, Map, Value};
use std::sync::Arc;

/// A card's figures travel to the page on every refresh; a table of a few
/// hundred rows fits well inside this.
pub(super) const MAX_ANSWER_CHARS: usize = 400_000;

/// What the page gets for one read.
#[derive(Debug)]
pub struct ViewAnswer {
    pub data: Value,
    /// What was read, in the trader's words.
    pub source: String,
    /// When, in epoch seconds.
    pub as_of: f64,
    /// Whether it is an answer given before: only a connector's is kept.
    pub cached: bool,
}

/// One read for `user`'s conversation: `name` from the registry or a
/// connector's tool, with the arguments the card sent.
pub async fn read(
    app: &Arc<AppState>,
    user: &str,
    conversation: Option<i64>,
    name: &str,
    args: Option<&Value>,
) -> Result<ViewAnswer, ViewRefused> {
    let owned = match conversation {
        Some(id) => owned_conversation(app, id, user)
            .await
            .map_err(|_| broken())?,
        None => None,
    };
    let Some(chat) = owned else {
        return Err(refused(404, "That chat is not here."));
    };
    if let Some(tool) = connector_tool(name) {
        let bot = bot_of(app, chat.bot_id, user).await?;
        let scope = bot.scope(app.agent.toolkits(), false);
        return connector::read(app, &chat, &scope, &tool, args).await;
    }
    let Some(view) = view(name) else {
        let message = "This is not something a card can read.";
        return Err(refused(404, message));
    };
    let bot = bot_of(app, chat.bot_id, user).await?;
    let scope = bot.scope(app.agent.toolkits(), false);
    if !scope.may_use(view.group.key) {
        return Err(ViewRefused {
            status: 403,
            message: format!(
                "{} has its {} tools off, so this card cannot read {}.",
                bot.name,
                view.group.key,
                view.label.to_lowercase()
            ),
            state: RefusedState::Off,
        });
    }
    let checked = view.checked_args(args)?;
    if view.reaches_account(&checked) && !scope.may_use(account::GROUP.key) {
        return Err(ViewRefused {
            status: 403,
            message: format!(
                "{} has its {} tools off, so this view cannot read {} from the account.",
                bot.name,
                account::GROUP.key,
                view.label.to_lowercase()
            ),
            state: RefusedState::Off,
        });
    }
    let mut ctx = ToolCtx::for_page(app, user, trader_key(app).await?);
    // The account of a bot that trades in the sandbox is the sandbox's.
    ctx.scope = scope;
    if matches!(view.figures, Figures::Premium | Figures::Card(_)) {
        // Its figures are in what the tool draws. The sink ends with
        // this read, so nothing of it reaches an answer.
        ctx.viz = VizSink::new();
    }
    let source = view.subject_of(&checked);
    let data = figures(&ctx, view, checked, &source).await?;
    if data.to_string().len() > MAX_ANSWER_CHARS {
        return Err(ViewRefused {
            status: 413,
            message: "This answer is too large for a card. Ask for fewer rows or instruments."
                .into(),
            state: RefusedState::TooLarge,
        });
    }
    // Nothing else on a view says whose positions or P&L these are.
    let is_sandbox = view.group.key == account::GROUP.key && data["mode"] == account::ANALYZE;
    let source = if is_sandbox {
        format!("{source} (sandbox)")
    } else {
        source
    };
    Ok(ViewAnswer {
        data,
        source,
        as_of: app.now().timestamp_millis() as f64 / 1000.0,
        cached: false,
    })
}

pub(super) fn refused(status: u16, message: &str) -> ViewRefused {
    ViewRefused {
        status,
        message: message.into(),
        state: RefusedState::Refused,
    }
}

/// A read that failed inside OpenAlgo (the log has why).
pub(super) fn broken() -> ViewRefused {
    ViewRefused {
        status: 500,
        message: "This read failed inside OpenAlgo. Try again shortly.".into(),
        state: RefusedState::Failed,
    }
}

/// The bot of the chat, never the built-in one in the place of one that
/// cannot be read.
async fn bot_of(app: &Arc<AppState>, id: Option<i64>, user: &str) -> Result<Bot, ViewRefused> {
    let user = user.to_string();
    app.blocking(move |c| Ok(of_turn(&*c.sqlite.conn()?, id, &user)))
        .await
        .map_err(|_| broken())?
        .map_err(|_| broken())
}

async fn trader_key(app: &Arc<AppState>) -> Result<Secret, ViewRefused> {
    let key = app.blocking(ApiKeyService::current).await.map_err(|_| {
        tracing::error!("A card's read could not open the OpenAlgo API key");
        broken()
    })?;
    key.ok_or_else(|| ViewRefused {
        status: 409,
        message: "OpenAlgo has no API key for you yet. Generate one on the API Key page.".into(),
        state: RefusedState::Off,
    })
}

/// Run the read's tool as a run does, and take the figures out of its
/// answer.
async fn figures(
    ctx: &ToolCtx,
    view: &View,
    args: Map<String, Value>,
    source: &str,
) -> Result<Value, ViewRefused> {
    let tools = (view.group.build)(ctx);
    let Some(tool) = tools.iter().find(|t| t.spec().name == view.tool) else {
        tracing::error!("The view read {} names no tool {}", view.name, view.tool);
        return Err(broken());
    };
    let answer = call(tool.as_ref(), ctx, args).await;
    let unread = || {
        ViewRefused {
        status: 422,
        message: format!(
            "{source} could not be read just now. Check that your broker is connected, then try again."
        ),
        state: RefusedState::Failed,
    }
    };
    let ToolOutcome::Ok(text) = answer else {
        tracing::warn!("The view read {} failed: {}", view.name, answer.text());
        return Err(unread());
    };
    let read = match result_json(&text) {
        Some(Value::Object(data)) => Some(data),
        _ => None,
    };
    let shaped = match (view.figures, read) {
        (Figures::AsRead, Some(data)) => Some(Value::Object(data)),
        (Figures::WithReference, Some(data)) => Some(with_reference(ctx, data).await),
        (Figures::OpenInterest, Some(chain)) => Some(shapes::open_interest(&chain)),
        (Figures::Premium, _) => shapes::premium(&ctx.viz.drain()),
        (Figures::Card(kind), _) => shapes::card(ctx.viz.drain(), kind),
        (_, None) => None,
    };
    shaped.ok_or_else(|| ViewRefused {
        state: RefusedState::NoData,
        ..unread()
    })
}

/// The tool behind the same argument check a model's call goes through.
async fn call(tool: &dyn AgentTool, ctx: &ToolCtx, args: Map<String, Value>) -> ToolOutcome {
    match tool_guard::validate(&tool.spec().parameters, &args) {
        Ok(checked) => tool.call(ctx, checked).await,
        Err(refusals) => {
            ToolOutcome::Retry(tool_guard::correction(tool.spec().name, &refusals, &args))
        }
    }
}

/// A history answer with the price its line is coloured against: the same
/// rule and the same kept previous close as the price chart, so a trend line
/// and the candle chart of one instrument agree about the day's return.
async fn with_reference(ctx: &ToolCtx, mut data: Map<String, Value>) -> Value {
    let text = |key: &str| {
        let value = data.get(key).and_then(Value::as_str);
        value.unwrap_or_default().to_string()
    };
    let (symbol, exchange, source) = (text("symbol"), text("exchange"), text("source"));
    let interval = text("interval");
    let bars = closes(&data);
    let mut notices: Vec<String> = match data.get("notices") {
        Some(Value::Array(said)) => said
            .iter()
            .filter_map(|n| n.as_str().map(str::to_string))
            .collect(),
        _ => Vec::new(),
    };
    let accepted = BrokerIntervals::default().accepted(ctx).await;
    let reader = DailyReader {
        ctx,
        symbol: &symbol,
        exchange: &exchange,
        source: &source,
        daily: &daily_interval(accepted.as_deref()),
    };
    let reference = reference_close(&reader, &interval, &bars, &mut notices).await;
    data.insert("reference_close".into(), json!(reference.map(|r| r.close)));
    data.insert(
        "reference_source".into(),
        json!(reference.map(|r| r.source.as_str())),
    );
    if !notices.is_empty() {
        data.insert("notices".into(), json!(notices));
    }
    Value::Object(data)
}

/// The `{time, close}` of each candle of a history answer that has both.
fn closes(data: &Map<String, Value>) -> Vec<Map<String, Value>> {
    let Some(Value::Array(candles)) = data.get("candles") else {
        return Vec::new();
    };
    candles
        .iter()
        .filter_map(|candle| {
            let time = candle.get("timestamp").and_then(epoch_seconds)?;
            let close = candle.get("close").and_then(as_number)?;
            let mut bar = Map::new();
            bar.insert("time".into(), json!(time));
            bar.insert("close".into(), json!(close));
            Some(bar)
        })
        .collect()
}
