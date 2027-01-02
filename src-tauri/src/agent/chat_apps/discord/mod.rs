//! Discord as a chat app: a direct message with the trader's own Discord bot,
//! and one server channel they may pick (the web's
//! `services/agent/discord_chat.py`).
//!
//! - `api`: Discord's HTTP API, which is asked and written to.
//! - `gateway`: the socket over which everything arrives.
//! - `arriving`: what arrives, and what of it is the trader's.
//!
//! SECURITY: the bot token goes to Discord's own API only, in a header. What is
//! sent calls nobody and has no previews, and a request is one code block,
//! where Discord draws nothing and `||` hides nothing.

pub(super) mod api;
mod arriving;
pub(super) mod gateway;

use super::bots::Choice;
use super::held::Button;
use super::messenger::{Delivery, Messenger, Out};
use super::store::Account;
use crate::messaging::channels::ChannelName;
use crate::state::AppState;
use api::Api;
use async_trait::async_trait;
use serde_json::{json, Value};

/// Discord's longest message.
pub(super) const MESSAGE_CHARS: usize = 2_000;
/// The largest file Discord takes from a bot.
pub(super) const FILE_BYTES: u64 = 10 * 1024 * 1024;
const LABEL_CHARS: usize = 80;
/// Buttons in a row, and rows in a message.
const ROW: usize = 5;
const ROWS: usize = 5;
const FENCE: &str = "```";

const PRIMARY: u8 = 1;
const SUCCESS: u8 = 3;
const DANGER: u8 = 4;

/// The flags of a message: no previews, and only for whoever it answers.
const NO_PREVIEWS: u64 = 1 << 2;
const FOR_THEM_ALONE: u64 = 1 << 6;

/// Whether a code block shows `text` letter for letter.
pub(super) fn shows_whole(text: &str) -> bool {
    !text.contains(FENCE)
}

fn button(label: &str, style: u8, carries: String) -> Value {
    let label: String = label.chars().take(LABEL_CHARS).collect();
    json!({"type": 2, "style": style, "label": label, "custom_id": carries})
}

/// Buttons in the rows Discord takes them in.
fn rows(buttons: &[Value]) -> Value {
    let rows = buttons.chunks(ROW).take(ROWS);
    rows.map(|row| json!({"type": 1, "components": row}))
        .collect()
}

fn answers(asked: &Button, can_approve: bool) -> Value {
    let mut buttons = vec![button("Deny", DANGER, asked.denies())];
    if can_approve {
        buttons.insert(0, button("Approve", SUCCESS, asked.approves()));
    }
    rows(&buttons)
}

fn bots(choices: &[Choice]) -> Value {
    let one = |bot: &Choice| button(&bot.name, PRIMARY, bot.button());
    rows(&choices.iter().map(one).collect::<Vec<_>>())
}

/// A message that calls nobody and shows no previews.
fn message(text: &str, components: Option<Value>) -> Value {
    let text: String = text.chars().take(MESSAGE_CHARS).collect();
    let mut message = json!({
        "content": text,
        "allowed_mentions": {"parse": []},
        "flags": NO_PREVIEWS,
    });
    if let Some(components) = components {
        message["components"] = components;
    }
    message
}

pub(super) struct Discord {
    api: Api,
    channel: String,
}

impl Discord {
    /// The way to `account`'s chat, while the connection of the bot it was
    /// paired with runs: the server channel it wrote in while that is still
    /// the one the trader picked, else its direct message.
    pub(super) fn to(app: &AppState, account: &Account) -> Option<Discord> {
        let live = app.agent.chat_apps().connections();
        let live = live.live(ChannelName::Discord);
        let live = live.filter(|live| live.whose.through() == account.through)?;
        let picked = account.reply_to.as_ref();
        let picked = picked.filter(|channel| **channel == live.whose.channel_id);
        Some(Discord {
            channel: picked.unwrap_or(&account.chat).clone(),
            api: Api::new(app, &live),
        })
    }
}

#[async_trait]
impl Messenger for Discord {
    async fn send(&self, what: &Out<'_>) -> Delivery {
        let to = format!("/channels/{}/messages", self.channel);
        let sent = match what {
            Out::Words(text) => self.api.post(&to, &message(text, None)).await,
            Out::Request {
                text,
                button,
                can_approve,
            } => {
                let block = format!("{FENCE}\n{text}\n{FENCE}");
                let request = message(&block, Some(answers(button, *can_approve)));
                self.api.post(&to, &request).await
            }
            Out::Bots { text, choices } => {
                let message = message(text, Some(bots(choices)));
                self.api.post(&to, &message).await
            }
            // One step, and who it is for was asked just now.
            Out::File { file, .. } => {
                let message = message(&file.caption, None);
                self.api.post_file(&to, &message, file).await
            }
        };
        match sent {
            Ok(()) => Delivery::Taken,
            Err(refused) => {
                tracing::warn!("An agent's message was not sent to Discord: {}", refused);
                Delivery::after(refused.pause())
            }
        }
    }

    async fn working(&self) {
        let to = format!("/channels/{}/typing", self.channel);
        if let Err(e) = self.api.post(&to, &json!({})).await {
            tracing::debug!("Discord was not told that an agent is at work: {}", e);
        }
    }
}
