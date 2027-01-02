//! What an answer is told of what its bot keeps: the sections of its prompt
//! that come from its memory and its learned skills.
//!
//! A provider that keeps the prompt it was sent asks less for what has not
//! changed since. A note or a skill the bot saves as it works would change
//! the prompt of its next answer, though the tool has just told it what it
//! saved. So a chat goes on with what it was told until it has been quiet for
//! an hour (the web's `services/agent/turn_context.py`, openalgo#2668); a new
//! chat reads what the bot keeps now. The bot's name is the trader's to
//! change here, so there is nothing to hold.
//!
//! SECURITY: only what the bot itself **added** waits. Every answer reads what
//! the bot keeps now, and goes on with the earlier lines only while each of
//! them still stands there and all that is new is the bot's own doing
//! ([`steady`]). A note that was deleted, forgotten, replaced or is past its
//! day, and a skill that was deleted, switched off or changed, is gone from
//! the next answer, whoever did it and however. What the trader writes,
//! imports, switches on or undoes is there at once. No writer has to tell
//! this module of a change, so none can be missed. (The web holds its copy
//! whatever the bot did, and is told of the trader's changes.)

use super::learned_skills;
use super::memory::{self, service::today};
use super::store::Owner;
use crate::agent::contract::tool::{BotScope, Surface};
use crate::agent::conversations::store::Conversation;
use crate::agent::prompts::PromptSection;
use crate::agent::tools;
use crate::cache::TtlCache;
use crate::error::Result;
use crate::state::AppState;
use rusqlite::Connection;
use std::time::{Duration, Instant};

/// How long a chat is quiet before it reads what its bot keeps again.
const QUIET: Duration = Duration::from_secs(3600);
/// Chats held at once. What one is told of is within a memory's and the
/// skills' own limits, so they are a few megabytes at most.
const MAX_CHATS: usize = 128;

/// The lines one answer was told, and where their history then stood.
#[derive(Debug, Clone, PartialEq, Default)]
struct Told {
    lines: Vec<String>,
    at: i64,
}

/// A chat of a trader with a bot, by its number and when it was made: a
/// number can be given again once its chat is deleted.
type Chat = (String, Option<i64>, i64, String);

/// What the chats were last told: the skills and the notes.
pub struct Chats(TtlCache<Chat, (Told, Told)>);

impl Default for Chats {
    fn default() -> Self {
        Chats(TtlCache::new(MAX_CHATS, QUIET))
    }
}

impl Chats {
    pub fn clear(&self) {
        self.0.clear();
    }
}

/// What an answer is told: the lines the chat was told before while they all
/// still stand and `by_bot` says that every one that is new since is the
/// bot's own, else what stands now.
fn steady(before: Option<Told>, now: Told, by_bot: impl FnOnce(&Told) -> Result<bool>) -> Told {
    let Some(before) = before.filter(|before| before.lines != now.lines) else {
        return now;
    };
    let stands = before.lines.iter().all(|line| now.lines.contains(line));
    let goes_on = stands
        && by_bot(&before).unwrap_or_else(|e| {
            tracing::warn!("Who changed what an agent bot keeps could not be read: {e}");
            false
        });
    if goes_on {
        before
    } else {
        now
    }
}

/// The sections of a bot that may keep a memory and skills, for an answer in
/// `chat` on a surface whose answers are offered its tools; none otherwise.
/// What cannot be read costs its own section, never the answer.
pub fn sections(
    app: &AppState,
    conn: &Connection,
    chat: &Conversation,
    scope: &BotScope,
    surface: Surface,
) -> Vec<PromptSection> {
    sections_at(app, conn, chat, scope, surface, Instant::now())
}

/// [`sections`] for an answer that starts at `asked`.
fn sections_at(
    app: &AppState,
    conn: &Connection,
    chat: &Conversation,
    scope: &BotScope,
    surface: Surface,
    asked: Instant,
) -> Vec<PromptSection> {
    if !scope.may_use(memory::TOOLKIT) || !tools::memory::GROUP.surfaces.contains(surface) {
        return Vec::new();
    }
    let owner = Owner {
        user: chat.user_id.clone(),
        bot: scope.bot_id,
    };
    let chats = &app.agent.told_of_bots().0;
    let key = (
        owner.user.clone(),
        owner.bot,
        chat.id,
        chat.created_at.clone(),
    );
    let (before, generation) = chats.get_with_generation(&key, asked);
    let (skills_before, notes_before) = before.unzip();
    let skills = skills_told(conn, &owner, skills_before).unwrap_or_else(|e| {
        unread("skills", &owner, &e);
        Told::default()
    });
    let notes = notes_told(app, conn, &owner, notes_before).unwrap_or_else(|e| {
        unread("memory", &owner, &e);
        Told::default()
    });
    let mut found = vec![memory::rules_section()];
    if !scope.no_skills {
        found.extend(learned_skills::index_section(&skills.lines));
    }
    found.extend(memory::notes_section(&notes.lines));
    chats.fill(key, (skills, notes), generation, asked);
    found
}

fn unread(what: &str, owner: &Owner, e: &crate::error::AppError) {
    tracing::error!(
        "The {} of agent bot {:?} could not be read for this answer: {}",
        what,
        owner.bot,
        e
    );
}

fn skills_told(conn: &Connection, owner: &Owner, before: Option<Told>) -> Result<Told> {
    use learned_skills::store;
    let skills = store::list(conn, owner)?;
    let now = Told {
        lines: learned_skills::listed(&skills),
        at: store::newest_change(conn, owner)?,
    };
    let new_lines = now.lines.clone();
    Ok(steady(before, now, |before| {
        let made = store::made_by_bot(conn, owner, before.at)?;
        let own: Vec<String> = skills
            .iter()
            .filter(|skill| made.contains(&skill.name))
            .map(learned_skills::line)
            .collect();
        Ok(new_lines
            .iter()
            .all(|line| before.lines.contains(line) || own.contains(line)))
    }))
}

fn notes_told(
    app: &AppState,
    conn: &Connection,
    owner: &Owner,
    before: Option<Told>,
) -> Result<Told> {
    let state = memory::store::read(conn, owner)?;
    let now = Told {
        lines: memory::shown(&state, today(app)),
        at: state.revision,
    };
    let revision = now.at;
    Ok(steady(before, now, |before| {
        memory::store::only_by_bot(conn, owner, before.at, revision)
    }))
}

#[cfg(test)]
mod tests;
