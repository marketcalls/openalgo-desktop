//! The trader's chat with their Agent bots (`agent::chat_apps`), on the same
//! bot as the commands for a linked API key. It asks for a pairing instead,
//! made with a one-time code from OpenAlgo; the API key is never typed here.
//!
//! An account that is not paired is told nothing, except what became of a
//! code it sent.

use super::{Bot, From};
use crate::agent::chat_apps::bots::Choice;
use crate::agent::chat_apps::bridge;
use crate::agent::chat_apps::commands::{self, Command, Said, MOST_BUTTONS};
use crate::agent::chat_apps::messenger::leaves;
use crate::agent::chat_apps::pairing;
use crate::agent::chat_apps::store::Account;
use crate::agent::chat_apps::telegram::Press;
use crate::messaging::channels::ChannelName;
use crate::messaging::ReplyClass;
use crate::state::AppState;
use serde_json::{json, Value};
use std::sync::Arc;

const TELEGRAM: ChannelName = ChannelName::Telegram;

/// What a button that picks a bot carries, before the bot (the web's
/// `BUTTON_PREFIX`).
const TALK_TO: &str = "agent:bot:";

/// The command `name` is, if it is one of these.
pub(super) fn command(name: &str, args: &[String]) -> Option<Command> {
    match name {
        "pair" => Some(Command::Pair(args.join(" "))),
        "unpair" => Some(Command::Unpair),
        "new" => Some(Command::New),
        "stop" => Some(Command::Stop),
        "bots" => Some(Command::Bots),
        "bot" => match args {
            [number] => Some(number.parse().map_or(Command::Bots, Command::Bot)),
            _ => Some(Command::Bots),
        },
        _ => None,
    }
}

/// What a button of these sends; none for one of the bot's other buttons.
pub(super) fn pressed(data: &str) -> Option<Command> {
    let bot = data.strip_prefix(TALK_TO)?;
    Some(Command::TalkTo(bot.to_string()))
}

/// Whether a message is what its sender typed: not forwarded, not sent
/// through another bot, nor in the name of a channel or a group.
///
/// SECURITY: only the trader's own words reach a bot as theirs, and only those
/// are a command. What they forward was written by somebody else.
pub(super) fn is_own(message: &Value) -> bool {
    const NOT_OWN: [&str; 8] = [
        "forward_origin",
        "forward_from",
        "forward_from_chat",
        "forward_sender_name",
        "forward_date",
        "is_automatic_forward",
        "via_bot",
        "sender_chat",
    ];
    let from_a_bot = message.pointer("/from/is_bot") == Some(&json!(true));
    !from_a_bot && NOT_OWN.iter().all(|field| message.get(field).is_none())
}

/// One button for each bot, as many as are shown.
fn buttons(choices: &[Choice]) -> Value {
    let shown = choices.iter().take(MOST_BUTTONS);
    let rows: Vec<Value> = shown
        .map(
            |c| json!([{"text": c.name, "callback_data": format!("{}{}", TALK_TO, c.reference())}]),
        )
        .collect();
    json!({"inline_keyboard": rows})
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
    /// Words for a bot, from whoever wrote them. Only the text of a message is
    /// read: what it quotes, a file with it and a link's preview are not the
    /// sender's words.
    pub(super) async fn on_words(
        ctx: &Arc<AppState>,
        message: &Value,
        text: &str,
        chat: i64,
        from: &From,
    ) {
        if chat == from.id && is_own(message) && !text.trim().is_empty() {
            bridge::take(ctx, account_of(chat, from), text.to_string()).await;
        }
    }

    /// Answer one of these commands. A code is answered each time, and five
    /// wrong ones pause the account ([`crate::agent::chat_apps::codes`]).
    pub(super) async fn on_agent_command(
        &self,
        ctx: &Arc<AppState>,
        name: &str,
        command: Command,
        message: &Value,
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
        if !is_own(message) || !Self::may_answer(ctx, &account, pairs).await {
            return;
        }
        Self::log(ctx, from.id, name, chat);
        let said = commands::run(ctx, &account, true, command).await;
        let markup = match &said {
            Said::PickOne(choices) => Some(buttons(choices)),
            _ => None,
        };
        if let Some(text) = said_here(ctx, &said).await {
            self.send(chat, &text, false, markup).await;
        }
    }

    /// Whether the account is answered: a paired one, or any that sends a
    /// code, as often as a member is.
    async fn may_answer(ctx: &Arc<AppState>, account: &Account, pairs: bool) -> bool {
        if !pairs && !matches!(pairing::of(ctx, account).await, Ok(Some(_))) {
            return false;
        }
        let who = format!("tg:{}:agent", account.id);
        let replies = &ctx.messaging.telegram_replies;
        replies.allow(&who, ReplyClass::Member, ctx.now())
    }

    /// Do what a pressed button says: the words that take its message's place.
    pub(super) async fn on_agent_button(
        &self,
        ctx: &Arc<AppState>,
        command: Command,
        message: i64,
        chat: i64,
        from: &From,
    ) {
        let account = account_of(chat, from);
        if chat != from.id || !Self::may_answer(ctx, &account, false).await {
            return;
        }
        let said = commands::run(ctx, &account, true, command).await;
        if let Some(text) = said_here(ctx, &said).await {
            self.edit(chat, message, &text, false, None).await;
        }
    }

    /// An Approve or Deny was pressed. It is taken in a task of its own, as
    /// the bot's other messages do not wait for what it sets going.
    pub(super) async fn on_agent_answer(ctx: &Arc<AppState>, press: Press, chat: i64, from: &From) {
        let account = account_of(chat, from);
        if chat != from.id || !Self::may_answer(ctx, &account, false).await {
            return;
        }
        let app = ctx.clone();
        ctx.spawn(async move { press.take(&app, &account).await });
    }
}

/// The reply as it may leave; none when there is none.
async fn said_here(ctx: &Arc<AppState>, said: &Said) -> Option<String> {
    let text = said.text(TELEGRAM);
    if text.is_empty() {
        return None;
    }
    leaves(ctx, &text).await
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
