//! The trader's chat with their Agent bots (`agent::chat_apps`), on the same
//! bot as the commands for a linked API key. It asks for a pairing instead,
//! made with a one-time code from OpenAlgo; the API key is never typed here.

use super::{Bot, From};
use crate::agent::chat_apps::commands::{self, Command, Said};
use crate::agent::chat_apps::pairing;
use crate::agent::chat_apps::store::Account;
use crate::messaging::channels::ChannelName;
use crate::messaging::ReplyClass;
use crate::state::AppState;
use std::sync::Arc;

const TELEGRAM: ChannelName = ChannelName::Telegram;

/// The command `name` is, if it is one of these.
pub(super) fn command(name: &str, args: &[String]) -> Option<Command> {
    match name {
        "pair" => Some(Command::Pair(args.join(" "))),
        "unpair" => Some(Command::Unpair),
        _ => None,
    }
}

/// How the settings page names a Telegram account (web `label_of`).
fn label_of(from: &From) -> String {
    if !from.username.is_empty() {
        return format!("@{}", from.username);
    }
    let name = format!("{} {}", from.first_name, from.last_name);
    match name.trim() {
        "" => from.id.to_string(),
        name => name.to_string(),
    }
}

fn account_of(chat: i64, from: &From) -> Account {
    Account {
        app: TELEGRAM,
        id: from.id.to_string(),
        chat: chat.to_string(),
        label: label_of(from),
    }
}

impl Bot {
    /// Answer one of these commands. A stranger is told once an hour that
    /// they are not paired; a code is answered each time, and five wrong ones
    /// pause the account ([`crate::agent::chat_apps::codes`]).
    pub(super) async fn on_agent_command(
        &self,
        ctx: &Arc<AppState>,
        name: &str,
        command: Command,
        chat: i64,
        from: &From,
    ) {
        let account = account_of(chat, from);
        let pairs = matches!(command, Command::Pair(_));
        if chat != from.id {
            // A group is not answered, but a code that was sent there ends,
            // and only whoever holds one can have sent it.
            if pairs && commands::run(ctx, &account, false, command).await == Said::Burnt {
                let text = Said::Burnt.text(TELEGRAM);
                self.send(chat, &text, false, None).await;
            }
            return;
        }
        let paired = pairs || matches!(pairing::of(ctx, &account).await, Ok(Some(_)));
        let (who, class) = if paired {
            (format!("tg:{}:agent", from.id), ReplyClass::Member)
        } else {
            (format!("tg:{}:{}", from.id, name), ReplyClass::Stranger)
        };
        if !ctx.messaging.telegram_replies.allow(&who, class, ctx.now()) {
            return;
        }
        Self::log(ctx, from.id, name, chat);
        let said = commands::run(ctx, &account, true, command).await;
        self.send(chat, &said.text(TELEGRAM), false, None).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The web's `test_an_account_is_named_by_its_handle_else_its_name`.
    #[test]
    fn an_account_is_named_by_its_handle_else_its_name() {
        let mut from = From {
            id: 42,
            first_name: "Asha".into(),
            last_name: "Rao".into(),
            username: "asha".into(),
        };
        assert_eq!(label_of(&from), "@asha");
        from.username.clear();
        assert_eq!(label_of(&from), "Asha Rao");
        from.last_name.clear();
        assert_eq!(label_of(&from), "Asha");
        from.first_name.clear();
        assert_eq!(label_of(&from), "42");
    }
}
