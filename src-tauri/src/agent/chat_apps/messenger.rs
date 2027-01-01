//! How a chat app is written to: a text in its own marks and in messages as
//! long as it takes, and the sign that a bot is at work.

use super::held::Button;
use super::store::Account;
use super::telegram::{self, Telegram};
use super::whatsapp::{self, WhatsApp};
use crate::agent::also_send::inline::{PLAIN, SLACK};
use crate::agent::also_send::markdown::messages;
use crate::agent::leaving::masked;
use crate::messaging::channels::ChannelName;
use crate::state::AppState;
use async_trait::async_trait;
use std::sync::Arc;

#[async_trait]
pub(super) trait Messenger: Send + Sync {
    /// Send one of the messages [`laid_out`] made; whether the app took it.
    async fn send(&self, message: &str) -> bool;

    /// Send a request and how to answer it, by `button`: Deny, and Approve
    /// when it may be approved here. Whether the app took it.
    async fn ask(&self, text: &str, button: &Button, can_approve: bool) -> bool;

    /// Show for the next few seconds that the bot is at work.
    async fn working(&self);
}

/// `text` in the marks of `app`, as messages no longer than it takes.
pub(super) fn laid_out(app: ChannelName, text: &str) -> Vec<String> {
    match app {
        ChannelName::Telegram => messages(text, telegram::MESSAGE_CHARS, &PLAIN),
        // WhatsApp draws the same signs as Slack.
        ChannelName::WhatsApp => messages(text, whatsapp::MESSAGE_CHARS, &SLACK),
        _ => Vec::new(),
    }
}

/// Whether `app` shows `text` letter for letter, as [`Messenger::ask`] sends
/// it: where a sign in it draws something, what stands there was not read.
pub(super) fn shows_whole(app: ChannelName, text: &str) -> bool {
    match app {
        ChannelName::WhatsApp => whatsapp::as_written(text).is_some(),
        _ => true,
    }
}

/// The way to an account's chat; none while its app's bot is off or cannot be
/// reached with what is stored.
pub(super) async fn to(app: &Arc<AppState>, account: &Account) -> Option<Box<dyn Messenger>> {
    match account.app {
        ChannelName::Telegram => {
            let telegram = Telegram::to(app, account).await?;
            Some(Box::new(telegram))
        }
        ChannelName::WhatsApp => {
            let whatsapp = WhatsApp::to(app, account).await?;
            Some(Box::new(whatsapp))
        }
        _ => None,
    }
}

/// `text` as it may leave OpenAlgo; none when it could not be looked at, and
/// then nothing is sent.
pub(crate) async fn leaves(app: &Arc<AppState>, text: &str) -> Option<String> {
    let text = text.to_string();
    match app.blocking(move |ctx| Ok(masked(ctx, &text))).await {
        Ok(text) => Some(text),
        Err(e) => {
            tracing::error!("A message to a chat app could not be checked: {}", e);
            None
        }
    }
}

/// Send an account one short text: a command's reply, or why no bot answers.
pub(super) async fn tell(app: &Arc<AppState>, account: &Account, text: &str) {
    let Some(text) = leaves(app, text).await else {
        return;
    };
    let Some(way) = to(app, account).await else {
        return;
    };
    for message in laid_out(account.app, &text) {
        if !way.send(&message).await {
            return;
        }
    }
}
