//! What every Agent tool implements and what it is given (the web's
//! `tools/base.py` and the `ToolContext` of `tools/__init__.py`).
//!
//! A tool is a name, a description and a JSON schema the model reads, the
//! surfaces it is offered on (through its [`ToolGroup`], the web's
//! toolkit), whether a run pauses for the trader's approval before it runs,
//! and an async [`AgentTool::call`] that gets a [`ToolCtx`] and the model's
//! arguments and answers with a [`ToolOutcome`].
//!
//! Run state lives on the context, never in an argument the model could
//! set: the trader's API key, the run's ids, the trading switch, analyzer
//! mode, the chart the trader has open, the viz side channel and the
//! cancellation token.

use super::outside::OutsideText;
use super::viz::VizSink;
pub use crate::agent::data::results::TurnResults;
pub use crate::agent::openui::web_pages::WebPages;
use crate::agent::routines::alone::Allowance;
use crate::agent::skills::run::RunSkills;
use crate::agent::switches::Switch;
use crate::agent::tools::phrases::{self, Working};
use crate::agent::unattended::StartedFor;
use crate::agent::words::said_by_trader;
use crate::security::Secret;
use crate::state::AppState;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use parking_lot::Mutex;
use serde_json::{Map, Value};
use std::borrow::Cow;
use std::collections::BTreeSet;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

/// The most characters one tool result may hand the model (the web's
/// `MAX_JSON_CHARS`). Larger results come back as a well-formed truncation
/// envelope ([`super::json::dumps_capped`]).
pub const MAX_RESULT_CHARS: usize = 12_000;

/// Where a run is served.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Surface {
    /// The `/agent` conversation page.
    Chat,
    /// The `/charts` Assistant panel.
    Chart,
    /// A spoken turn (`docs/design/56-voice-agent`); shares chat's tools.
    Voice,
}

impl Surface {
    pub fn as_str(self) -> &'static str {
        match self {
            Surface::Chat => "chat",
            Surface::Chart => "chart",
            Surface::Voice => "voice",
        }
    }

    /// The web's `_normalise_surface` plus its check: a known name, case and
    /// spaces ignored; `None` for anything else.
    pub fn parse(raw: &str) -> Option<Surface> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "chat" => Some(Surface::Chat),
            "chart" => Some(Surface::Chart),
            "voice" => Some(Surface::Voice),
            _ => None,
        }
    }
}

/// A set of surfaces (the web's `ALL_SURFACES`, `CHAT_ONLY` and the rest).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Surfaces {
    chat: bool,
    chart: bool,
    voice: bool,
}

impl Surfaces {
    pub const ALL: Surfaces = Surfaces::of(true, true, true);
    pub const CHAT_ONLY: Surfaces = Surfaces::of(true, false, false);
    pub const CHART_ONLY: Surfaces = Surfaces::of(false, true, false);
    pub const CHAT_AND_CHART: Surfaces = Surfaces::of(true, true, false);

    pub const fn of(chat: bool, chart: bool, voice: bool) -> Surfaces {
        Surfaces { chat, chart, voice }
    }

    pub fn contains(self, s: Surface) -> bool {
        match s {
            Surface::Chat => self.chat,
            Surface::Chart => self.chart,
            Surface::Voice => self.voice,
        }
    }
}

/// A run capability a tool group may require (the web's `CAPABILITIES`).
/// Withholding the group is the whole enforcement: a tool that is not
/// built has no schema, so the model cannot call it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Capability {
    /// `trading_enabled`: the order tools.
    Trading,
    /// `web_search_enabled`: the web search tools.
    WebSearch,
    /// `mcp_enabled`: the external data (MCP) tools.
    Mcp,
}

/// The capabilities a run was given, each already ANDed with the trader's
/// own setting by the run builder, so a request cannot ask past a switch
/// that is off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Capabilities {
    pub trading_enabled: bool,
    pub web_search_enabled: bool,
    pub mcp_enabled: bool,
}

impl Capabilities {
    pub fn has(&self, c: Capability) -> bool {
        match c {
            Capability::Trading => self.trading_enabled,
            Capability::WebSearch => self.web_search_enabled,
            Capability::Mcp => self.mcp_enabled,
        }
    }
}

/// What a run's bot narrows, read once with the bot when the run is built
/// (the web's `bots.scoped`). The default narrows nothing.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BotScope {
    /// The bot; none is the built-in one.
    pub bot_id: Option<i64>,
    /// The toolkits it may use; none is every one.
    pub toolkits: Option<BTreeSet<String>>,
    /// Those this run is not offered all the same, whatever its bot may use
    /// (the web's `offered_toolkits`).
    pub withheld: &'static [&'static str],
    /// The connectors it may reach; none is every one switched on.
    pub connectors: Option<BTreeSet<String>>,
    /// Its orders and account reads go to the sandbox, whatever analyzer
    /// mode says (`services::sandbox_only`). Decided when the run is built
    /// and never widened while it goes on.
    pub sandbox_only: bool,
    /// The skills it has on, and the ones it could have.
    pub skills: RunSkills,
    /// The run may place orders nobody is asked about, so it has no skill at
    /// all: none of `skills`, and none the bot wrote itself
    /// ([`crate::agent::routines::alone`]).
    pub no_skills: bool,
    /// The bot sets itself up in this answer ([`crate::agent::bots::setup`]).
    pub setting_up: bool,
}

impl BotScope {
    /// Whether the run may use the toolkit `key`: what decides which tools it
    /// is offered, and what it is told of them.
    pub fn may_use(&self, key: &str) -> bool {
        !self.withheld.contains(&key) && self.toolkits.as_ref().is_none_or(|t| t.contains(key))
    }

    /// Whether the bot may reach the connector `key`.
    pub fn may_reach(&self, key: &str) -> bool {
        self.connectors.as_ref().is_none_or(|c| c.contains(key))
    }
}

/// One toolkit: a group of tools offered together (the web's
/// `ToolkitSpec`). Adding a toolkit is one file plus one line in
/// [`crate::agent::tools::TOOLKITS`].
pub struct ToolGroup {
    /// Stable key, unique across the registry (`market`, `orders`, ...).
    pub key: &'static str,
    pub surfaces: Surfaces,
    /// Every capability here must be on for the group to be built.
    pub requires: &'static [Capability],
    /// Lower is offered first; ties break on `key`.
    pub order: u16,
    /// One line for logs and the settings page.
    pub description: &'static str,
    /// Builds the group's tools for one run.
    pub build: fn(&ToolCtx) -> Vec<Arc<dyn AgentTool>>,
}

impl ToolGroup {
    /// The web's `ToolkitSpec.matches`: the surface is one of the group's,
    /// and every required capability is on (absent means off).
    pub fn matches(&self, surface: Surface, caps: &Capabilities) -> bool {
        self.surfaces.contains(surface) && self.requires.iter().all(|c| caps.has(*c))
    }
}

/// What the model is told about a tool.
#[derive(Debug, Clone)]
pub struct ToolSpec {
    /// The registered name (`get_quote`, `place_order`).
    pub name: &'static str,
    /// The description the model reads; the web's docstring, verbatim.
    pub description: Cow<'static, str>,
    /// The arguments as a JSON schema object (`type`, `properties`,
    /// `required`), the shape agno builds from the web's signature.
    pub parameters: Value,
    /// The run pauses for the trader's approval before this tool runs (the
    /// web's `requires_confirmation_tools`). Static: content can never waive
    /// it.
    pub needs_approval: bool,
}

impl ToolSpec {
    /// The arguments the tool cannot run without (`required` in the schema;
    /// the web reads them off the method signature).
    pub fn required(&self) -> Vec<&str> {
        self.parameters
            .get("required")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default()
    }
}

/// How a tool call ended, as the model reads it.
#[derive(Debug, Clone, PartialEq)]
pub enum ToolOutcome {
    /// The tool ran. The text is what the model reads: a JSON result from
    /// [`super::json::dumps_capped`] or a one-line confirmation.
    Ok(String),
    /// The call was refused or failed in a way the model can act on (the
    /// web's `RetryAgentRun`): the text names what to correct. The run goes
    /// on; the stream reports the call as not ok.
    Retry(String),
}

impl ToolOutcome {
    /// A result serialised safely and within [`MAX_RESULT_CHARS`].
    pub fn json(value: &Value) -> ToolOutcome {
        ToolOutcome::Ok(super::json::dumps_capped(value, MAX_RESULT_CHARS))
    }

    /// [`ToolOutcome::json`] for a struct or an ordered map, so the model
    /// reads the keys in the web's order (a `Value` map is sorted).
    pub fn json_ordered<T: serde::Serialize + ?Sized>(value: &T) -> ToolOutcome {
        ToolOutcome::Ok(super::json::dumps_capped_ordered(value, MAX_RESULT_CHARS))
    }

    /// An argument the tool itself refuses, worded as every refusal is (the
    /// web's `invalid_argument`).
    pub fn invalid_argument(field: &str, reason: &str, fix: Option<&str>) -> ToolOutcome {
        let mut message = format!("The '{}' argument is invalid: {}", field, reason);
        if let Some(fix) = fix.filter(|f| !f.is_empty()) {
            message.push(' ');
            message.push_str(fix);
        }
        ToolOutcome::Retry(message)
    }

    pub fn text(&self) -> &str {
        match self {
            ToolOutcome::Ok(t) | ToolOutcome::Retry(t) => t,
        }
    }

    pub fn into_text(self) -> String {
        match self {
            ToolOutcome::Ok(t) | ToolOutcome::Retry(t) => t,
        }
    }

    pub fn is_ok(&self) -> bool {
        matches!(self, ToolOutcome::Ok(_))
    }
}

/// What the trader's approval card shows of a paused call.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Card {
    /// The arguments as shown.
    pub args: Map<String, Value>,
    /// What the card could not show as it will be used. Approve stays off
    /// while this is not empty (the requirement's `missing`).
    pub unshown: Vec<String>,
}

impl Card {
    /// The arguments with every secret removed and every size bounded.
    pub fn redacted(args: &Map<String, Value>) -> Card {
        Card {
            args: crate::agent::redact::redact_map(args),
            unshown: Vec::new(),
        }
    }
}

/// What the trader is asked about before one call does it, drawn up by its
/// tool: a change to what a bot keeps, a request to a connector.
#[derive(Debug, Clone, PartialEq)]
pub struct Asked {
    /// The change as it will be made, not the model's words for it.
    pub card: Card,
    /// Names that change. The approved call is run with it, and makes no
    /// other.
    pub mark: String,
    /// Why the trader is asked, as the card tells them.
    pub reason: &'static str,
    /// What the audit trail keeps of the decision, the secrets in it taken
    /// out there. None of what a bot keeps: its own history tells that, and
    /// goes with the bot.
    pub on_record: Option<Map<String, Value>>,
}

/// One Agent tool.
#[async_trait]
pub trait AgentTool: Send + Sync {
    fn spec(&self) -> &ToolSpec;

    /// Run the tool. Arguments have already been normalised and checked
    /// against the schema (`agent::tool_guard`): a call missing a required
    /// argument never reaches here. Long work watches `ctx.cancel`.
    async fn call(&self, ctx: &ToolCtx, args: Map<String, Value>) -> ToolOutcome;

    /// What the trader is asked before this call, of a tool whose spec asks
    /// for nothing or that [draws every card itself](Self::draws_its_card).
    /// Read when the call gets its turn, after what the calls before it in
    /// the same step have read.
    ///
    /// It adds an approval and never takes one away
    /// ([`ToolSpec::needs_approval`]). Where it cannot tell, it asks; a call
    /// that changes nothing, or is refused anyway, needs no question.
    async fn asks(&self, _ctx: &ToolCtx, _args: &Map<String, Value>) -> Option<Asked> {
        None
    }

    /// Run a call the trader approved on the card of [`AgentTool::asks`].
    /// `mark` is that card's: what it does not name any more is refused.
    async fn call_approved(
        &self,
        ctx: &ToolCtx,
        args: Map<String, Value>,
        _mark: &str,
    ) -> ToolOutcome {
        self.call(ctx, args).await
    }

    /// Whether [`AgentTool::asks`] may hold a call of this tool for the
    /// trader. The model is then sent the tool whole, as one that always asks
    /// (`agent::tools::directory`).
    fn may_ask(&self) -> bool {
        false
    }

    /// Whether the trader is asked about this tool, which needs an approval,
    /// only by the card of [`AgentTool::asks`]. A call it draws none for
    /// cannot be made as it stands, and is answered at once with why.
    ///
    /// SECURITY: such a tool does nothing in [`AgentTool::call`], which runs
    /// without an approval; it acts in [`AgentTool::call_approved`] alone.
    fn draws_its_card(&self) -> bool {
        false
    }

    /// Whether a call with these arguments changes something the trader owns
    /// or their bot keeps (the web's `write_actions.writes`). The chat says
    /// when such a call did not go through, also while it hides its steps.
    fn changes(&self, _args: &Map<String, Value>) -> bool {
        self.spec().needs_approval
    }

    /// Whether all this call does is add something that runs nothing and
    /// replaces nothing there is, so that a chat at Full access may let it
    /// through with no card (`agent::bots::levels`). `args` are as the model
    /// sent them; what they do not say clearly is a no. Asked only of a tool
    /// whose spec needs approval; an order never says so.
    fn only_saves(&self, _args: &Map<String, Value>) -> bool {
        false
    }

    /// The answer ends once this tool has run: what comes next is the
    /// trader's. A call that needs approval beside it is not asked for,
    /// since what the trader says may change it.
    fn ends_answer(&self) -> bool {
        false
    }

    /// The approval card of a paused call (its requirement, and the
    /// decision row). The tool still runs on the arguments as sent. A tool
    /// that saves what the trader reads shows it whole instead
    /// ([`crate::agent::tools::save_card`]).
    fn card(&self, args: &Map<String, Value>) -> Card {
        Card::redacted(args)
    }

    /// What a call with these arguments is doing, in the trader's words, for
    /// the line under the answer. A tool added without a row in
    /// [`crate::agent::tools::phrases`] fails a test there.
    fn at_work(&self, args: &Map<String, Value>) -> Working {
        phrases::working(self.spec().name, args)
    }

    /// The arguments as the chat's list of tool calls shows and keeps them,
    /// every secret removed and every size bounded. A tool that knows where
    /// else a secret may stand takes it out first.
    fn listed_args(&self, args: &Map<String, Value>) -> Map<String, Value> {
        crate::agent::redact::redact_map(args)
    }
}

/// What the trader typed for a turn, with what they sent into it since. Its
/// clones are one text: a tool built before a message came knows its words.
/// The model's questions on an answered card are not among them
/// ([`crate::agent::words::said_by_trader`]).
#[derive(Debug, Clone, Default)]
pub struct OperatorWords(Arc<Mutex<String>>);

impl OperatorWords {
    pub fn text(&self) -> String {
        self.0.lock().clone()
    }

    /// The trader sent more while the answer was written.
    pub fn add(&self, typed: &str) {
        let mut text = self.0.lock();
        text.push_str("\n\n");
        text.push_str(&said_by_trader(typed));
    }
}

impl From<String> for OperatorWords {
    fn from(typed: String) -> OperatorWords {
        OperatorWords(Arc::new(Mutex::new(said_by_trader(&typed))))
    }
}

impl From<&str> for OperatorWords {
    fn from(typed: &str) -> OperatorWords {
        typed.to_string().into()
    }
}

/// Everything a tool knows about the run it serves (the web's
/// `ToolContext` plus what `tools/base.py` gives a toolkit).
pub struct ToolCtx {
    /// The app: services, databases, the in-process `/api/v1`.
    pub app: Arc<AppState>,
    pub surface: Surface,
    /// The `ag_conversation` row, for audit rows; `None` on a surface that
    /// stores nothing.
    pub conversation_id: Option<i64>,
    pub run_id: String,
    pub session_id: String,
    /// When the trader's request came in that this context serves: their
    /// approval, for the calls it lets run. The duplicate-order check counts
    /// to it, not to the time a call gets its turn.
    pub approved_at: DateTime<Utc>,
    /// The signed-in OpenAlgo user.
    pub user_id: String,
    /// The trader's OpenAlgo API key: the in-process `/api/v1` resolves the
    /// user, broker and session from it. Never in an argument, a prompt or
    /// a result.
    pub api_key: Secret,
    pub caps: Capabilities,
    /// The trader's switches that keep an ability of this run off, for the
    /// card that names one (`tools::settings_card`).
    pub switches_off: Vec<Switch>,
    /// What the run's bot narrows.
    pub scope: BotScope,
    /// Whether the run's orders go to the sandbox, as it stood when the run
    /// was built: analyzer mode, or a bot that trades there (the risk guard
    /// and the prompt; it never selects tools).
    pub analyzer_mode: bool,
    /// The trader's own message for this turn: the web search taint
    /// boundary builds every outbound query from it.
    pub operator_message: OperatorWords,
    /// The trader's earlier messages in the conversation, redacted and
    /// bounded (`chat::operator_history`): the web tools may take words and
    /// addresses from them too, never from a reply or a file. Empty where
    /// a surface has none.
    pub operator_history: String,
    /// What the `/charts` panel sent about its chart (chart surface).
    pub chart_context: Option<Map<String, Value>>,
    /// Where a rendering tool leaves its frame (charts, cards, OpenUI,
    /// chart commands), so the payload never travels through the model.
    pub viz: VizSink,
    /// What this turn's tools read, for `show_data`.
    pub results: TurnResults,
    /// The web pages this turn's web steps returned or opened, the only
    /// ones a view may cite.
    pub pages: WebPages,
    /// Whether a tool of this run has answered with text from outside.
    pub outside: OutsideText,
    /// What OpenAlgo started this run for, where no trader asked. Their
    /// message is then `operator_message` no more than it is the one that
    /// started it: that holds the last words they typed in the chat.
    pub unattended: Option<StartedFor>,
    /// The approvals it may still give itself, where its automation trades on
    /// its own. None for every other run, and for one that goes on after a
    /// card.
    pub alone: Option<Arc<Allowance>>,
    /// A paired chat app asked, and the answer is read there as text: it shows
    /// no card.
    pub chat_app: bool,
    /// It was asked where others read along, so `operator_message` lets no view
    /// send a value to a connector.
    pub among_others: bool,
    /// Cancelled when the trader stops the turn, the client goes away, the
    /// turn runs past its limit, or the app locks.
    pub cancel: CancellationToken,
}

impl ToolCtx {
    /// When the call that runs now was approved: by the trader, or by its
    /// automation's own switch.
    pub fn call_approved_at(&self) -> DateTime<Utc> {
        let alone = self.alone.as_ref().and_then(|alone| alone.approved_at());
        alone.unwrap_or(self.approved_at)
    }

    /// The context of a read the page makes itself, outside any answer: it
    /// can neither trade, search nor draw.
    pub fn for_page(app: &Arc<AppState>, user: &str, api_key: Secret) -> ToolCtx {
        ToolCtx {
            app: app.clone(),
            surface: Surface::Chat,
            conversation_id: None,
            run_id: String::new(),
            session_id: String::new(),
            approved_at: app.now(),
            user_id: user.to_string(),
            api_key,
            caps: Capabilities::default(),
            scope: BotScope::default(),
            switches_off: Vec::new(),
            analyzer_mode: false,
            operator_message: OperatorWords::default(),
            operator_history: String::new(),
            chart_context: None,
            viz: VizSink::none(),
            results: TurnResults::none(),
            pages: WebPages::beside(app.server_config().host_server.as_deref()),
            outside: OutsideText::default(),
            unattended: None,
            alone: None,
            chat_app: false,
            among_others: false,
            cancel: CancellationToken::new(),
        }
    }
}

impl std::fmt::Debug for ToolCtx {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ToolCtx")
            .field("surface", &self.surface)
            .field("conversation_id", &self.conversation_id)
            .field("run_id", &self.run_id)
            .field("caps", &self.caps)
            .field("scope", &self.scope)
            .field("analyzer_mode", &self.analyzer_mode)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surfaces_parse_like_the_web() {
        assert_eq!(Surface::parse(" Chart "), Some(Surface::Chart));
        assert_eq!(Surface::parse("VOICE"), Some(Surface::Voice));
        assert_eq!(Surface::parse("panel"), None);
        assert!(Surfaces::CHAT_AND_CHART.contains(Surface::Chart));
        assert!(!Surfaces::CHAT_AND_CHART.contains(Surface::Voice));
    }

    #[test]
    fn a_group_needs_its_surface_and_every_capability() {
        fn none(_: &ToolCtx) -> Vec<Arc<dyn AgentTool>> {
            Vec::new()
        }
        let orders = ToolGroup {
            key: "orders",
            surfaces: Surfaces::ALL,
            requires: &[Capability::Trading],
            order: 50,
            description: "",
            build: none,
        };
        let off = Capabilities::default();
        let on = Capabilities {
            trading_enabled: true,
            ..Default::default()
        };
        assert!(!orders.matches(Surface::Chat, &off));
        assert!(orders.matches(Surface::Chart, &on));
        let chart = ToolGroup {
            key: "chart",
            surfaces: Surfaces::CHART_ONLY,
            requires: &[],
            order: 5,
            description: "",
            build: none,
        };
        assert!(!chart.matches(Surface::Chat, &on));
    }

    #[test]
    fn a_refused_argument_reads_as_the_web_words_it() {
        assert_eq!(
            ToolOutcome::invalid_argument("exchange", "NSEX is not an exchange.", Some("Use NSE.")),
            ToolOutcome::Retry(
                "The 'exchange' argument is invalid: NSEX is not an exchange. Use NSE.".into()
            )
        );
        assert_eq!(
            ToolOutcome::invalid_argument("x", "bad.", None).text(),
            "The 'x' argument is invalid: bad."
        );
    }

    /// A `Value` map is written sorted; a struct keeps the web's order.
    #[test]
    fn a_result_keeps_its_order_only_when_it_has_one() {
        #[derive(serde::Serialize)]
        struct Reply {
            status: &'static str,
            orderid: &'static str,
        }
        let v = serde_json::json!({"status": "success", "orderid": "1"});
        assert_eq!(
            ToolOutcome::json(&v).text(),
            r#"{"orderid":"1","status":"success"}"#
        );
        let r = Reply {
            status: "success",
            orderid: "1",
        };
        assert_eq!(
            ToolOutcome::json_ordered(&r).text(),
            r#"{"status":"success","orderid":"1"}"#
        );
    }
}
