//! What an answer is told of what its bot keeps: the sections of its prompt
//! that come from its memory, read once when the answer starts.

use super::memory::{self, service::today};
use super::store::Owner;
use crate::agent::contract::tool::{BotScope, Surface};
use crate::agent::prompts::PromptSection;
use crate::agent::tools;
use crate::state::AppState;
use rusqlite::Connection;

/// The sections of a bot that may keep a memory, on a surface whose answers
/// are offered its tools; none otherwise. What cannot be read costs its own
/// section, never the answer.
pub fn sections(
    app: &AppState,
    conn: &Connection,
    user: &str,
    scope: &BotScope,
    surface: Surface,
) -> Vec<PromptSection> {
    if !scope.may_use(memory::TOOLKIT) || !tools::memory::GROUP.surfaces.contains(surface) {
        return Vec::new();
    }
    let owner = Owner {
        user: user.to_string(),
        bot: scope.bot_id,
    };
    let mut found = vec![memory::rules_section()];
    match memory::store::read(conn, &owner) {
        Ok(state) => found.extend(memory::notes_section(&state, today(app))),
        Err(e) => tracing::error!(
            "The memory of agent bot {:?} could not be read for this answer: {}",
            scope.bot_id,
            e
        ),
    }
    found
}
