//! Bots: a name, a job, instructions of their own, a model and what they
//! may use (the web's `services/agent/bots.py`, `bot_history.py` and the bot
//! part of `database/agent_db.py`).
//!
//! Every chat belongs to a bot. One with no `bot_id` belongs to the built-in
//! bot: a bot like any other, kept in a row of its own that is neither
//! archived nor deleted.
//!
//! A bot narrows a run and never widens it: its toolkits and connectors are
//! an allow-list over what the run would get otherwise, and its trading
//! switch can only take the order tools away. The order limits, the kill
//! switch and the account's trading switch are the account's, and hold for
//! every bot.
//!
//! - [`store`]: the tables (migration `127_agent_bots`) and their SQL.
//! - [`checks`]: what a request may set. [`history`]: what changed, in
//!   words. [`service`]: what the routes call.
//! - [`memory`]: the facts it keeps across chats. [`learned_skills`]: how
//!   the trader wants a kind of task done. [`lasting`]: when a change to
//!   either waits for the trader. [`kept`]: what an answer is told of them.
//! - [`journal`]: what it did on one day, read and never written.
//! - [`levels`]: whether its saves ask the trader first.
//! - [`setup`]: what a new bot proposes to be, in its first chat.
//! - `chat/build.rs` reads the bot of a turn, once, when the turn starts.

pub mod checks;
pub mod history;
pub mod journal;
pub mod kept;
pub mod lasting;
pub mod learned_skills;
pub mod levels;
pub mod memory;
pub mod notice;
pub mod service;
pub mod setup;
pub mod store;
#[cfg(test)]
pub(in crate::agent) mod tests;

use crate::agent::contract::tool::{BotScope, Surface, ToolGroup};
use crate::agent::prompts::PromptSection;
use crate::agent::reply::Refusal;
use crate::agent::skills::run::RunSkills;
use serde_json::{json, Value};
use std::collections::BTreeSet;

/// What the built-in bot is called until the trader names it.
pub const BUILTIN_NAME: &str = "OpenAlgo";

/// How a route names the built-in bot where another is named by its id.
pub const BUILTIN_REF: &str = "builtin";

pub const NOT_FOUND: &str = "Bot not found";

/// The answer to archiving or deleting the built-in bot.
pub const BUILTIN_STAYS: &str = "The built-in bot answers every chat without a bot of its own, so it cannot be archived or deleted.";

/// The toolkits no bot is set up with: `orders` follows its trading switch,
/// `skills` and `skill_card` which skills are on for it and which are not,
/// `show_data` draws only what the answer's own reads returned, `sdk_guide`
/// reads a guide of OpenAlgo's own that every bot's prompt names (a prompt
/// without the tool holds the whole guide), `usage` reads only the usage
/// ledger's totals, `settings_card` names a switch that is off, `bot_setup` is
/// there only in the chat a new bot sets itself up in, and `backtest` comes with
/// its skill.
const NOT_CHOSEN: &[&str] = &[
    "orders",
    "skills",
    "skill_card",
    "show_data",
    "sdk_guide",
    "usage",
    "settings_card",
    "bot_setup",
    "backtest",
];

/// One bot, whole.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Bot {
    /// None for the built-in bot.
    pub id: Option<i64>,
    pub name: String,
    /// Its job in one line.
    pub description: Option<String>,
    /// Its own instructions, added to the system prompt.
    pub instructions: Option<String>,
    pub color: Option<String>,
    pub face_color: Option<String>,
    pub shape: Option<String>,
    /// None runs on the default model.
    pub model_id: Option<i64>,
    /// None leaves the model's own.
    pub reasoning_effort: Option<String>,
    /// The toolkits it may use; none is every one.
    pub toolkits: Option<Vec<String>>,
    /// The connectors it may reach; none is every one switched on.
    pub connectors: Option<Vec<String>>,
    /// The skills turned on for it; none is none of them.
    pub skills: Option<Vec<String>>,
    /// Whether its answers may be offered the order tools at all.
    pub may_trade: bool,
    /// Its orders and account reads go to the sandbox, whatever analyzer
    /// mode says (`paper` on the wire, the web's name).
    pub sandbox: bool,
    /// Put away: it answers nothing until it is restored.
    pub archived: bool,
    /// Whether its automations may start
    /// ([`switches`](crate::agent::routines::switches)).
    pub automations_on: bool,
    pub position: i64,
    /// As stored (`conversations::store::stamp`).
    pub created_at: String,
    pub updated_at: String,
}

impl Bot {
    /// A bot before the trader sets anything: it may not trade.
    pub(in crate::agent) fn blank() -> Bot {
        Bot {
            automations_on: true,
            ..Bot::default()
        }
    }

    /// The web's `bot_to_dict`.
    pub fn to_json(&self) -> Value {
        use crate::agent::conversations::store::iso;
        json!({
            "id": self.id,
            "name": self.name,
            "description": self.description,
            "instructions": self.instructions,
            "color": self.color,
            "face_color": self.face_color,
            "shape": self.shape,
            "model_id": self.model_id,
            "reasoning_effort": self.reasoning_effort,
            "toolkits": self.toolkits,
            "connectors": self.connectors,
            "skills": self.skills,
            "may_trade": self.may_trade,
            "paper": self.sandbox,
            "automations_on": self.automations_on,
            "archived": self.archived,
            "position": self.position,
            "created_at": iso(&self.created_at),
            "updated_at": iso(&self.updated_at),
        })
    }

    /// What its runs are narrowed to. The toolkits no bot is set up with are
    /// offered as they would be without one. `sandbox_only` is true already
    /// for a run that was bound to the sandbox when it paused. Its skills are
    /// read apart (`RunSkills::read`): most are kept in the database.
    pub fn scope(&self, groups: &[ToolGroup], sandbox_only: bool) -> BotScope {
        let set = |names: &Vec<String>| names.iter().cloned().collect::<BTreeSet<_>>();
        let unlisted = || {
            groups
                .iter()
                .filter(|g| !is_choice(g))
                .map(|g| g.key.to_string())
        };
        BotScope {
            bot_id: self.id,
            toolkits: self.toolkits.as_ref().map(|chosen| {
                let mut all = set(chosen);
                all.extend(unlisted());
                all
            }),
            withheld: &[],
            connectors: self.connectors.as_ref().map(set),
            sandbox_only: sandbox_only || self.sandbox,
            skills: RunSkills::default(),
            setting_up: false,
        }
    }

    /// The prompt section with its name, its job and its instructions (the
    /// web's `bots.section`). None for the built-in bot as it ships, whose
    /// answers then read the prompt they have always read; the web names it
    /// there too.
    pub fn section(&self) -> Option<PromptSection> {
        let text = |t: &Option<String>| t.as_deref().unwrap_or("").trim().to_string();
        let (job, instructions) = (text(&self.description), text(&self.instructions));
        let as_shipped = self.id.is_none()
            && self.name == BUILTIN_NAME
            && job.is_empty()
            && instructions.is_empty();
        if as_shipped {
            return None;
        }
        let mut lines = vec![format!("Your name is {}.", self.name)];
        if !job.is_empty() {
            lines.push(format!("Your job: {}", job));
        }
        if !instructions.is_empty() {
            lines.push(String::new());
            lines.push(instructions);
        }
        let title = format!("YOU ARE {}", self.name.to_uppercase());
        Some(PromptSection::new("bot", &title, &lines.join("\n"), 12))
    }

    /// Why an archived bot does not answer, and how to bring it back.
    pub fn refuse_archived(&self) -> Result<(), Refusal> {
        if !self.archived {
            return Ok(());
        }
        Err(Refusal::new(
            409,
            format!(
                "{} is archived. Restore it from Archived bots in the sidebar to chat with it.",
                self.name
            ),
            Some(json!({"kind": "config"})),
        ))
    }
}

/// Whether a bot is set up with the toolkit: one of the chat's. What the
/// chart alone is offered stays with the chart.
fn is_choice(group: &ToolGroup) -> bool {
    group.surfaces.contains(Surface::Chat) && !NOT_CHOSEN.contains(&group.key)
}

/// The toolkits a bot can be given, in the registry's order.
pub fn choices(groups: &[ToolGroup]) -> impl Iterator<Item = &ToolGroup> {
    groups.iter().filter(|g| is_choice(g))
}

/// The bot a request names with `bot_id`: null or none is the built-in one.
pub fn named(raw: Option<&Value>) -> Result<Option<i64>, Refusal> {
    match raw {
        None | Some(Value::Null) => Ok(None),
        Some(id) => id.as_i64().map(Some).ok_or_else(|| {
            Refusal::bad_request("bot_id must be a bot's id, or null for the built-in bot")
        }),
    }
}

/// The bot a route names: [`BUILTIN_REF`] or an id.
pub fn of_ref(raw: &str) -> Result<Option<i64>, Refusal> {
    if raw == BUILTIN_REF {
        return Ok(None);
    }
    Some(raw)
        .filter(|r| r.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|r| r.parse().ok())
        .map(Some)
        .ok_or_else(|| Refusal::new(404, NOT_FOUND, None))
}
