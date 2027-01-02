//! The parts of an agent file as they are written: each field in the place
//! the web's exporter gives it, so a file reads the same whichever OpenAlgo
//! made it.

use crate::agent::routines::script::Chart;
use crate::agent::routines::triggers::WaitsFor;
use crate::error::Result;
use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::BTreeMap;

#[derive(Serialize)]
pub struct Manifest {
    pub format: &'static str,
    pub version: i64,
    pub openalgo_version: &'static str,
    pub exported_at: Value,
    pub scope: &'static str,
    pub chats: bool,
    pub counts: Counts,
}

/// What the file holds, for the trader who opens it.
#[derive(Serialize, Default)]
pub struct Counts {
    pub bots: usize,
    pub facts: usize,
    pub skills: usize,
    pub uploaded: usize,
    pub routines: usize,
    pub watches: usize,
    pub calls: usize,
    pub chats: usize,
    pub messages: usize,
}

#[derive(Serialize)]
pub struct BotDocument {
    pub key: String,
    pub builtin: bool,
    pub profile: Profile,
    pub switches: Switches,
}

#[derive(Serialize)]
pub struct Profile {
    pub name: String,
    pub description: Option<String>,
    pub instructions: Option<String>,
    pub color: Option<String>,
    pub face_color: Option<String>,
    pub shape: Option<String>,
    pub toolkits: Option<Vec<String>>,
    pub connectors: Option<Vec<String>>,
}

#[derive(Serialize)]
pub struct Switches {
    pub may_trade: bool,
    pub paper: bool,
    pub automations_on: bool,
    pub archived: bool,
    pub skills: Vec<String>,
}

#[derive(Serialize)]
pub struct Skill {
    pub name: String,
    pub description: String,
    pub body: String,
    pub enabled: bool,
    pub history: Vec<SkillChange>,
}

#[derive(Serialize)]
pub struct SkillChange {
    pub at: Value,
    pub actor: String,
    pub summary: String,
    pub before: Option<String>,
    pub after: Option<String>,
}

/// An automation. `may_trade` is the switch of one that places orders by
/// itself, which never goes into a file. `chart` is the desktop's: what its
/// `code`, in OpenScript, runs on.
#[derive(Serialize)]
pub struct Automation {
    pub name: String,
    pub task: String,
    pub trigger: &'static str,
    pub schedule: Option<Value>,
    pub event: Option<WaitsFor>,
    pub kind: &'static str,
    pub code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chart: Option<Chart>,
    pub check: Option<Looks>,
    pub address_hidden: bool,
    pub time_limit: Option<i64>,
    pub ai_runs_per_day: i64,
    pub enabled: bool,
    pub web_search: bool,
    pub may_trade: bool,
}

/// What an automation looks at first: a page, or what its code says.
#[derive(Serialize)]
pub struct Looks {
    #[serde(rename = "type")]
    pub kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

#[derive(Serialize)]
pub struct PriceWatch {
    pub symbol: String,
    pub exchange: String,
    pub condition: &'static str,
    pub level: f64,
    pub note: String,
    pub expires_at: Value,
}

#[derive(Serialize)]
pub struct Memory {
    pub notes: Vec<String>,
    pub archive: Vec<String>,
}

#[derive(Serialize)]
pub struct Journal {
    pub calls: Vec<Call>,
}

#[derive(Serialize)]
pub struct Call {
    pub at: Value,
    pub tool: String,
    pub line: String,
    pub outcome: String,
    pub paper: Option<bool>,
    pub order_ids: Vec<String>,
    pub chat: Option<String>,
}

#[derive(Serialize)]
pub struct Chat {
    pub title: Option<String>,
    pub surface: String,
    pub created_at: Value,
    pub messages: Vec<Message>,
}

#[derive(Serialize)]
pub struct Message {
    pub role: String,
    pub content: String,
    /// What wrote a message the trader did not type.
    pub origin: Option<String>,
    /// The name of the automation whose report it is. The desktop's own: the
    /// web writes a report as if the bot had said it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub report: Option<String>,
    pub created_at: Value,
    pub tools: Option<Value>,
}

#[derive(Serialize)]
pub struct Connectors {
    pub connectors: Vec<Connector>,
}

#[derive(Serialize)]
pub struct Connector {
    pub key: String,
    pub source: &'static str,
    pub module_slug: Option<&'static str>,
    pub title: String,
    pub url: String,
    pub address_hidden: bool,
    pub description: String,
    pub use_for: String,
    pub header_names: Vec<String>,
    pub auth_method: Option<&'static str>,
    /// What each of its tools may do here. An import takes none of it: there
    /// every tool asks first.
    pub tool_permissions: BTreeMap<String, &'static str>,
    pub default_permission: &'static str,
    pub enabled: bool,
}

#[derive(Serialize)]
pub struct Settings {
    pub settings: Map<String, Value>,
}

/// `value` as the web writes it: one space an indent.
pub fn text(value: &impl Serialize) -> Result<String> {
    let mut out = Vec::new();
    let one_space = serde_json::ser::PrettyFormatter::with_indent(b" ");
    value.serialize(&mut serde_json::Serializer::with_formatter(
        &mut out, one_space,
    ))?;
    Ok(String::from_utf8_lossy(&out).into_owned())
}
