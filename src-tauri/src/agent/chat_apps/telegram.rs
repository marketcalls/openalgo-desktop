//! Writing to a trader's private chat with OpenAlgo's Telegram bot (the web's
//! `services/agent/telegram_chat.py`): plain text laid out for a phone,
//! without link previews, through the bot that already runs. What is sent
//! stops when that is stopped.

use super::bridge;
use super::held::answer_in;
use super::messenger::{leaves, Attached, Delivery, Messenger, Out, Still};
use super::store::Account;
use crate::agent::media::found::Kind;
use crate::messaging::telegram::api::{BotApi, TgError};
use crate::messaging::telegram::TelegramService;
use crate::state::AppState;
use async_trait::async_trait;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

/// The web's `MESSAGE_CHARS`, under Telegram's own 4096.
pub(super) const MESSAGE_CHARS: usize = 4000;
/// The largest file a bot may send, and the largest it may send as a photo.
pub(super) const FILE_BYTES: u64 = 50 * 1024 * 1024;
const PHOTO_BYTES: usize = 10 * 1024 * 1024;
const CAPTION_CHARS: usize = 1024;
const WORKING_TIMEOUT: Duration = Duration::from_secs(5);

/// How a file is sent: the method, and its field for the file.
type Way = (&'static str, &'static str);
const DOCUMENT: Way = ("sendDocument", "document");

fn way_of(file: &Attached) -> Way {
    match file.media.kind {
        _ if file.media.mime == "image/gif" => ("sendAnimation", "animation"),
        Kind::Image if file.bytes.len() <= PHOTO_BYTES => ("sendPhoto", "photo"),
        Kind::Image => DOCUMENT,
        Kind::Video => ("sendVideo", "video"),
        Kind::Audio => ("sendAudio", "audio"),
    }
}

pub(super) struct Telegram {
    api: BotApi,
    chat: i64,
}

impl Telegram {
    /// The way to `account`'s chat, while the bot it was paired with is on.
    ///
    /// SECURITY: a trader has the same chat with every bot, so another one is
    /// told apart by its token.
    pub(super) async fn to(app: &Arc<AppState>, account: &Account) -> Option<Telegram> {
        let chat = account.chat.parse().ok()?;
        let token = app.blocking(|ctx| Ok(TelegramService::token_while_on(ctx)));
        let token = token.await.ok().flatten()?;
        let api = app.messaging.telegram.api(app, token);
        (api.bot() == account.through).then_some(Telegram { api, chat })
    }

    fn message(&self, text: &str) -> Value {
        json!({
            "chat_id": self.chat,
            "text": text,
            "link_preview_options": {"is_disabled": true},
        })
    }

    async fn send_as(&self, way: Way, file: &Attached) -> Result<Value, TgError> {
        let part = file.part().ok_or(TgError::Decode)?;
        let caption = file.caption.chars().take(CAPTION_CHARS).collect();
        self.api.send_file(self.chat, way, part, caption).await
    }

    /// Send a file as what it is, or as a document where Telegram does not take
    /// it as that (a picture that is too long, a sound of another format).
    async fn send_file(&self, file: &Attached, still: &dyn Still) -> Result<Value, TgError> {
        let way = way_of(file);
        match self.send_as(way, file).await {
            Err(refused) if refused.code() == Some(400) && way != DOCUMENT => {
                if !still.goes().await {
                    return Err(refused);
                }
                self.send_as(DOCUMENT, file).await
            }
            sent => sent,
        }
    }
}

/// A pressed Approve or Deny of a request.
pub(crate) struct Press {
    token: String,
    approve: bool,
    /// The message the button is under, and what it says.
    message: i64,
    shown: String,
}

impl Press {
    /// What a button's `data` says; none for one of the bot's other buttons.
    pub(crate) fn of(data: &str, message: &Value) -> Option<Press> {
        let (token, approve) = answer_in(data)?;
        Some(Press {
            token: token.into(),
            approve,
            message: message["message_id"].as_i64().unwrap_or_default(),
            shown: message["text"].as_str().unwrap_or_default().into(),
        })
    }

    /// Take it, and say what came of it: below the request once that is over,
    /// whose buttons go, else in a message of its own.
    pub(crate) async fn take(self, app: &Arc<AppState>, account: &Account) {
        let Some(said) = bridge::press(app, account, &self.token, self.approve).await else {
            return;
        };
        let Some(text) = leaves(app, &said.text).await else {
            return;
        };
        let Some(way) = Telegram::to(app, account).await else {
            return;
        };
        if said.waits || self.shown.is_empty() {
            way.send(&Out::Words(&text)).await;
            return;
        }
        let mut over = way.message(&format!("{}\n\n{}", self.shown, text));
        over["message_id"] = json!(self.message);
        if let Err(e) = way.api.call("editMessageText", over).await {
            tracing::warn!("A request in Telegram was not marked as answered: {}", e);
        }
    }
}

#[async_trait]
impl Messenger for Telegram {
    async fn send(&self, what: &Out<'_>) -> Delivery {
        let sent = match what {
            // Its own handler sends the bots to pick from, with their buttons.
            Out::Words(text) | Out::Bots { text, .. } => {
                self.api.call("sendMessage", self.message(text)).await
            }
            Out::Request {
                text,
                button,
                can_approve,
            } => {
                let mut row = vec![json!({"text": "Deny", "callback_data": button.denies()})];
                if *can_approve {
                    let approve = json!({"text": "Approve", "callback_data": button.approves()});
                    row.insert(0, approve);
                }
                let mut message = self.message(text);
                message["reply_markup"] = json!({"inline_keyboard": [row]});
                self.api.call("sendMessage", message).await
            }
            Out::File { file, still } => self.send_file(file, *still).await,
        };
        let Err(refused) = sent else {
            return Delivery::Taken;
        };
        tracing::warn!("An agent's message was not sent to Telegram: {}", refused);
        Delivery::after(refused.retry_after().map(Duration::from_secs))
    }

    async fn working(&self) {
        let typing = json!({"chat_id": self.chat, "action": "typing"});
        let api = &self.api;
        let sent = api.call_with_timeout("sendChatAction", typing, WORKING_TIMEOUT);
        if let Err(e) = sent.await {
            tracing::debug!("Telegram was not told that an agent is at work: {}", e);
        }
    }
}
