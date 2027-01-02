//! What arrives over Discord's gateway, and what of it is the trader's: a
//! message they typed in their direct message with the bot or in the channel
//! they picked, a button they pressed, and a command of the bot's own.
//!
//! - **In the picked channel an account is the one its direct message paired**,
//!   answered in the channel ([`Account::reply_to`]). Nobody pairs there.
//! - **A press or a command is acknowledged only for an account that is
//!   answered**, and nothing is done for one whose acknowledgement Discord did
//!   not take: the trader was shown that it failed.

use super::api::Api;
use super::{bots, message as sent, Discord, FENCE, FOR_THEM_ALONE, MESSAGE_CHARS, NO_PREVIEWS};
use crate::agent::chat_apps::bots::picked;
use crate::agent::chat_apps::commands::{self, Command, Said};
use crate::agent::chat_apps::connect::arriving::{burn, is_paired, may_answer, take, Press, Typed};
use crate::agent::chat_apps::connect::saved::is_discord_id;
use crate::agent::chat_apps::connect::Live;
use crate::agent::chat_apps::messenger::leaves;
use crate::agent::chat_apps::store::{self, Account};
use crate::messaging::channels::ChannelName;
use crate::state::AppState;
use reqwest::Method;
use serde_json::{json, Value};
use std::sync::Arc;

/// A message a member typed: a new one, and an answer to another.
const TYPED: [u64; 2] = [0, 19];
/// A message that only carries another one.
const FORWARD: u64 = 1;

/// What an interaction is, and how it is acknowledged.
const COMMAND: u64 = 2;
const BUTTON: u64 = 3;
const ANSWER_LATER: u8 = 5;
const EDIT_LATER: u8 = 6;

/// Where something came from: in a direct message with the bot, in the channel
/// the trader picked, or in any other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    Private,
    Picked,
    Elsewhere,
}

fn text<'a>(of: &'a Value, field: &str) -> &'a str {
    of[field].as_str().unwrap_or_default()
}

/// SECURITY: a chat of several people without a server is none of the bot's
/// own, so only Discord's word for a direct message with the bot makes one.
fn place(of: &Value, picked: &str) -> Place {
    let alone = of["context"].is_null() || of["context"] == 1;
    if of["guild_id"].is_null() {
        return if alone {
            Place::Private
        } else {
            Place::Elsewhere
        };
    }
    match !picked.is_empty() && text(of, "channel_id") == picked {
        true => Place::Picked,
        false => Place::Elsewhere,
    }
}

/// The account `user` is in `channel`, as its pairing knows it; none when that
/// could not be read.
async fn account(
    app: &Arc<AppState>,
    live: &Live,
    user: &Value,
    channel: &str,
    place: Place,
) -> Option<Account> {
    let (id, name) = (text(user, "id").to_string(), text(user, "username"));
    if id.is_empty() || channel.is_empty() || place == Place::Elsewhere {
        return None;
    }
    let mut account = Account {
        app: ChannelName::Discord,
        label: match name.is_empty() {
            true => id.clone(),
            false => format!("@{name}"),
        },
        id,
        chat: channel.into(),
        through: live.whose.through(),
        reply_to: None,
    };
    if place == Place::Private {
        return Some(account);
    }
    account.reply_to = Some(channel.into());
    let (id, through) = (account.id.clone(), account.through.clone());
    let paired = app
        .blocking(move |c| store::chat_of(&*c.sqlite.conn()?, ChannelName::Discord, &id, &through));
    match paired.await {
        Ok(Some(chat)) => account.chat = chat,
        Ok(None) => {}
        Err(e) => {
            tracing::error!("A pairing could not be read: {}", e);
            return None;
        }
    }
    Some(account)
}

/// The words of a message a member typed, without a mention of the bot in
/// front of them; none for anything else.
///
/// SECURITY: what a bot or a webhook wrote is not read, nor one that carries
/// another message. What a message answers is not read with it.
fn typed(message: &Value, bot: &str) -> Option<String> {
    let author = &message["author"];
    let by_a_member = author["bot"] != true && message["webhook_id"].is_null();
    let is_typed = message["type"].as_u64().is_some_and(|t| TYPED.contains(&t));
    let carries = message.pointer("/message_reference/type") == Some(&json!(FORWARD))
        || message["message_snapshots"].get(0).is_some();
    if !by_a_member || !is_typed || carries || text(author, "id") == bot {
        return None;
    }
    let words = text(message, "content").trim();
    let mentions = [format!("<@{bot}>"), format!("<@!{bot}>")];
    let named = mentions.iter().find_map(|m| words.strip_prefix(m.as_str()));
    let words = named.unwrap_or(words).trim();
    (!words.is_empty()).then(|| words.to_string())
}

/// A new message.
pub(super) async fn message(app: Arc<AppState>, live: Arc<Live>, message: Value) {
    let Some(words) = typed(&message, &live.whose.bot_user_id) else {
        return;
    };
    let place = place(&message, &live.whose.channel_id);
    if place == Place::Elsewhere {
        burn(&app, &words);
        return;
    }
    let (author, channel) = (&message["author"], text(&message, "channel_id"));
    let Some(account) = account(&app, &live, author, channel, place).await else {
        return;
    };
    let typed = Typed {
        account,
        words,
        event: None,
    };
    take(&app, &live, typed).await;
}

/// The command an interaction asks for.
fn command_of(data: &Value) -> Command {
    let options = data["options"].as_array().map_or(&[][..], Vec::as_slice);
    let given = |name: &str| {
        let option = options.iter().find(|option| option["name"] == name);
        option.map_or(&Value::Null, |option| &option["value"])
    };
    match text(data, "name") {
        "pair" => Command::Pair(given("code").as_str().unwrap_or_default().into()),
        "bot" => {
            let number = given("number").as_u64().and_then(|n| n.try_into().ok());
            number.map_or(Command::Bots, Command::Bot)
        }
        name => Command::typed(name, true).unwrap_or(Command::Help),
    }
}

/// One interaction, as it is answered: with a token of its own, which only its
/// address carries.
struct Answering {
    api: Api,
    id: String,
    application: String,
    token: String,
}

impl Answering {
    /// None for an interaction whose id or token is none of Discord's: both go
    /// into an address.
    fn of(app: &AppState, live: &Live, interaction: &Value) -> Option<Answering> {
        let (id, token) = (text(interaction, "id"), text(interaction, "token"));
        let is_one = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'=');
        let whole = is_discord_id(id) && !token.is_empty() && token.bytes().all(is_one);
        whole.then(|| Answering {
            api: Api::new(app, live),
            id: id.into(),
            application: live.whose.application_id.clone(),
            token: token.into(),
        })
    }

    /// Tell Discord that it is answered; whether Discord took that in time.
    async fn acknowledge(&self, kind: u8) -> bool {
        let to = format!("/interactions/{}/{}/callback", self.id, self.token);
        let mut body = json!({"type": kind});
        if kind == ANSWER_LATER {
            body["data"] = json!({"flags": FOR_THEM_ALONE});
        }
        match self.api.answer(Method::POST, &to, &body).await {
            Ok(()) => true,
            Err(e) => {
                tracing::warn!("Discord did not take an answer in time: {}", e);
                false
            }
        }
    }

    /// Put `message` in the place of the one that is answered.
    async fn replace(&self, message: &Value) {
        let (application, token) = (&self.application, &self.token);
        let to = format!("/webhooks/{application}/{token}/messages/@original");
        if let Err(e) = self.api.answer(Method::PATCH, &to, message).await {
            tracing::warn!("An answer in Discord was not shown: {}", e);
        }
    }
}

/// A command of the bot's own, or a pressed button.
pub(super) async fn interaction(app: Arc<AppState>, live: Arc<Live>, interaction: Value) {
    let in_a_server = &interaction["member"]["user"];
    let user = match interaction["user"].is_object() {
        true => &interaction["user"],
        false => in_a_server,
    };
    let place = place(&interaction, &live.whose.channel_id);
    let data = &interaction["data"];
    let kind = interaction["type"].as_u64();
    let asked = (kind == Some(COMMAND)).then(|| command_of(data));
    if let (Some(Command::Pair(code)), true) = (&asked, place != Place::Private) {
        burn(&app, code);
        return;
    }
    let channel = text(&interaction, "channel_id");
    let Some(account) = account(&app, &live, user, channel, place).await else {
        return;
    };
    let Some(paired) = is_paired(&app, &account).await else {
        return;
    };
    let pairs = matches!(asked, Some(Command::Pair(_)));
    if (!paired && !pairs) || !may_answer(&app, &account, paired) {
        return;
    }
    let Some(answering) = Answering::of(&app, &live, &interaction) else {
        return;
    };
    if let Some(command) = asked {
        if answering.acknowledge(ANSWER_LATER).await {
            let private = account.is_private();
            let said = commands::run(&app, &account, private, command).await;
            tell(&app, &account, &answering, &said).await;
        }
    } else if kind == Some(BUTTON) {
        pressed(&app, &account, &answering, &interaction).await;
    }
}

/// Show whoever sent a command what it came to.
async fn tell(app: &Arc<AppState>, account: &Account, answering: &Answering, said: &Said) {
    let text = match said.text(ChannelName::Discord) {
        // It was acknowledged, so something has to be shown.
        nothing if nothing.is_empty() => "Nothing was done.".into(),
        text => text,
    };
    let Some(text) = leaves(app, &text).await else {
        return;
    };
    let choices = said.choices();
    let mut message = sent(&text, (!choices.is_empty()).then(|| bots(choices)));
    message["flags"] = json!(NO_PREVIEWS | FOR_THEM_ALONE);
    if Discord::to(app, account).is_some() {
        answering.replace(&message).await;
    }
}

/// Approve or Deny of a request, or a bot to talk to.
async fn pressed(
    app: &Arc<AppState>,
    account: &Account,
    answering: &Answering,
    interaction: &Value,
) {
    let Some(press) = Press::of(text(&interaction["data"], "custom_id")) else {
        return;
    };
    // SECURITY: where others read along nothing is approved, so such a press
    // is not even acknowledged.
    if matches!(press, Press::Answer { .. }) && !account.is_private() {
        return;
    }
    if !answering.acknowledge(EDIT_LATER).await {
        return;
    }
    let Some((said, again)) = press.take(app, account).await else {
        return;
    };
    let Some(said) = leaves(app, &said).await else {
        return;
    };
    let after = after_press(&interaction["message"], &said, again);
    if Discord::to(app, account).is_some() {
        answering.replace(&after).await;
    }
}

/// A pressed message as it reads now: the request, and below it what the press
/// came to, with its buttons only when they may be pressed again.
fn after_press(shown: &Value, said: &str, again: bool) -> Value {
    let rows = shown["components"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    let buttons = rows.iter().filter_map(|row| row["components"].as_array());
    let picks = buttons
        .flatten()
        .any(|button| picked(text(button, "custom_id")).is_some());
    let card = request_in(text(shown, "content")).filter(|_| !picks);
    let words = match card {
        Some(card) => format!("{card}\n\n{}", said.trim()),
        None => said.trim().to_string(),
    };
    let words: String = words.chars().take(MESSAGE_CHARS).collect();
    sent(&words, Some(json!(if again { rows } else { &[] })))
}

/// The code block a message begins with.
fn request_in(content: &str) -> Option<&str> {
    let end = format!("\n{FENCE}");
    let inside = content.strip_prefix(FENCE)?;
    let closed = inside.find(&end)?;
    content.get(..FENCE.len() + closed + end.len())
}

#[cfg(test)]
mod tests;
