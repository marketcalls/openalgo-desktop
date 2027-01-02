//! How a chat app is written to: a text in its own marks and in messages as
//! long as it takes, and the sign that a bot is at work.

use super::bots::Choice;
use super::discord::{self, Discord};
use super::held::Button;
use super::slack::{self, Slack};
use super::store::Account;
use super::telegram::{self, Telegram};
use super::whatsapp::{self, WhatsApp};
use crate::agent::also_send::inline::{DISCORD, PLAIN, SLACK};
use crate::agent::also_send::markdown::messages;
use crate::agent::leaving::masked;
use crate::agent::media::found::MediaType;
use crate::messaging::channels::ChannelName;
use crate::state::AppState;
use async_trait::async_trait;
use bytes::Bytes;
use reqwest::multipart::Part;
use std::sync::Arc;
use std::time::Duration;

/// The longest pause before a message that is waited for.
const LONGEST_PAUSE: Duration = Duration::from_secs(30);

/// How long an app may take over a file.
pub(super) const FILE_TIMEOUT: Duration = Duration::from_secs(120);

/// A file one of the trader's chats keeps, on its way to an app.
pub(super) struct Attached {
    /// OpenAlgo's own name for it.
    pub name: String,
    pub media: &'static MediaType,
    pub bytes: Bytes,
    /// Its description in the app's own marks, or nothing.
    pub caption: String,
}

impl Attached {
    /// As a form sends it. The bytes are not copied.
    pub(super) fn part(&self) -> Option<Part> {
        let part = Part::stream(self.bytes.clone()).file_name(self.name.clone());
        part.mime_str(self.media.mime).ok()
    }
}

/// Whether what is on its way may still go to the account it is for.
///
/// SECURITY: a file takes an app minutes, and some take it in several steps.
/// It is asked before each of them, so that nothing arrives after the pairing,
/// the sign-in or the chat is gone.
#[async_trait]
pub(super) trait Still: Sync {
    async fn goes(&self) -> bool;
}

/// One message on its way to an app.
pub(super) enum Out<'a> {
    /// One of the messages [`laid_out`] made.
    Words(&'a str),
    /// A request and how to answer it, by `button`: Deny, and Approve when it
    /// may be approved there.
    Request {
        text: &'a str,
        button: &'a Button,
        can_approve: bool,
    },
    /// The bots to pick from, each with a button where the app has them.
    Bots {
        text: &'a str,
        choices: &'a [Choice],
    },
    File {
        file: &'a Attached,
        still: &'a dyn Still,
    },
}

/// What became of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Delivery {
    Taken,
    Not,
    /// The app asks for a pause first.
    ///
    /// SECURITY: who may be written to is asked again after it. An account can
    /// be unpaired, or its bot stopped, in the meantime.
    NotYet(Duration),
}

impl Delivery {
    /// Not sent, for an app that asks to try again in `pause`.
    pub(super) fn after(pause: Option<Duration>) -> Delivery {
        let pause = pause.filter(|pause| *pause <= LONGEST_PAUSE);
        pause.map_or(Delivery::Not, Delivery::NotYet)
    }
}

#[async_trait]
pub(super) trait Messenger: Send + Sync {
    async fn send(&self, what: &Out<'_>) -> Delivery;

    /// Show for the next few seconds that the bot is at work.
    async fn working(&self);
}

/// `text` in the marks of `app`, as messages no longer than it takes.
pub(super) fn laid_out(app: ChannelName, text: &str) -> Vec<String> {
    match app {
        ChannelName::Telegram => messages(text, telegram::MESSAGE_CHARS, &PLAIN),
        // WhatsApp draws the same signs as Slack.
        ChannelName::WhatsApp => messages(text, whatsapp::MESSAGE_CHARS, &SLACK),
        ChannelName::Slack => messages(text, slack::MESSAGE_CHARS, &SLACK),
        ChannelName::Discord => messages(text, discord::MESSAGE_CHARS, &DISCORD),
    }
}

/// The most bytes of a file that is sent to `app`.
pub(super) fn largest_file(app: ChannelName) -> u64 {
    match app {
        ChannelName::Telegram => telegram::FILE_BYTES,
        ChannelName::WhatsApp => whatsapp::FILE_BYTES,
        ChannelName::Slack => slack::FILE_BYTES,
        ChannelName::Discord => discord::FILE_BYTES,
    }
}

/// Whether `app` shows `text` letter for letter, as [`Out::Request`] is
/// sent: where a sign in it draws something, what stands there was not read.
pub(super) fn shows_whole(app: ChannelName, text: &str) -> bool {
    match app {
        ChannelName::Telegram => true,
        ChannelName::WhatsApp => whatsapp::as_written(text).is_some(),
        ChannelName::Slack => slack::shows_whole(text),
        ChannelName::Discord => discord::shows_whole(text),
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
        ChannelName::WhatsApp => Some(Box::new(WhatsApp::to(app, account))),
        ChannelName::Slack => Some(Box::new(Slack::to(app, account)?)),
        ChannelName::Discord => Some(Box::new(Discord::to(app, account)?)),
    }
}

/// Send `account` one message, once.
pub(super) async fn send_once(app: &Arc<AppState>, account: &Account, what: &Out<'_>) -> Delivery {
    if let Out::File { still, .. } = what {
        if !still.goes().await {
            return Delivery::Not;
        }
    }
    match to(app, account).await {
        Some(way) => way.send(what).await,
        None => Delivery::Not,
    }
}

/// Send `account` one message, after a pause where the app asks for one;
/// whether the app took it.
async fn send(app: &Arc<AppState>, account: &Account, what: &Out<'_>) -> bool {
    let mut sent = send_once(app, account, what).await;
    if let Delivery::NotYet(pause) = sent {
        tokio::time::sleep(pause).await;
        sent = send_once(app, account, what).await;
    }
    sent == Delivery::Taken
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
    tell_with(app, account, text, &[]).await;
}

/// As [`tell`], with the bots to pick from below it.
pub(super) async fn tell_with(
    app: &Arc<AppState>,
    account: &Account,
    text: &str,
    choices: &[Choice],
) {
    let Some(text) = leaves(app, text).await else {
        return;
    };
    let messages = laid_out(account.app, &text);
    for (i, text) in messages.iter().enumerate() {
        let what = match i + 1 == messages.len() && !choices.is_empty() {
            true => Out::Bots { text, choices },
            false => Out::Words(text),
        };
        if !send(app, account, &what).await {
            return;
        }
    }
}
