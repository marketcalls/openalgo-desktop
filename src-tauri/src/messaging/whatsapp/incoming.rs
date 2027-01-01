//! A message that arrives at the linked device, and who is to have it: this
//! bot's own commands, the trader's Agent bots, or nobody (the web's
//! `_handle_inbound` and `_to_agent`).
//!
//! The device sees every chat of the account. SECURITY: only what the owner
//! types in their chat with themselves ("Message yourself") is a command or
//! words for a bot. What this device sent comes back there from the same
//! account, and is neither.

use super::{command_gate, commands, route_command, WaGate, WaRoute};
use crate::agent::chat_apps::whatsapp as agent;
use crate::state::AppState;
use std::sync::Arc;
use tokio::sync::mpsc;
use whatsapp_rust::prelude::{wa, MessageExt, MessageInfo};
use whatsapp_rust::types::message::EditAttribute;
use whatsapp_rust::Client;

/// A message, as WhatsApp hands it over.
#[derive(Debug, Clone)]
pub(super) struct Incoming {
    pub is_from_me: bool,
    pub is_group: bool,
    pub sender: String,
    /// Which of the sender's devices it was typed on.
    pub device: u16,
    pub chat: String,
    pub text: String,
    /// Its sender typed it: it was not forwarded, and is no edit of one that
    /// was read before.
    pub typed: bool,
}

impl Incoming {
    /// Only the words of the message itself are read: what it quotes, a file
    /// with it and a link's preview are not the sender's.
    pub(super) fn of(message: &wa::Message, info: &MessageInfo) -> Incoming {
        let source = &info.source;
        let edited = info.edit != EditAttribute::Empty || message.edited_message.is_some();
        Incoming {
            is_from_me: source.is_from_me,
            is_group: source.is_group,
            sender: source.sender.to_non_ad_string(),
            device: source.sender.device,
            chat: source.chat.to_non_ad_string(),
            text: message.text_content().unwrap_or("").trim().to_string(),
            typed: !edited && !message.is_forwarded(),
        }
    }
}

/// The account the device is linked to, and which of its devices this one is.
pub(super) struct Own {
    pub jids: Vec<String>,
    pub device: Option<u16>,
}

impl Own {
    pub(super) fn of(client: &Client) -> Own {
        let phone = client.get_pn();
        let device = phone.as_ref().map(|jid| jid.device);
        let jids = [phone, client.get_lid()].into_iter().flatten();
        Own {
            jids: jids.map(|jid| jid.to_non_ad_string()).collect(),
            device,
        }
    }
}

/// What the run's worker does, one after another.
pub(super) enum Job {
    /// One of this bot's commands, and the chat its reply goes to.
    Command {
        chat: String,
        sender: String,
        text: String,
    },
    /// What the owner wrote to their bots.
    ToTheAgent(String),
}

/// What becomes of a message.
pub(super) enum To {
    Nobody,
    Worker(Job),
    /// Somebody who is not answered is told so, with this line.
    Stranger {
        chat: String,
        line: &'static str,
    },
}

impl Job {
    pub(super) async fn run(self, app: &Arc<AppState>) {
        match self {
            Job::Command { chat, sender, text } => {
                commands::dispatch(app, &chat, &sender, &text).await;
            }
            Job::ToTheAgent(text) => agent::take(app, text).await,
        }
    }
}

pub(super) fn goes_to(app: &AppState, own: &Own, message: Incoming) -> To {
    let Incoming { chat, text, .. } = message;
    let now = app.now();
    if text.is_empty() {
        return To::Nobody;
    }
    if message.is_from_me {
        // SECURITY: a copy of what this device sent is never the owner's, so
        // the words of a bot or of an alert run no command and ask no bot.
        let from_here = own.device == Some(message.device);
        if app.messaging.whatsapp.sent.came_back(&text, now) || from_here {
            return To::Nobody;
        }
    }
    let to_self = command_gate(message.is_from_me, message.is_group, &chat, &own.jids);
    if to_self == WaGate::Allow && (!text.starts_with('/') || agent::is_command(&text)) {
        return match message.typed {
            true => To::Worker(Job::ToTheAgent(text)),
            false => To::Nobody,
        };
    }
    if !text.starts_with('/') {
        return To::Nobody;
    }
    let replies = &app.messaging.whatsapp_replies;
    let (mine, group) = (message.is_from_me, message.is_group);
    match route_command(mine, group, &chat, &own.jids, replies, now) {
        WaRoute::Dispatch => To::Worker(Job::Command {
            chat,
            sender: message.sender,
            text,
        }),
        WaRoute::Drop => To::Nobody,
        WaRoute::Reply(line) => To::Stranger { chat, line },
    }
}

/// Hand a message on: to the run's `worker`, which takes them in the order
/// they came.
pub(super) fn on_message(
    app: &Arc<AppState>,
    own: &Own,
    worker: &mpsc::Sender<Job>,
    message: Incoming,
) {
    match goes_to(app, own, message) {
        To::Nobody => {}
        To::Worker(job) => {
            if worker.try_send(job).is_err() {
                tracing::warn!("A WhatsApp message was dropped: too many waiting");
            }
        }
        To::Stranger { chat, line } => {
            tracing::debug!("WhatsApp command from someone other than the owner refused");
            let me = app.clone();
            app.spawn(async move {
                me.messaging.whatsapp.send(&me, &[chat], line).await;
            });
        }
    }
}

#[cfg(test)]
mod tests;
