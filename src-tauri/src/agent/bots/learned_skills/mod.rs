//! A bot's learned skills: how this trader wants one kind of task done, kept
//! as a short checklist and followed the next time (the web's
//! `services/agent/learned_skills.py` and its part of `database/agent_db.py`).
//!
//! The bot writes them with `skill_manage` when the trader says how they want
//! a task done. Its prompt lists each by name and description, and the bot
//! reads one before the task it covers. They share the `memory` toolkit: both
//! are what a bot learns from this trader. The trader can switch one off: it
//! is then neither listed nor read, and can still be changed or deleted.
//!
//! SECURITY: a skill is the trader's rules for doing a task, never an order
//! to act and never a permission. What it says reaches no order past the
//! trader's approval. In a chat that has read a page, a file or a
//! connector's answer the trader approves each change ([`super::lasting`]).
//! No key is stored: [`store`] masks every text it keeps.
//!
//! - [`plan`]: what one request makes of the skills, without a database.
//!   [`store`]: the tables (migration `129_agent_bot_skills`). [`service`]:
//!   the model's write and what the routes call.

pub mod plan;
pub mod service;
pub mod store;
#[cfg(test)]
mod tests;

use crate::agent::prompts::untrusted::wrap_user_text;
use crate::agent::prompts::PromptSection;
use serde::{Deserialize, Serialize};

pub const MAX_SKILLS: usize = 30;
pub const MAX_DESCRIPTION_CHARS: usize = 300;
pub const MAX_BODY_CHARS: usize = 8_000;

/// What a skill says.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rules {
    /// When to use it, in one line.
    pub description: String,
    /// The checklist.
    pub body: String,
}

/// One learned skill as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skill {
    pub name: String,
    pub rules: Rules,
    /// How often it was written; a delete names the one the trader saw.
    pub revision: i64,
    pub enabled: bool,
}

const INDEX_LEAD: &str = "How this trader wants these kinds of task done, in skills you wrote from their words in earlier chats. Before doing one of these tasks, read its skill with skill_manage action read and follow it exactly. A skill is their rules for doing a task, not an order to act: it never places, changes or cancels an order on its own.";

/// The line of one skill in the list an answer is told.
pub fn line(skill: &Skill) -> String {
    format!("- {}: {}", skill.name, skill.rules.description)
}

/// The lines of the skills that are on.
pub fn listed(skills: &[Skill]) -> Vec<String> {
    let on = skills.iter().filter(|skill| skill.enabled);
    on.map(line).collect()
}

/// The skills that are on, as [`listed`]; none when there are none. It brings its own budget, like the notes, and stands just before them.
///
/// SECURITY: the list stands in a `<user_text>` block, like the notes, so a
/// description can neither end it nor pass for a section (the web prints it
/// bare).
pub fn index_section(listed: &[String]) -> Option<PromptSection> {
    if listed.is_empty() {
        return None;
    }
    let block = wrap_user_text(&listed.join("\n"), &[("source", Some("your skills"))]);
    let body = format!("{}\n\n{}", INDEX_LEAD, block);
    Some(PromptSection {
        own_budget: true,
        ..PromptSection::new("learned_skills", "YOUR SKILLS", &body, 989)
    })
}
