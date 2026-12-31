//! The connectors the Agent may reach over MCP (the web's
//! `services/agent/mcp/registry.py`): the reviewed modules that ship with
//! the app joined with the trader's rows ([`join`]), and what one tool of a
//! connector may be used for ([`McpServerSpec::use_of`]).
//!
//! **What is offered.** The web asks the trader before a tool that may act,
//! and lets them allow, ask or block each one. The desktop has no such
//! permissions yet, so nothing that may act is offered at all:
//!
//! - of a module, the tools its review marks `read`;
//! - of a connector the trader added, a tool its server marks as only
//!   reading (`readOnlyHint`) and whose name is not an action's. The
//!   server's word only ever narrows: it opens nothing the name rules close.
//!   The rest wait, shown on the connector's page.
//!
//! And whoever added it, a tool named for an order or for moving money is
//! never offered or called ([`tool_names`]).
//!
//! A spec carries no header value, by design, only the names of the headers
//! a connector sends, and no per-tool argument rules: the server's own
//! `inputSchema` is the contract, read live and cached.

use super::store::{Row, Version};
use super::{modules, tool_names};
use crate::agent::contract::tool::{Surface, Surfaces};
use serde_json::{Map, Value};
use std::sync::Arc;
use std::time::Duration;

/// The one transport implemented: JSON-RPC 2.0 over HTTP POST, answered
/// with JSON or a short `text/event-stream`. The older HTTP+SSE transport is
/// deprecated, and stdio would start a process per server.
pub const TRANSPORT_STREAMABLE_HTTP: &str = "streamable-http";

/// The longest a tool listing, a session start or a connection test takes,
/// however long a tool call may (the web's `LIST_DEADLINE_S`).
const LIST_DEADLINE: Duration = Duration::from_secs(25);

/// How long a tool call on a connector the trader added may take: one that
/// renders a report can take minutes (the web's `CUSTOM_CALL_DEADLINE_S`).
const CUSTOM_CALL_DEADLINE: Duration = Duration::from_secs(120);

/// The most tools one connector may offer; a longer listing is cut here.
pub const MAX_TOOLS: usize = 100;

/// What a tool a server lists may be used for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolUse {
    /// The Agent may call it.
    Offered,
    /// It may act, so it waits for the trader's permissions: shown, never
    /// called.
    Waiting,
    /// Its name is an order's or moves money: shown as never offered.
    Withheld,
    /// Not a plain name, or one a review keeps hidden: not even shown.
    Dropped,
}

/// One external MCP server.
#[derive(Debug, Clone, PartialEq)]
pub struct McpServerSpec {
    /// What the model passes as `server`.
    pub key: String,
    /// A short name a trader reads on the settings page and in an error.
    pub title: String,
    /// The streamable-HTTP endpoint: https, or http to this computer for a
    /// connector the trader `added`.
    pub url: String,
    /// One or two sentences for the settings page.
    pub description: String,
    /// What the model should reach for this server for (the prompt).
    pub use_for: String,
    /// Data limits the model must state or respect (the prompt).
    pub caveats: String,
    /// Who runs the server, named in a failure so a trader knows the fault
    /// is not in their own setup.
    pub provider: String,
    pub transport: String,
    pub connect_timeout: Duration,
    pub read_timeout: Duration,
    /// One tool call's budget, its session start included. The call waits
    /// for its answer until this runs out, however long the server is
    /// silent; everything else has [`Self::list_deadline`].
    pub call_deadline: Duration,
    /// Extra attempts after a timeout, a failed connection or a 5xx. A tool
    /// call outside `reviewed_read_tools` is sent again only when it never
    /// left this computer, because the server could run it twice.
    pub max_retries: u32,
    /// Consecutive failed operations that pause the server. A listing, a
    /// session start or a reviewed read that times out pauses it at once.
    pub breaker_threshold: u32,
    pub breaker_cooldown: Duration,
    pub tools_cache_ttl: Duration,
    /// How long a failed tool-list fetch is remembered.
    pub negative_cache_ttl: Duration,
    /// When not empty, the only tools offered.
    pub allow_tools: Vec<String>,
    /// Tools never offered.
    pub deny_tools: Vec<String>,
    /// Tools a review found only to read. **Only a review sets this**, never
    /// a server's own word: a call to one of these is sent again after a
    /// timeout, a lost connection or a 5xx.
    pub reviewed_read_tools: Vec<String>,
    /// A connector the trader added, which no review has looked at: only
    /// what its server marks as only reading is offered, and http to this
    /// computer is allowed.
    pub added: bool,
    /// The headers sent with every request; their values are read for each
    /// operation (`store::credentials`).
    pub header_names: Vec<String>,
    /// What was saved when this was read: a changed address or header value,
    /// or another connector under the same key, makes a new client, and an
    /// operation begun before is refused.
    pub version: Version,
    pub surfaces: Surfaces,
}

impl McpServerSpec {
    /// A spec with the web's defaults for everything after `use_for`.
    pub fn new(key: &str, title: &str, url: &str, description: &str, use_for: &str) -> Self {
        McpServerSpec {
            key: key.into(),
            title: title.into(),
            url: url.into(),
            description: description.into(),
            use_for: use_for.into(),
            caveats: String::new(),
            provider: String::new(),
            transport: TRANSPORT_STREAMABLE_HTTP.into(),
            connect_timeout: Duration::from_secs(5),
            read_timeout: Duration::from_secs(10),
            call_deadline: Duration::from_secs(25),
            max_retries: 1,
            breaker_threshold: 3,
            breaker_cooldown: Duration::from_secs(60),
            tools_cache_ttl: Duration::from_secs(3600),
            negative_cache_ttl: Duration::from_secs(30),
            allow_tools: Vec::new(),
            deny_tools: Vec::new(),
            reviewed_read_tools: Vec::new(),
            added: false,
            header_names: Vec::new(),
            version: Version::default(),
            surfaces: Surfaces::ALL,
        }
    }

    /// The web's `__post_init__` checks: a spec that would fail at call
    /// time is refused when the registry is read instead.
    pub fn check(&self) -> Result<(), String> {
        let key_ok = self.key.len() >= 2
            && self.key.len() <= 32
            && self.key.starts_with(|c: char| c.is_ascii_lowercase())
            && self
                .key
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
        if !key_ok {
            return Err(format!(
                "MCP server key {:?} must be 2 to 32 lower-case letters, digits or underscores, starting with a letter",
                self.key
            ));
        }
        if !self.url_allowed() {
            return Err(format!(
                "MCP server {:?} needs an https URL, got {:?}",
                self.key, self.url
            ));
        }
        if self.transport != TRANSPORT_STREAMABLE_HTTP {
            return Err(format!(
                "MCP server {:?} uses unknown transport {:?}",
                self.key, self.transport
            ));
        }
        let durations = [
            self.connect_timeout,
            self.read_timeout,
            self.call_deadline,
            self.breaker_cooldown,
            self.tools_cache_ttl,
            self.negative_cache_ttl,
        ];
        if durations.iter().any(Duration::is_zero) {
            return Err(format!(
                "MCP server {:?}: every timeout must be positive",
                self.key
            ));
        }
        if self.breaker_threshold < 1 {
            return Err(format!(
                "MCP server {:?}: breaker_threshold must be >= 1",
                self.key
            ));
        }
        if let Some(both) = self
            .allow_tools
            .iter()
            .find(|t| self.deny_tools.contains(t))
        {
            return Err(format!(
                "MCP server {:?} both allows and denies: {}",
                self.key, both
            ));
        }
        if ![Surface::Chat, Surface::Chart, Surface::Voice]
            .iter()
            .any(|s| self.surfaces.contains(*s))
        {
            return Err(format!("MCP server {:?} names no surface", self.key));
        }
        Ok(())
    }

    /// https to any host, or http to this computer where that is allowed.
    fn url_allowed(&self) -> bool {
        use crate::agent::providers::base_url::{host_class, HostClass};
        let Ok(url) = url::Url::parse(&self.url) else {
            return false;
        };
        match (url.scheme(), host_class(&url)) {
            ("https", Some(HostClass::Loopback | HostClass::Other)) => true,
            ("http", Some(HostClass::Loopback)) => self.added,
            _ => false,
        }
    }

    /// How long a tool listing, a session start or a connection test may
    /// take in all.
    pub fn list_deadline(&self) -> Duration {
        LIST_DEADLINE.min(self.call_deadline)
    }

    /// Whether the name rules, the denylist and the allowlist let a tool
    /// through: deny wins, an empty allowlist lets everything else through.
    pub fn offers(&self, tool: &str) -> bool {
        tool_names::is_plain(tool)
            && !tool_names::is_trading_action(tool)
            && !self.deny_tools.iter().any(|t| t == tool)
            && (self.allow_tools.is_empty() || self.allow_tools.iter().any(|t| t == tool))
    }

    /// What a tool, as its server lists it, may be used for.
    pub fn use_of(&self, tool: &Map<String, Value>) -> ToolUse {
        let name = tool.get("name").and_then(Value::as_str).unwrap_or("");
        if !self.offers(name) {
            let shown = tool_names::is_plain(name) && tool_names::is_trading_action(name);
            return if shown {
                ToolUse::Withheld
            } else {
                ToolUse::Dropped
            };
        }
        let may_act = tool_names::is_named_for_action(name)
            || hint(tool, "readOnlyHint") != Some(true)
            || hint(tool, "destructiveHint") == Some(true);
        if self.added && may_act {
            ToolUse::Waiting
        } else {
            ToolUse::Offered
        }
    }
}

/// One of a tool's annotations, when the server states it as a switch.
pub fn hint(tool: &Map<String, Value>, name: &str) -> Option<bool> {
    tool.get("annotations")?.get(name)?.as_bool()
}

/// Where a connector comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// A module that ships with OpenAlgo: only its switch is the trader's.
    Builtin,
    /// Added by the trader.
    Custom,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Source::Builtin => "builtin",
            Source::Custom => "custom",
        }
    }
}

/// One connector: what reaches it, where it came from and its switch.
#[derive(Debug, Clone)]
pub struct Connector {
    pub spec: Arc<McpServerSpec>,
    pub source: Source,
    pub enabled: bool,
    /// What is saved about it; a module's server has no row until the
    /// trader first tests or switches it.
    pub row: Option<Row>,
}

/// The modules' servers and then the trader's connectors, oldest first.
///
/// `rows` is `None` when they could not be read: then every connector is
/// off, a module's included, because the trader may have switched it off.
pub fn join(rows: Option<Vec<Row>>) -> Vec<Connector> {
    let readable = rows.is_some();
    let (own, custom): (Vec<Row>, Vec<Row>) = rows
        .unwrap_or_default()
        .into_iter()
        .partition(|row| row.source == Source::Builtin);
    let shipped = modules::all()
        .iter()
        .flat_map(|m| m.servers.iter().map(move |s| (m, s)))
        .map(|(module, server)| {
            let row = own.iter().find(|row| row.key == server.key).cloned();
            let mut spec = server.spec(module);
            spec.version = row.as_ref().map_or_else(Version::default, Row::version);
            Connector {
                spec: Arc::new(spec),
                source: Source::Builtin,
                enabled: readable && row.as_ref().map_or(module.default_enabled, |r| r.enabled),
                row,
            }
        });
    let added = custom.into_iter().map(|row| Connector {
        spec: Arc::new(custom_spec(&row)),
        source: Source::Custom,
        enabled: row.enabled,
        row: Some(row),
    });
    shipped
        .chain(added)
        .filter(|c| {
            c.spec
                .check()
                .inspect_err(|why| tracing::error!("Connector not loaded: {}", why))
                .is_ok()
        })
        .collect()
}

/// What reaches a connector the trader added, or is adding.
pub fn custom_spec(row: &Row) -> McpServerSpec {
    let host = url::Url::parse(&row.url)
        .ok()
        .and_then(|url| url.host_str().map(str::to_string))
        .unwrap_or_default();
    McpServerSpec {
        call_deadline: CUSTOM_CALL_DEADLINE,
        deny_tools: modules::hidden_at(&host),
        added: true,
        header_names: row.header_names.clone(),
        version: row.version(),
        ..McpServerSpec::new(
            &row.key,
            &row.title,
            &row.url,
            &row.description,
            &row.use_for,
        )
    }
}
