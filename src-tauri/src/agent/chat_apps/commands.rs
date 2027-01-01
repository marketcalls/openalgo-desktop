//! What an account tells OpenAlgo from a chat app with a command, and the
//! words it is answered with (the web's `services/agent/chat_app_commands.py`
//! and the command replies of `telegram_chat.py`).
//!
//! Every app takes the same commands. Telegram's begin with a slash, and its
//! replies name them so ([`Said::text`]).

use super::pairing;
use super::store::Account;
use crate::messaging::channels::ChannelName;
use crate::state::AppState;
use std::sync::Arc;

/// A command as an app read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Command {
    /// The code as it was typed; empty asks how.
    Pair(String),
    Unpair,
}

/// What a command came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Said {
    Paired(String),
    /// Why a code paired nobody.
    Refused(&'static str),
    HowToPair,
    /// A code sent where others can read it, which ends it.
    Burnt,
    /// A command that only a private chat takes.
    PrivateOnly,
    Unpaired,
    NotPaired,
    NotUnpaired,
}

/// Do what `account` asks, in a chat of its own with the bot (`private`) or
/// where others read along.
pub(crate) async fn run(
    app: &Arc<AppState>,
    account: &Account,
    private: bool,
    command: Command,
) -> Said {
    match command {
        // SECURITY: a code is what pairs an account with every bot of the
        // trader's. Sent where others can read it, it pairs nobody, and it
        // ends there and then.
        Command::Pair(typed) if !private => {
            if app.agent.chat_apps().codes().burn(&typed) {
                Said::Burnt
            } else {
                Said::PrivateOnly
            }
        }
        Command::Pair(typed) if typed.trim().is_empty() => Said::HowToPair,
        Command::Pair(typed) => match pairing::pair(app, account.clone(), &typed).await {
            Ok(user) => Said::Paired(user),
            Err(why) => Said::Refused(why),
        },
        Command::Unpair => match pairing::unpair_account(app, account.clone()).await {
            Ok(true) => Said::Unpaired,
            Ok(false) => Said::NotPaired,
            Err(e) => {
                tracing::error!("A {} account was not unpaired: {}", account.app.label(), e);
                Said::NotUnpaired
            }
        },
    }
}

impl Said {
    /// The reply, in the words of `app`.
    pub(crate) fn text(&self, app: ChannelName) -> String {
        let telegram = app == ChannelName::Telegram;
        match self {
            Said::Paired(user) => {
                let end = if telegram {
                    "/unpair ends the pairing."
                } else {
                    "Send unpair to end the pairing."
                };
                format!(
                    "Paired with OpenAlgo as {user}. Messages you send here go to your bots. {end}"
                )
            }
            Said::Refused(why) => why.to_string(),
            Said::HowToPair if telegram => "Send /pair and the code from OpenAlgo (Agent, \
                Settings, Chat apps), such as /pair ABCD-EFGH-JKMN."
                .into(),
            Said::HowToPair => "Send pair and the code from OpenAlgo (Agent, Settings, Chat \
                apps), such as pair ABCD-EFGH-JKMN, in a direct message with this bot."
                .into(),
            Said::Burnt => "That code was sent where others can read it, so it no longer works. \
                Make a new one in OpenAlgo and send it in a direct message with this bot."
                .into(),
            Said::PrivateOnly if telegram => {
                "Pair in a private chat with this bot, not in a group.".into()
            }
            Said::PrivateOnly => "Pair in a direct message with this bot, not in a channel.".into(),
            Said::Unpaired => "Unpaired. This account no longer reaches your bots.".into(),
            Said::NotPaired if telegram => "This account is not paired.".into(),
            Said::NotPaired => {
                "This account is not paired in this chat. Send help to see how to pair.".into()
            }
            Said::NotUnpaired => {
                "OpenAlgo could not unpair this account. Try again in a moment.".into()
            }
        }
    }
}
