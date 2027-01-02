//! One bot's folder in an agent file: who it is, what it learned, what it
//! did and its chats.
//!
//! What a bot was asked to forget is in nothing it kept or did: not in its
//! notes and archive, its chats and their tool steps, the calls of its
//! journal, nor the history of its skills, its own and what a file brought.
//! Such a call stays with its time, tool, outcome and order numbers, and says
//! that its text was left out. What the trader sees and uses now stays whole
//! even when it names one: the bot's name, job and instructions, and the
//! skills it has, learned or uploaded. The export page counts the learned
//! ones ([`skills_naming_forgotten`]).
//!
//! Every text is cut to what an import takes, so a file that is written is
//! one that can be read.

use super::documents::{
    BotDocument, Call, Chat, Journal, Memory, Message, Profile, Skill, SkillChange, Switches,
};
use super::Budget;
use crate::agent::apps::store::without_pages;
use crate::agent::bots::journal::store::{newest_calls, titles, Call as Own};
use crate::agent::bots::journal::{args_line, order_ids, outcome, tool_name};
use crate::agent::bots::learned_skills::{self, MAX_BODY_CHARS, MAX_DESCRIPTION_CHARS};
use crate::agent::bots::memory::notes::{visible, Forgotten};
use crate::agent::bots::memory::store as memory;
use crate::agent::bots::memory::text::{filled_lines, first_chars};
use crate::agent::bots::store::Owner;
use crate::agent::bots::Bot;
use crate::agent::conversations::store::{iso, list_messages};
use crate::agent::redact::redact;
use crate::agent::routines::store::reports;
use crate::agent::transfer::fields::longer_than;
use crate::agent::transfer::mask::Masker;
use crate::agent::transfer::package::{
    MAX_ARCHIVE_LINES, MAX_CALLS, MAX_HISTORY, MAX_MESSAGE_CHARS,
};
use crate::agent::transfer::reader::{
    CHAT_TITLE_CHARS, LINE_CHARS, ORDER_IDS, TOOL_CHARS, VERSION_CHARS,
};
use crate::agent::transfer::store::{imported_calls, newest_chats, ChatHead};
use crate::error::Result;
use crate::state::AppState;
use chrono::NaiveDate;
use rusqlite::Connection;
use serde_json::Value;
use std::collections::{BTreeSet, HashMap};

/// Where a lost answer leaves an order, in the words of a line.
const MAY_BE_AT_THE_BROKER: &str = "(no answer came back: check it at your broker)";

/// Stands where a text named something the bot was asked to forget.
const LEFT_OUT: &str = "(left out: it names something this bot was asked to forget)";

/// How many skills a bot has that name something it was asked to forget.
pub fn skills_naming_forgotten(conn: &Connection, owner: &Owner) -> Result<usize> {
    let forgotten = Forgotten::of(&memory::read(conn, owner)?);
    let skills = learned_skills::store::list(conn, owner)?;
    let named = skills
        .iter()
        .filter(|skill| names(&forgotten, &skill.rules));
    Ok(named.count())
}

fn names(forgotten: &Forgotten, rules: &learned_skills::Rules) -> bool {
    forgotten.named_in(&rules.description) || forgotten.named_in(&rules.body)
}

/// What one bot learned and did.
pub struct Learned<'a> {
    pub app: &'a AppState,
    pub conn: &'a Connection,
    pub owner: &'a Owner,
    pub bots: &'a [i64],
    pub masker: &'a Masker,
}

/// Who the bot is, and its switches as data.
pub fn document(
    bot: &Bot,
    key: &str,
    named: impl Fn(&str) -> String,
    masker: &Masker,
) -> BotDocument {
    let text = |text: &Option<String>, most: usize| {
        let text = masker.optional(text.as_deref())?;
        Some(first_chars(&text, most).to_string())
    };
    let names = |names: &Option<Vec<String>>| -> Option<Vec<String>> {
        Some(names.as_ref()?.iter().map(|name| named(name)).collect())
    };
    BotDocument {
        key: key.to_string(),
        builtin: bot.id.is_none(),
        profile: Profile {
            name: first_chars(&masker.text(&bot.name), 80).to_string(),
            description: text(&bot.description, 300),
            instructions: text(&bot.instructions, 6000),
            color: text(&bot.color, 20),
            face_color: bot.face_color.clone(),
            shape: bot.shape.clone(),
            toolkits: bot.toolkits.clone(),
            connectors: names(&bot.connectors),
        },
        switches: Switches {
            may_trade: bot.may_trade,
            paper: bot.sandbox,
            automations_on: bot.automations_on,
            archived: bot.archived,
            skills: names(&bot.skills).unwrap_or_default(),
        },
    }
}

impl Learned<'_> {
    pub fn forgotten(&self) -> Result<Forgotten> {
        Ok(Forgotten::of(&memory::read(self.conn, self.owner)?))
    }

    pub fn cut(&self, text: &str, most: usize) -> String {
        first_chars(&self.masker.text(text), most).to_string()
    }

    /// Its notes as an answer is shown them, and its archive.
    pub fn memory(&self, today: NaiveDate) -> Result<Memory> {
        let state = memory::read(self.conn, self.owner)?;
        let forgotten = Forgotten::of(&state);
        let kept = |text: &str| -> Vec<String> {
            let lines = filled_lines(text);
            let lines = lines.iter().filter(|line| !forgotten.named_in(line));
            lines.flat_map(|line| self.pieces(line)).collect()
        };
        let mut archive = kept(&state.archive);
        // The newest stand last.
        archive.drain(..archive.len().saturating_sub(MAX_ARCHIVE_LINES));
        Ok(Memory {
            notes: kept(&visible(&state.notes, today)),
            archive,
        })
    }

    /// A line, in pieces of what one line of a file may hold: a trader may
    /// write a longer one by hand.
    fn pieces(&self, line: &str) -> Vec<String> {
        let masked: Vec<char> = self.masker.text(line).chars().collect();
        masked
            .chunks(LINE_CHARS)
            .map(|piece| piece.iter().collect())
            .collect()
    }

    /// Its learned skills, each with its history.
    pub fn skills(&self) -> Result<Vec<Skill>> {
        let forgotten = self.forgotten()?;
        let mut history = learned_skills::store::told(self.conn, self.owner)?;
        let skills = learned_skills::store::list(self.conn, self.owner)?;
        let mut found = Vec::new();
        for (i, skill) in skills.into_iter().enumerate() {
            let changes = history.remove(&skill.name).unwrap_or_default();
            let skipped = changes.len().saturating_sub(MAX_HISTORY);
            let name = match self.masker.hides(&skill.name) {
                true => format!("redacted-skill-{}", i + 1),
                false => skill.name,
            };
            found.push(Skill {
                name,
                description: self.cut(&skill.rules.description, MAX_DESCRIPTION_CHARS),
                body: self.cut(&skill.rules.body, MAX_BODY_CHARS),
                enabled: skill.enabled,
                history: changes
                    .into_iter()
                    .skip(skipped)
                    .map(|change| self.skill_change(change, &forgotten))
                    .collect::<Result<_>>()?,
            });
        }
        Ok(found)
    }

    fn skill_change(
        &self,
        change: learned_skills::store::Told,
        forgotten: &Forgotten,
    ) -> Result<SkillChange> {
        let version = |rules: Option<learned_skills::Rules>| -> Result<Option<String>> {
            let Some(rules) = rules.filter(|rules| !names(forgotten, rules)) else {
                return Ok(None);
            };
            let masked = serde_json::to_string(&learned_skills::Rules {
                description: self.masker.text(&rules.description),
                body: self.masker.text(&rules.body),
            })?;
            Ok(Some(masked).filter(|text| !longer_than(text, VERSION_CHARS)))
        };
        Ok(SkillChange {
            at: iso(&change.at),
            summary: match forgotten.named_in(&change.summary) {
                true => LEFT_OUT.to_string(),
                false => self.masker.text(&change.summary),
            },
            actor: change.actor,
            before: version(change.before)?,
            after: version(change.after)?,
        })
    }

    /// The newest of its calls that changed something, its own and those a
    /// file brought, oldest first.
    pub fn journal(&self) -> Result<Journal> {
        let logs = self.app.logs.conn()?;
        let own = newest_calls(&logs, self.owner, self.bots, MAX_CALLS)?;
        let chats: BTreeSet<i64> = own.iter().filter_map(|call| call.chat).collect();
        let chats: Vec<i64> = chats.into_iter().collect();
        let titles = titles(self.conn, &self.owner.user, &chats)?;
        let brought = imported_calls(self.conn, self.owner, "", "~", MAX_CALLS)?;
        let forgotten = self.forgotten()?;
        let mut all: Vec<(String, Call)> = own
            .iter()
            .map(|call| (call.at.clone(), self.own_call(call, &titles, &forgotten)))
            .collect();
        all.extend(brought.into_iter().map(|row| {
            let call = Call {
                at: iso(&row.at),
                tool: self.cut(&row.call.tool, TOOL_CHARS),
                line: self.line(&row.call.line, forgotten.named_in(&row.call.line)),
                outcome: row.call.outcome,
                paper: row.call.sandbox,
                order_ids: self.ids(row.call.order_ids),
                chat: self.title(row.call.chat.as_deref(), &forgotten),
            };
            (row.at, call)
        }));
        all.sort_by(|(one, _), (other, _)| one.cmp(other));
        all.drain(..all.len().saturating_sub(MAX_CALLS));
        Ok(Journal {
            calls: all.into_iter().map(|(_, call)| call).collect(),
        })
    }

    fn ids(&self, ids: Vec<String>) -> Vec<String> {
        let ids = ids.iter().filter(|id| !id.is_empty()).take(ORDER_IDS);
        ids.map(|id| self.cut(id, TOOL_CHARS)).collect()
    }

    /// What a call was made with, or that it was left out. That an order may
    /// be at the broker is said either way.
    fn line(&self, line: &str, named: bool) -> String {
        let line = match (named, line.ends_with(MAY_BE_AT_THE_BROKER)) {
            (false, _) => line.trim().to_string(),
            (true, false) => LEFT_OUT.to_string(),
            (true, true) => format!("{} {}", LEFT_OUT, MAY_BE_AT_THE_BROKER),
        };
        self.cut(&line, LINE_CHARS)
    }

    /// A chat's title, unless it names something forgotten.
    fn title(&self, title: Option<&str>, forgotten: &Forgotten) -> Option<String> {
        let title = title.filter(|title| !forgotten.named_in(title))?;
        Some(self.cut(title, CHAT_TITLE_CHARS)).filter(|title| !title.is_empty())
    }

    fn own_call(
        &self,
        call: &Own,
        titles: &HashMap<i64, Option<String>>,
        forgotten: &Forgotten,
    ) -> Call {
        let title = call.chat.and_then(|chat| titles.get(&chat)?.as_deref());
        let line = args_line(call);
        // The line holds the first words of the first arguments only.
        let named = forgotten.named_in(&line) || forgotten.named_in_value(&call.args);
        // The five ways a call ends that a file knows, as the web names them.
        let (outcome, line) = match outcome(call) {
            "unanswered" => ("declined", line),
            "approved_by_level" => ("approved", line),
            "kept_nothing" | "kept_nothing_skill" | "kept_nothing_file" => ("blocked", line),
            "unknown" => ("failed", format!("{} {}", line, MAY_BE_AT_THE_BROKER)),
            known => (known, line),
        };
        Call {
            at: iso(&call.at),
            tool: self.cut(tool_name(call), TOOL_CHARS),
            line: self.line(&line, named),
            outcome: outcome.to_string(),
            paper: call.paper,
            order_ids: self.ids(order_ids(&call.order_ids)),
            chat: self.title(title, forgotten),
        }
    }

    /// Its newest chats the file has room for, oldest first, without a
    /// message that names something forgotten.
    pub fn chats(&self, budget: &mut Budget) -> Result<Vec<Chat>> {
        let forgotten = self.forgotten()?;
        let mut found = Vec::new();
        for head in newest_chats(self.conn, self.owner, budget.chats)? {
            if budget.messages == 0 {
                break;
            }
            let chat = self.chat(head, budget.messages, &forgotten)?;
            budget.chats -= 1;
            budget.messages -= chat.messages.len();
            found.push(chat);
        }
        found.reverse();
        Ok(found)
    }

    fn chat(&self, head: ChatHead, most: usize, forgotten: &Forgotten) -> Result<Chat> {
        let messages = list_messages(self.conn, head.id, most as i64)?;
        let messages = messages
            .into_iter()
            .map(|message| (reports::with_question(&message), message))
            .filter(|(content, _)| !forgotten.named_in(content))
            .map(|(content, message)| Message {
                role: message.role,
                content: self.cut(&content, MAX_MESSAGE_CHARS),
                report: reports::named(&message.notices).map(|routine| {
                    let routine = Some(routine).filter(|name| !forgotten.named_in(name));
                    self.cut(routine.unwrap_or(reports::UNNAMED), CHAT_TITLE_CHARS)
                }),
                origin: message.origin,
                created_at: iso(&message.created_at),
                tools: Some(&message.tools)
                    .filter(|tools| tools.as_array().is_some_and(|steps| !steps.is_empty()))
                    .filter(|tools| !forgotten.named_in_value(tools))
                    .map(|tools: &Value| self.masker.json(&redact(&without_pages(tools)))),
            });
        Ok(Chat {
            title: self.title(head.title.as_deref(), forgotten),
            surface: head.surface,
            created_at: iso(&head.created_at),
            messages: messages.collect(),
        })
    }
}
