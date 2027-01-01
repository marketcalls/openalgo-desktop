//! Writing to a trader's private chat with OpenAlgo's Telegram bot (the web's
//! `services/agent/telegram_chat.py`): plain text laid out for a phone,
//! without link previews, through the bot that already runs. What is sent
//! stops when that is stopped.

use super::bridge;
use super::held::answer_in;
use super::messenger::{leaves, Delivery, Messenger, Out};
use super::store::Account;
use crate::messaging::telegram::api::BotApi;
use crate::messaging::telegram::TelegramService;
use crate::state::AppState;
use async_trait::async_trait;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

/// The web's `MESSAGE_CHARS`, under Telegram's own 4096.
pub(super) const MESSAGE_CHARS: usize = 4000;
const WORKING_TIMEOUT: Duration = Duration::from_secs(5);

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
        let message = match what {
            // Its own handler sends the bots to pick from, with their buttons.
            Out::Words(text) | Out::Bots { text, .. } => self.message(text),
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
                message
            }
        };
        let Err(refused) = self.api.call("sendMessage", message).await else {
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
