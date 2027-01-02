//! Slack as a chat app: a direct message with the trader's own Slack app (the
//! web's `services/agent/slack_chat.py`).
//!
//! - `api`: Slack's Web API, which is asked and written to.
//! - `socket`: Socket Mode, over which everything arrives.
//! - `arriving`: what arrives, and what of it is the trader's.
//!
//! SECURITY: the bot token goes to Slack's own API only, in a header. What is
//! sent has Slack's control characters escaped, so that nothing a bot repeats
//! calls a channel or hides an address, and has no previews: to make one,
//! Slack would open whatever address a bot writes. A file goes to an address
//! of Slack's own, without the token.

pub(super) mod api;
mod arriving;
pub(super) mod socket;

use super::bots::Choice;
use super::connect::Live;
use super::held::Button;
use super::messenger::{Attached, Delivery, Messenger, Out, Still};
use super::store::Account;
use crate::messaging::channels::webhook::escape_slack;
use crate::messaging::channels::ChannelName;
use crate::state::AppState;
use api::{Api, NotDone};
use async_trait::async_trait;
use serde_json::{json, Value};
use std::sync::Arc;

/// Slack cuts a text at 40,000 characters, and an escaped one can be five times
/// as long as it was.
pub(super) const MESSAGE_CHARS: usize = 8_000;
/// The largest file that is sent (the web's `FILE_BYTES`; Slack takes more).
pub(super) const FILE_BYTES: u64 = 50 * 1024 * 1024;
/// The longest text of a section, and of a button.
const SECTION_CHARS: usize = 3_000;
const BUTTON_CHARS: usize = 75;
/// What Slack makes another character of, also in plain text.
const ENTITIES: [&str; 3] = ["&amp;", "&lt;", "&gt;"];
/// What a phone shows before the request is opened.
const NOTIFY: &str = "Your bot asks you to approve a call.";

/// The blocks of a message, by the names the web gives them.
const APPROVAL: &str = "agent_approval";
const BOTS: &str = "agent_bots";
/// What a press came to, which the next press replaces.
const SAID: &str = "agent_said";

/// Whether a section shows `text` letter for letter.
pub(super) fn shows_whole(text: &str) -> bool {
    text.chars().count() <= SECTION_CHARS && !ENTITIES.iter().any(|e| text.contains(e))
}

/// `text` as it stands, where nothing in it is a mark.
fn section(text: &str) -> Value {
    let text: String = text.chars().take(SECTION_CHARS).collect();
    json!({"type": "section", "text": {"type": "plain_text", "text": text, "emoji": false}})
}

fn button(label: &str, action: &str, carries: String) -> Value {
    let label: String = label.chars().take(BUTTON_CHARS).collect();
    json!({
        "type": "button",
        "text": {"type": "plain_text", "text": label, "emoji": false},
        "action_id": action,
        "value": carries,
    })
}

/// A request, whole and never folded, with its buttons below it.
fn request(text: &str, asked: &Button, can_approve: bool) -> Value {
    let mut whole = section(text);
    whole["expand"] = json!(true);
    let mut deny = button("Deny", "agent_no", asked.denies());
    deny["style"] = json!("danger");
    let mut buttons = vec![deny];
    if can_approve {
        let mut approve = button("Approve", "agent_ok", asked.approves());
        approve["style"] = json!("primary");
        buttons.insert(0, approve);
    }
    json!([whole, {"type": "actions", "block_id": APPROVAL, "elements": buttons}])
}

/// The bots to pick from, below what is said of them.
fn bots(text: &str, choices: &[Choice]) -> Value {
    let one = |(n, bot): (usize, &Choice)| {
        let action = format!("agent_bot_{n}");
        button(&bot.name, &action, bot.button())
    };
    let buttons: Vec<Value> = choices.iter().enumerate().map(one).collect();
    json!([section(text), {"type": "actions", "block_id": BOTS, "elements": buttons}])
}

/// A message, in which no mark of Slack's own works and no address is looked
/// up.
fn text_with(text: &str, blocks: Option<Value>) -> Value {
    let mut message = json!({
        "text": escape_slack(text),
        "unfurl_links": false,
        "unfurl_media": false,
    });
    if let Some(blocks) = blocks {
        message["blocks"] = blocks;
    }
    message
}

pub(super) struct Slack {
    api: Api,
    channel: String,
}

impl Slack {
    /// The way to `account`'s direct message, while the connection of the bot
    /// it was paired with runs.
    pub(super) fn to(app: &AppState, account: &Account) -> Option<Slack> {
        let live = app.agent.chat_apps().connections().live(ChannelName::Slack);
        let live: Arc<Live> = live.filter(|live| live.whose.through() == account.through)?;
        Some(Slack {
            api: Api::new(app, &live),
            channel: account.chat.clone(),
        })
    }

    async fn post(&self, mut message: Value) -> Result<(), NotDone> {
        message["channel"] = json!(self.channel);
        self.api.call("chat.postMessage", &message).await?;
        Ok(())
    }

    /// Share a file, and say below it what it is. A file is there once it is
    /// shared, whatever becomes of the words.
    async fn share(&self, file: &Attached, still: &dyn Still) -> Result<(), NotDone> {
        self.api.share(&self.channel, file, still).await?;
        if file.caption.is_empty() || !still.goes().await {
            return Ok(());
        }
        if let Err(refused) = self.post(text_with(&file.caption, None)).await {
            tracing::warn!("What a file shows was not said in Slack: {}", refused);
        }
        Ok(())
    }
}

#[async_trait]
impl Messenger for Slack {
    async fn send(&self, what: &Out<'_>) -> Delivery {
        let sent = match what {
            Out::Words(text) => self.post(text_with(text, None)).await,
            Out::Request {
                text,
                button,
                can_approve,
            } => {
                let blocks = request(text, button, *can_approve);
                self.post(text_with(NOTIFY, Some(blocks))).await
            }
            Out::Bots { text, choices } => {
                self.post(text_with(text, Some(bots(text, choices)))).await
            }
            Out::File { file, still } => self.share(file, *still).await,
        };
        match sent {
            Ok(()) => Delivery::Taken,
            Err(refused) => {
                tracing::warn!("An agent's message was not sent to Slack: {}", refused);
                Delivery::after(refused.pause())
            }
        }
    }

    /// Slack shows nobody typing for an app's bot: the answer is the only sign.
    async fn working(&self) {}
}
