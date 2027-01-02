//! What a bot proposes to be: up to five parts, each answered by the trader
//! on its own, and the checks a part passes before it is shown and again
//! before it is saved.

use crate::agent::bots::lasting::legible;
use crate::agent::bots::Bot;
use crate::agent::redact::redact_secrets;
use crate::agent::routines::checks::{self as routine_checks, Asked};
use crate::agent::routines::schedule::Said;
use crate::agent::routines::store::Fields;
use crate::agent::routines::triggers::when;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

/// One thing the trader saves, changes or leaves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    Name,
    Description,
    Instructions,
    Tools,
    Automation,
}

impl Part {
    pub const ALL: [Part; 5] = [
        Part::Name,
        Part::Description,
        Part::Instructions,
        Part::Tools,
        Part::Automation,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Part::Name => "name",
            Part::Description => "description",
            Part::Instructions => "instructions",
            Part::Tools => "tools",
            Part::Automation => "automation",
        }
    }

    pub fn parse(name: &str) -> Option<Part> {
        Part::ALL.into_iter().find(|part| part.as_str() == name)
    }

    /// The field of the bot it is; none for the automation.
    pub fn field(self) -> Option<&'static str> {
        match self {
            Part::Tools => Some("toolkits"),
            Part::Automation => None,
            text => Some(text.as_str()),
        }
    }
}

/// An automation as the card shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Task {
    pub name: String,
    pub task: String,
    /// When it runs, in words.
    pub when: String,
    /// Its runs may search the web, as the chat it was proposed in might.
    pub web_search: bool,
}

/// What became of a part.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    /// Saved, with the value that was: the trader may have changed it.
    Saved(Value),
    Left,
}

/// What a bot proposed in the chat it sets itself up in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Proposal {
    pub id: String,
    /// What the bot was called when it proposed this.
    bot: String,
    /// The tools it had then, so the card says which ones would go.
    has: Vec<String>,
    /// Why the card warns the trader; none where nothing from outside can have
    /// asked for it.
    pub reason: Option<String>,
    /// SECURITY: what the trader typed in the chat, for the web searches of the
    /// automation; never a word the bot wrote. Not for the page.
    typed: String,
    /// The schedule of the automation as it is stored, read when it was
    /// proposed: "in 30 minutes" is so many after that.
    schedule: Option<Value>,
    parts: BTreeMap<Part, Value>,
    pub answers: BTreeMap<Part, Answer>,
}

/// What a call proposes, as the model wrote it.
#[derive(Debug, Clone, Default)]
pub struct Draft {
    pub name: String,
    pub description: String,
    pub instructions: String,
    pub tools: Vec<String>,
    /// Its name, its task and when it runs, where one was given.
    pub automation: Option<(String, String, String)>,
}

/// The chat it is proposed in.
#[derive(Debug, Clone)]
pub struct Chat {
    /// What the trader typed there, and nothing a model wrote.
    pub typed: String,
    pub web_search: bool,
}

const LOOKS_LIKE_A_KEY: &str =
    "holds what looks like a key or a password. Write it without, and never ask the trader for one.";

/// Refuse a text the trader could not read whole, or that holds a secret.
fn plain(part: &str, text: &str) -> Said<()> {
    legible([&text.to_string()]).map_err(|refused| format!("The {} {}", part, refused.0))?;
    if redact_secrets(text) != text {
        return Err(format!("The {} {}", part, LOOKS_LIKE_A_KEY));
    }
    Ok(())
}

/// What the trader is told of a text they typed on the card.
pub(super) const UNREADABLE: &str =
    "The text holds a character that cannot be seen. Type it again without that character.";
const HOLDS_A_KEY: &str =
    "The text holds what looks like a key or a password. Take it out, then save again.";

/// The same of what stands on the card when the trader saves it: they may have
/// typed it, so they are told in words for them.
fn plain_on_card(text: &str) -> Said<()> {
    legible([&text.to_string()]).map_err(|_| UNREADABLE.to_string())?;
    match redact_secrets(text) == text {
        true => Ok(()),
        false => Err(HOLDS_A_KEY.into()),
    }
}

/// The tools a bot has, of those a bot can be given (`known`).
pub fn tools_of<'a>(bot: &'a Bot, known: &'a [String]) -> &'a [String] {
    bot.toolkits.as_deref().unwrap_or(known)
}

/// The proposed tools, each once and in order.
///
/// SECURITY: a proposal takes tools away and gives none. The trader gives a
/// bot more in its panel.
pub fn tools_within(tools: &[String], bot: &Bot, known: &[String]) -> Said<Vec<String>> {
    let has = tools_of(bot, known);
    let beyond: Vec<&str> = tools
        .iter()
        .filter(|tool| !has.contains(tool))
        .map(String::as_str)
        .collect();
    if !beyond.is_empty() {
        return Err(format!(
            "{} does not have these tools, and they are given only in its panel: {}.",
            bot.name,
            beyond.join(", ")
        ));
    }
    let mut tools = tools.to_vec();
    tools.sort();
    tools.dedup();
    Ok(tools)
}

/// The fields of the automation a proposal sets.
///
/// SECURITY: none of them lets it offer an order or send a report out of
/// OpenAlgo, whatever was asked for.
fn asked_for(name: &str, task: &str, schedule: Value, chat: Chat) -> Asked {
    let mut values = Map::new();
    values.insert("name".into(), json!(name));
    values.insert("task".into(), json!(task));
    values.insert("schedule".into(), schedule);
    values.insert("trigger".into(), json!("schedule"));
    values.insert(
        "options".into(),
        json!({"web_search": chat.web_search, "trading_enabled": false}),
    );
    Asked {
        values,
        words: Some(chat.typed),
        to: None,
        read: None,
        page: None,
    }
}

impl Proposal {
    /// A proposal with the parts of `draft` that say something, each checked as
    /// its save will check it, or why it cannot be made. `known` are the tools
    /// a bot can be given.
    pub fn of(
        draft: &Draft,
        bot: &Bot,
        known: &[String],
        chat: Chat,
        now: DateTime<Utc>,
    ) -> Said<Proposal> {
        let mut parts = BTreeMap::new();
        for (part, text) in [
            (Part::Name, &draft.name),
            (Part::Description, &draft.description),
            (Part::Instructions, &draft.instructions),
        ] {
            let text = text.trim();
            if text.is_empty() || (part == Part::Name && text == bot.name) {
                continue;
            }
            plain(part.as_str(), text)?;
            parts.insert(part, json!(text));
        }
        if !draft.tools.is_empty() {
            let tools = tools_within(&draft.tools, bot, known)?;
            if tools.len() < tools_of(bot, known).len() {
                parts.insert(Part::Tools, json!(tools));
            }
        }
        let mut schedule = None;
        if let Some((name, task, at)) = &draft.automation {
            plain("automation's name", name)?;
            plain("automation's task", task)?;
            let read = routine_checks::schedule_of(Some(&json!(at)), now)?.to_json();
            let asked = asked_for(name, task, read.clone(), chat.clone());
            let (trigger, fields) = routine_checks::made(&asked, now)?;
            parts.insert(Part::Automation, shown(&fields, when(trigger, &fields)));
            schedule = Some(read);
        }
        if parts.is_empty() {
            return Err(
                "Nothing to propose: give a name, a description, instructions, tools or an automation that differ from what you have."
                    .into(),
            );
        }
        Ok(Proposal {
            id: uuid::Uuid::new_v4().to_string(),
            bot: bot.name.clone(),
            has: tools_of(bot, known).to_vec(),
            reason: None,
            typed: chat.typed,
            schedule,
            parts,
            answers: BTreeMap::new(),
        })
    }

    /// The parts it has, in the card's order.
    pub fn parts(&self) -> impl Iterator<Item = (Part, &Value)> {
        self.parts.iter().map(|(part, value)| (*part, value))
    }

    pub fn has(&self, part: Part) -> bool {
        self.parts.contains_key(&part)
    }

    /// The automation the trader saves, from what stands on the card. The words
    /// about its time are read again only where the trader changed them.
    pub fn automation(&self, value: &Value, now: DateTime<Utc>) -> Said<Asked> {
        let text = |field: &str| {
            let text = value.get(field).and_then(Value::as_str).unwrap_or_default();
            text.trim().to_string()
        };
        let (name, task, at) = (text("name"), text("task"), text("when"));
        plain_on_card(&name)?;
        plain_on_card(&task)?;
        let proposed = self.parts.get(&Part::Automation);
        let proposed = |field: &str| proposed.and_then(|p| p.get(field));
        let as_proposed = proposed("when").and_then(Value::as_str) == Some(at.as_str());
        let schedule = match &self.schedule {
            Some(schedule) if as_proposed => schedule.clone(),
            _ => routine_checks::schedule_of(Some(&json!(at)), now)?.to_json(),
        };
        let chat = Chat {
            typed: self.typed.clone(),
            web_search: proposed("web_search").and_then(Value::as_bool) == Some(true),
        };
        Ok(asked_for(&name, &task, schedule, chat))
    }

    /// As the page reads it.
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "bot": self.bot,
            "has": self.has,
            "reason": self.reason,
            "parts": self.parts,
            "answers": self.answers,
        })
    }
}

/// An automation as the card shows it, and as it was saved.
pub fn shown(fields: &Fields, when: String) -> Value {
    json!(Task {
        name: fields.name.clone(),
        task: fields.task.clone(),
        when,
        web_search: fields.options.web_search,
    })
}
