//! The connectors that ship with OpenAlgo: reviewed module files, embedded
//! in the app (the web's `mcp_connectors/` and `mcp/modules.py`).
//!
//! NSE India's two servers are the only module. A module's title, address,
//! limits and tools always come from its file, never from what is saved or
//! from what the server says: only a tool the file marks `read` is offered.
//! The files are the web's (less a support address). The web checks a module
//! as it starts, because a vendor's folder may be dropped in beside it; here
//! `tests/rules.rs` holds each embedded file to the same rules.

use super::registry::McpServerSpec;
use serde::Deserialize;
use std::sync::LazyLock;
use std::time::Duration;

const FILES: [&str; 1] = [include_str!("connectors/nse.json")];

/// One reviewed module, as its file describes it.
#[derive(Debug, Deserialize)]
pub struct Module {
    pub slug: String,
    pub vendor: String,
    pub homepage: String,
    pub terms_url: String,
    pub privacy_url: String,
    pub data_disclaimer: String,
    pub module_version: String,
    pub default_enabled: bool,
    pub name: String,
    pub summary: String,
    pub description: String,
    pub highlights: Vec<Highlight>,
    pub category: String,
    pub servers: Vec<ModuleServer>,
}

#[derive(Debug, Deserialize)]
pub struct Highlight {
    pub title: String,
    pub text: String,
}

/// One server of a module.
#[derive(Debug, Deserialize)]
pub struct ModuleServer {
    pub key: String,
    pub title: String,
    pub description: String,
    pub use_for: String,
    pub caveats: String,
    pub url: String,
    pub host: String,
    pub limits: Limits,
    pub tools: Vec<ModuleTool>,
}

#[derive(Debug, Deserialize)]
pub struct Limits {
    pub connect_timeout_s: u64,
    pub read_timeout_s: u64,
    pub call_deadline_s: u64,
    pub breaker_threshold: u32,
}

/// A tool the review looked at.
#[derive(Debug, Deserialize)]
pub struct ModuleTool {
    pub name: String,
    #[serde(default)]
    pub title: String,
    pub access: Access,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Access {
    /// Only reads: offered, and sent again after a failure.
    Read,
    /// Never offered.
    Hidden,
}

static MODULES: LazyLock<Vec<Module>> = LazyLock::new(|| {
    FILES
        .iter()
        .filter_map(|file| {
            serde_json::from_str(file)
                .inspect_err(|e| tracing::error!("A connector module could not be read: {}", e))
                .ok()
        })
        .collect()
});

/// Every module, in the order the page lists them.
pub fn all() -> &'static [Module] {
    &MODULES
}

/// The module and server a connector key belongs to.
pub fn server(key: &str) -> Option<(&'static Module, &'static ModuleServer)> {
    all()
        .iter()
        .find_map(|m| Some((m, m.servers.iter().find(|s| s.key == key)?)))
}

/// The tools the modules at `host` keep hidden: a connector the trader adds
/// at a reviewed server's own address gets none of them either.
pub fn hidden_at(host: &str) -> Vec<String> {
    all()
        .iter()
        .flat_map(|m| &m.servers)
        .filter(|s| s.host.eq_ignore_ascii_case(host))
        .flat_map(|s| s.named(Access::Hidden))
        .collect()
}

impl ModuleServer {
    /// The tools the review lets the Agent call.
    pub fn offered(&self) -> impl Iterator<Item = &ModuleTool> {
        self.tools.iter().filter(|t| t.access == Access::Read)
    }

    fn named(&self, access: Access) -> Vec<String> {
        self.tools
            .iter()
            .filter(|t| t.access == access)
            .map(|t| t.name.clone())
            .collect()
    }

    /// What the client needs to reach this server: its reviewed read tools
    /// and nothing else.
    pub fn spec(&self, module: &Module) -> McpServerSpec {
        McpServerSpec {
            caveats: self.caveats.clone(),
            provider: module.vendor.clone(),
            connect_timeout: Duration::from_secs(self.limits.connect_timeout_s),
            read_timeout: Duration::from_secs(self.limits.read_timeout_s),
            call_deadline: Duration::from_secs(self.limits.call_deadline_s),
            breaker_threshold: self.limits.breaker_threshold,
            allow_tools: self.named(Access::Read),
            deny_tools: self.named(Access::Hidden),
            reviewed_read_tools: self.named(Access::Read),
            ..McpServerSpec::new(
                &self.key,
                &self.title,
                &self.url,
                &self.description,
                &self.use_for,
            )
        }
    }
}
