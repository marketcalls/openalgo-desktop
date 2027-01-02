//! What arrives over Slack's socket, and what of it is the trader's: a message
//! they typed in their direct message with the app, a button they pressed
//! there, and `/openalgo`.

use super::{bots, section, text_with, Slack, APPROVAL, BOTS, SAID};
use crate::agent::chat_apps::bots::Choice;
use crate::agent::chat_apps::commands::{self, Command};
use crate::agent::chat_apps::connect::arriving::{burn, is_paired, may_answer, take, Press, Typed};
use crate::agent::chat_apps::connect::Live;
use crate::agent::chat_apps::messenger::{leaves, tell};
use crate::agent::chat_apps::store::Account;
use crate::messaging::channels::ChannelName;
use crate::state::AppState;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

const SLASH_COMMAND: &str = "/openalgo";
const SLASH_PAIR: &str =
    "Send pair and the code in your direct message with this app, not as a slash command.";
const REPLY_TIMEOUT: Duration = Duration::from_secs(15);

fn account(live: &Live, user: &str, channel: &str) -> Account {
    Account {
        app: ChannelName::Slack,
        id: user.into(),
        chat: channel.into(),
        through: live.whose.through(),
        label: user.into(),
        reply_to: None,
    }
}

/// A message's words as they were typed: Slack sends these three escaped.
fn unescaped(text: &str) -> String {
    let angles = text.replace("&lt;", "<").replace("&gt;", ">");
    angles.replace("&amp;", "&")
}

/// Who typed a message, in which channel, and what; none for anything but a
/// new message of a member.
///
/// SECURITY: an edit, what a bot wrote and what came with a file have a
/// subtype or a bot's id. What a message quotes or forwards is in its
/// attachments, which are not read.
fn typed<'a>(event: &'a Value, bot: &str) -> Option<(&'a str, &'a str, String)> {
    let is_new = event["type"] == "message"
        && ["subtype", "bot_id", "app_id", "bot_profile"]
            .iter()
            .all(|field| event[*field].is_null());
    let (user, channel) = (event["user"].as_str()?, event["channel"].as_str()?);
    let words = unescaped(event["text"].as_str()?);
    let whole = !user.is_empty() && !channel.is_empty() && !words.trim().is_empty();
    (is_new && whole && user != bot).then_some((user, channel, words))
}

/// An event of the Events API, `id`.
pub(super) async fn message(app: Arc<AppState>, live: Arc<Live>, payload: Value, id: String) {
    let event = &payload["event"];
    let Some((user, channel, words)) = typed(event, &live.whose.bot_user_id) else {
        return;
    };
    // The manifest asks Slack for direct messages only. In any other chat
    // nothing is answered, and a code that was sent there ends.
    if event["channel_type"] != "im" {
        burn(&app, &words);
        return;
    }
    let account = account(&live, user, channel);
    let typed = Typed {
        account,
        words,
        event: Some(id),
    };
    take(&app, &live, typed).await;
}

/// `/openalgo <command>`, answered to whoever sent it alone.
pub(super) async fn command(app: Arc<AppState>, live: Arc<Live>, payload: Value) {
    let of = |field: &str| payload[field].as_str().unwrap_or_default();
    if of("command") != SLASH_COMMAND || of("user_id").is_empty() {
        return;
    }
    let account = account(&live, of("user_id"), of("channel_id"));
    let Some(paired) = is_paired(&app, &account).await else {
        return;
    };
    let asked = Command::typed(of("text"), paired).unwrap_or(Command::Help);
    let pairs = matches!(asked, Command::Pair(_));
    if (!paired && !pairs) || !may_answer(&app, &account, paired) {
        return;
    }
    let address = of("response_url");
    if pairs {
        reply(&app, &account, address, (SLASH_PAIR, &[])).await;
        return;
    }
    let said = commands::run(&app, &account, true, asked).await;
    let text = said.text(ChannelName::Slack);
    reply(&app, &account, address, (&text, said.choices())).await;
}

/// Answer a command at the address Slack gave with it.
///
/// SECURITY: only at Slack's own, and without a token.
async fn reply(
    app: &Arc<AppState>,
    account: &Account,
    address: &str,
    (text, choices): (&str, &[Choice]),
) {
    let replies = app.agent.chat_apps().connections().outside().slack_replies;
    let runs = Slack::to(app, account).is_some();
    if text.is_empty() || !runs || !address.starts_with(&replies) {
        return;
    }
    let Some(text) = leaves(app, text).await else {
        return;
    };
    let blocks = (!choices.is_empty()).then(|| bots(&text, choices));
    let mut body = text_with(&text, blocks);
    body["response_type"] = json!("ephemeral");
    body["replace_original"] = json!(false);
    let sent = app.http.post(address).timeout(REPLY_TIMEOUT).json(&body);
    if let Err(e) = sent.send().await {
        tracing::warn!("A reply in Slack was not sent: {}", e.without_url());
    }
}

/// A pressed button: Approve or Deny of a request, or a bot to talk to.
pub(super) async fn pressed(app: Arc<AppState>, live: Arc<Live>, payload: Value) {
    let at = |path: &str| payload.pointer(path).and_then(Value::as_str);
    let (Some("block_actions"), Some(user), Some(channel), Some(data)) = (
        at("/type"),
        at("/user/id"),
        at("/channel/id"),
        at("/actions/0/value"),
    ) else {
        return;
    };
    let account = account(&live, user, channel);
    let Some(press) = Press::of(data) else {
        return;
    };
    if is_paired(&app, &account).await != Some(true) || !may_answer(&app, &account, true) {
        return;
    }
    let Some((text, again)) = press.take(&app, &account).await else {
        return;
    };
    let Some(text) = leaves(&app, &text).await else {
        return;
    };
    let shown = payload.pointer("/message/blocks").and_then(Value::as_array);
    let after = after_press(shown.map_or(&[][..], Vec::as_slice), &text, again);
    let marked = match (Slack::to(&app, &account), at("/message/ts")) {
        (Some(slack), Some(ts)) => {
            let mut edit = text_with(&text, Some(json!(after)));
            edit["channel"] = json!(channel);
            edit["ts"] = json!(ts);
            slack.api.call("chat.update", &edit).await.is_ok()
        }
        _ => false,
    };
    if !marked {
        tell(&app, &account, &text).await;
    }
}

/// A pressed message as it reads now: the request, and below it what the press
/// came to, with its buttons only when they may be pressed again.
fn after_press(shown: &[Value], text: &str, again: bool) -> Vec<Value> {
    let is = |block: &Value, id: &str| block["block_id"] == id;
    let picked_a_bot = shown.iter().any(|block| is(block, BOTS));
    let kept = shown
        .iter()
        .filter(|block| block["type"] == "section" && !is(block, SAID) && !picked_a_bot);
    let mut after: Vec<Value> = kept.cloned().collect();
    let mut said = section(text);
    said["block_id"] = json!(SAID);
    after.push(said);
    if again {
        after.extend(shown.iter().filter(|block| is(block, APPROVAL)).cloned());
    }
    after
}

#[cfg(test)]
mod tests;
