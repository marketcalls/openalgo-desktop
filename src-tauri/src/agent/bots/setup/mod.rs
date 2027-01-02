//! A new bot that sets itself up for the job the trader picked in its first
//! chat (the web's `services/agent/bot_setup.py`, openalgo#2669).
//!
//! A bot with no description and no instructions opens on a card of jobs. A
//! pick opens a chat marked as setting up, and its answers teach the bot to ask
//! what it needs and then to **propose** who it will be.
//!
//! SECURITY: the web's bot writes its own instructions there with
//! `profile_update`. Here **nothing a model writes is saved by itself**: the
//! bot's one tool (`tools/bot_setup.rs`) draws a card with each part whole, and
//! the trader saves, changes or leaves each ([`service::answer`], a route of
//! theirs that no tool reaches). What is saved is the text on the card. A
//! proposal
//! - takes tools away and never gives any ([`proposal::tools_within`]),
//! - has no word for orders, trading, the sandbox, a model or a connector, and
//!   its automation is offered no order tools,
//! - says so on the card when the chat has read text from outside
//!   ([`super::lasting::Asker::why`]),
//! - is made only in the chat opened for it, until the bot has instructions,
//!   and each part of it is answered once.
//!
//! - [`store`]: the chat's two columns (migration `180_agent_bot_setup`).
//! - [`proposal`]: what a proposal holds and how it is checked.
//! - [`service`]: proposing, reading and answering.

pub mod proposal;
pub mod service;
pub mod store;
#[cfg(test)]
mod tests;

use super::Bot;
use crate::agent::contract::tool::Surface;
use crate::agent::prompts::PromptSection;
use crate::agent::reply::Refusal;
use serde_json::{json, Map, Value};

/// The web's `NEW_CHAT_ONLY`.
pub const NEW_CHAT_ONLY: &str =
    "Setup starts in a new chat with the bot, from the card it opens on.";

const BUILTIN_HAS_NONE: &str = "The built-in bot has no setup; tell it what you want in a chat.";

/// Whether a request asks for a new chat in which its bot sets itself up
/// (`setup` in the body, from the Agent page only).
pub fn asked(body: &Map<String, Value>, surface: Surface) -> Result<bool, Refusal> {
    let asked = match body.get("setup") {
        None => false,
        Some(raw) => raw
            .as_bool()
            .ok_or_else(|| Refusal::bad_request("setup must be true or false"))?,
    };
    if asked && surface != Surface::Chat {
        return Err(Refusal::bad_request("setup is asked for from the chat"));
    }
    Ok(asked)
}

/// A refusal that leads the trader to the bot's settings.
pub fn refused(why: impl Into<String>) -> Refusal {
    Refusal::new(409, why.into(), Some(json!({"kind": "config"})))
}

fn is_blank(text: &Option<String>) -> bool {
    text.as_deref().is_none_or(|t| t.trim().is_empty())
}

/// Why `bot` cannot start setting itself up. It needs no toolkit for it: the
/// web asks for the memory tools, which write the profile there.
pub fn may_start(bot: &Bot) -> Result<(), Refusal> {
    if bot.id.is_none() {
        return Err(refused(BUILTIN_HAS_NONE));
    }
    if !is_blank(&bot.description) || !is_blank(&bot.instructions) {
        return Err(refused(format!(
            "{} is already set up; tell it what to change instead.",
            bot.name
        )));
    }
    Ok(())
}

/// Whether the bot has no standing instructions of its own yet.
pub fn unfinished(bot: &Bot) -> bool {
    bot.id.is_some() && is_blank(&bot.instructions)
}

/// What the bot is told while it sets itself up: the web's section, with its
/// proposal in the place of the profile it writes there.
pub fn section() -> PromptSection {
    const BODY: &str = "\
- The trader asked you to set yourself up in this chat for the job in their first message. Until you have standing instructions, each of their messages here is part of that setup.
- First ask at most three short questions, in one message, that change what you would do: the instruments or segments, what to watch or report and when, and how they want answers. Skip any their words already answer.
- Then say in a few lines who you will be and what you will do, and call propose_setup with a name if they gave you one, a one-line description, and your standing instructions: a few short rules for this job, in their words. Name your tools only when the job needs fewer than you have, and one automation only when they asked for something at a set time.
- propose_setup saves nothing. It shows the trader a card with each part whole, and they save, change or leave each one. Never say that you are set up: say in one short line that the card waits for them, and that they can change any of it in your panel later.
- You cannot propose a model, orders, trading or the sandbox. If the job needs one, say which, and that it is in your panel.
- Never put a price, a position, a balance, a key or an account number in your instructions.";
    PromptSection::new("bot_setup", "SETTING YOURSELF UP", BODY, 13)
}
