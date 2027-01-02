//! The chat apps the trader talks to their bots from (the web's
//! `services/agent/channels.py`, `chat_bridge.py` and the apps' own modules,
//! openalgo#2678 and after). In all that arrives here, only one sender is the
//! trader: the account they paired, writing in the private chat it was paired
//! in. Nobody else is answered, and nothing they send changes anything.
//!
//! - `store`: the paired accounts, one for each app, and their switches
//!   (migration `168_agent_chat_apps`).
//! - `codes`: the one-time codes that pair them.
//! - `pairing`: what the settings page asks and what pairs an account.
//! - `commands`: what an account tells OpenAlgo with a command, and the reply.
//! - `bots`: which bot an app talks to.
//! - `bridge`: a message on its way to a bot, and the answer on its way back.
//! - `card`: a request for the trader's approval as an app shows it; `held`:
//!   the ones that were sent, under the tokens of their buttons.
//! - `questions`: the question of a report that was sent to an app, which the
//!   next message from there answers.
//! - `through`: the bot, or the linking of a phone, a pairing is of.
//! - `messenger`: how an app is written to; `telegram`, `whatsapp`, `slack`,
//!   `discord`: each of them.
//! - `connect`: Slack's and Discord's connections, which the trader's own bots
//!   there are reached by. The other two come over the connections the
//!   messaging module has for its own commands.
//!
//! Nothing is answered while nobody is signed in to OpenAlgo: a code is taken,
//! and a bot answers, in the app's own session
//! ([`crate::session::of_the_app`]), which ends with the last browser's. What
//! goes out is masked as the reader will see it ([`crate::agent::leaving`]).

pub(crate) mod bots;
pub(crate) mod bridge;
pub(crate) mod card;
pub mod codes;
pub(crate) mod commands;
pub(crate) mod connect;
mod discord;
mod held;
pub(crate) mod messenger;
pub mod pairing;
pub(crate) mod questions;
mod slack;
pub mod store;
pub(crate) mod telegram;
mod through;
pub(crate) mod whatsapp;

use crate::agent::also_send::deliver::Lanes;
use crate::agent::prompts::PromptSection;
use crate::agent::tools::openui;
use crate::messaging::ReplyLimiter;

/// The chat apps' state, owned by the Agent.
#[derive(Default)]
pub struct ChatApps {
    codes: codes::Codes,
    /// What the paired accounts sent and no bot has read yet, by app.
    arrived: Lanes,
    /// How often the paired accounts are answered: apart from the strangers,
    /// who could spend a limit they shared.
    replies: ReplyLimiter,
    /// The requests that were sent for the trader's approval.
    cards: held::Cards,
    /// The questions of the reports that were sent.
    questions: questions::Questions,
    /// Slack's and Discord's connections.
    connections: connect::Connections,
    /// Held by the one file that is on its way to an app.
    files: tokio::sync::Mutex<()>,
}

impl ChatApps {
    /// The one-time codes that wait to be sent.
    pub(crate) fn codes(&self) -> &codes::Codes {
        &self.codes
    }

    /// The line each app's messages wait in.
    pub(crate) fn arrived(&self) -> &Lanes {
        &self.arrived
    }

    pub(crate) fn replies(&self) -> &ReplyLimiter {
        &self.replies
    }

    pub(crate) fn connections(&self) -> &connect::Connections {
        &self.connections
    }

    /// Forget what waits in memory: a sign-out, a password change, a fresh
    /// start or an account reset.
    pub fn forget(&self) {
        self.codes.forget();
        self.cards.forget();
        self.questions.forget();
    }
}

/// The toolkits an answer that is read in a chat app is not offered (the web's
/// `NOT_IN_CHAT_APPS`): a view the model writes never reaches the app.
pub(in crate::agent) const NOT_OFFERED: &[&str] = &[openui::GROUP.key];

/// What a bot is told of an answer that is read in a chat app (the web's
/// `CHAT_APP_SECTION`).
pub(crate) fn told() -> PromptSection {
    PromptSection::new(
        "chat_app",
        "THIS TURN: A CHAT APP",
        "The trader sent this from a chat app (Telegram, WhatsApp, Slack or Discord) and
reads your answer there, as text. A view of what a tool read reaches them as a
table of its stored figures, sent for you: never type that table again. An
image, video or sound a connector made reaches them as a file. No other chart or
view reaches them: write other figures as a short markdown table or list, and
never say a chart is shown.",
        71,
    )
}

#[cfg(test)]
pub(crate) mod tests;
