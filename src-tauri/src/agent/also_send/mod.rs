//! "Also send to": the alert channels the answer of a check-back, a watch or
//! a routine goes to, besides its chat (the web's
//! `services/agent/report_delivery.py`).
//!
//! - [`SendTo`] is the choice; [`deliver`] sends an answer there, each
//!   channel on a queue of its own; `layout` is how an answer reads in each
//!   app (`markdown` and `inline` do the web's `chat_markdown.py`).
//! - **The trader chooses.** They tick a channel beside the check-back or the
//!   watch, or ask for it in the chat; what a bot names where nobody asked,
//!   or where text from outside may have, is not taken ([`Chooser`]).
//! - **What leaves is masked first**, before it is laid out and cut, as it is
//!   written and as it will be read
//!   ([`leaving::masked`](crate::agent::leaving::masked)): no key and no
//!   account id of the broker goes with it.
//!
//! Slack and Discord are the saved webhooks here, which nothing answers
//! (`send_places` says so in the web's words: `webhook`).

pub mod deliver;
pub(super) mod inline;
mod layout;
pub(super) mod markdown;

use crate::agent::bots::lasting::Asker;
use crate::agent::check_backs;
use crate::agent::contract::tool::ToolCtx;
use crate::agent::prompts::PromptSection;
use crate::agent::routines::store::reports::sends_to;
use crate::agent::unattended::{StartedFor, TurnOrigin};
use crate::error::Result;
use crate::messaging::channels::{self, ChannelName};
use crate::state::AppState;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;

const SENT_AS_TEXT: &str = "\
This answer is also sent as text to the trader's alert channels, which show no card,
chart or view. A data tool's card, a show_data view, and the rows a view's Table
or Chart writes out, go with it as text tables. Figures a view reads with Query, or a live or
market component or a chart tool shows, do not, and neither do a dashboard's:
every figure the trader needs from those must be written out in your answer.";

/// Where Slack and Discord reach the trader: the alert channel's webhook.
const WEBHOOK: &str = "webhook";

/// The channels an answer also goes to, each once, in the channels' order.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "Kept", into = "Kept")]
pub struct SendTo(Vec<ChannelName>);

/// The choice as it is stored and sent, in the web's words.
#[derive(Serialize, Deserialize)]
struct Kept {
    #[serde(default)]
    send_to: Vec<String>,
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    send_places: Map<String, Value>,
}

impl From<Kept> for SendTo {
    fn from(kept: Kept) -> Self {
        SendTo::of(kept.send_to.iter().filter_map(|n| ChannelName::parse(n)))
    }
}

impl From<SendTo> for Kept {
    fn from(to: SendTo) -> Self {
        let webhooks = to.0.iter().filter(|c| c.uses_webhook());
        Kept {
            send_to: to.0.iter().map(|c| c.name().to_string()).collect(),
            send_places: webhooks
                .map(|c| (c.name().to_string(), json!(WEBHOOK)))
                .collect(),
        }
    }
}

impl SendTo {
    fn of(chosen: impl IntoIterator<Item = ChannelName>) -> Self {
        let chosen: Vec<ChannelName> = chosen.into_iter().collect();
        let all = ChannelName::ALL.into_iter();
        SendTo(all.filter(|c| chosen.contains(c)).collect())
    }

    pub fn channels(&self) -> &[ChannelName] {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// `Telegram`, `Telegram and Slack`, `A, B and C`.
    pub fn labels(&self) -> String {
        labels(&self.0)
    }

    /// As the routes name them.
    pub fn names(&self) -> Vec<&'static str> {
        self.0.iter().map(|c| c.name()).collect()
    }

    /// As a row of the page carries it.
    pub fn write_into(&self, row: &mut Map<String, Value>) {
        if let Ok(Value::Object(kept)) = serde_json::to_value(self) {
            row.extend(kept);
        }
    }

    /// The choice a request makes: the names of channels that are set up. One
    /// that is in `stored` may stay when it stops being set up; what is sent
    /// there then fails and says why. A refusal is a sentence for whoever
    /// chose.
    pub fn chosen(
        app: &AppState,
        raw: &Value,
        stored: &SendTo,
    ) -> Result<std::result::Result<SendTo, String>> {
        let chosen = match named(raw) {
            Ok(chosen) => chosen,
            Err(why) => return Ok(Err(why)),
        };
        let mut missing = Vec::new();
        for channel in &chosen.0 {
            if !stored.0.contains(channel) && !channels::status(app, *channel)?.configured {
                missing.push(*channel);
            }
        }
        Ok(if missing.is_empty() {
            Ok(chosen)
        } else {
            let (verb, them) = if missing.len() == 1 {
                ("is", "it")
            } else {
                ("are", "them")
            };
            Err(format!(
                "{} {} not set up. Set {} up on the Alerts page first, then choose {} here.",
                labels(&missing),
                verb,
                them,
                them
            ))
        })
    }
}

fn labels(channels: &[ChannelName]) -> String {
    let shown: Vec<&str> = channels.iter().map(|c| c.label()).collect();
    match shown.split_last() {
        Some((last, [])) => last.to_string(),
        Some((last, rest)) => format!("{} and {}", rest.join(", "), last),
        None => String::new(),
    }
}

/// `raw` as known channels; null is none.
fn named(raw: &Value) -> std::result::Result<SendTo, String> {
    if raw.is_null() {
        return Ok(SendTo::default());
    }
    let names: Option<Vec<&str>> = raw
        .as_array()
        .and_then(|names| names.iter().map(Value::as_str).collect());
    let Some(names) = names else {
        return Err("send_to must be a list of channel names.".into());
    };
    let unknown: BTreeSet<&str> = names
        .iter()
        .copied()
        .filter(|name| ChannelName::parse(name).is_none())
        .collect();
    if !unknown.is_empty() {
        let unknown: Vec<&str> = unknown.into_iter().collect();
        return Err(format!(
            "Unknown channel: {}. Choose from {}.",
            unknown.join(", "),
            ChannelName::ALL.map(ChannelName::name).join(", ")
        ));
    }
    Ok(SendTo::of(names.into_iter().filter_map(ChannelName::parse)))
}

/// A bot naming channels in a tool call.
///
/// SECURITY: what an answer is sent to is the trader's choice, and a web page
/// or a file the chat has read can ask for it in the bot's name. So a channel
/// a bot names is taken in the trader's own turn, of a chat that has read
/// nothing from outside. Anywhere else it can only keep what the trader chose
/// before: for the same row, or for the one this answer was started by. To
/// send to less is always taken.
#[derive(Debug, Clone)]
pub struct Chooser {
    asker: Asker,
    started_for: Option<StartedFor>,
}

/// What of the channels a bot named is taken, and what is left for the
/// trader to choose.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Choice {
    pub to: SendTo,
    left: SendTo,
}

impl Chooser {
    pub fn of(ctx: &ToolCtx) -> Chooser {
        Chooser {
            asker: Asker::of(ctx, None),
            started_for: ctx.unattended,
        }
    }

    /// The answer the bot calls in has read text from outside OpenAlgo.
    pub fn has_read_outside(&self) -> bool {
        self.asker.outside
    }

    /// What `raw` comes to for a row that has `stored`; the refusal is for
    /// the bot.
    pub fn choose(
        &self,
        app: &AppState,
        conn: &Connection,
        raw: &Value,
        stored: &SendTo,
    ) -> Result<std::result::Result<Choice, String>> {
        let named = match SendTo::chosen(app, raw, stored)? {
            Ok(named) => named,
            Err(why) => return Ok(Err(why)),
        };
        if self.asker.why(conn).is_none() {
            return Ok(Ok(Choice {
                to: named,
                left: SendTo::default(),
            }));
        }
        let chosen = started_with(conn, self.started_for)?.to;
        let may = |channel: &ChannelName| stored.0.contains(channel) || chosen.0.contains(channel);
        let (to, left) = named.0.into_iter().partition(may);
        Ok(Ok(Choice {
            to: SendTo(to),
            left: SendTo(left),
        }))
    }
}

impl Choice {
    /// How a reply ends: where the answer also goes, and what the bot could
    /// not choose.
    pub fn line(&self) -> String {
        let mut line = String::new();
        if !self.to.is_empty() {
            line.push_str(&format!(
                " Its answer is also sent to {}.",
                self.to.labels()
            ));
        }
        if !self.left.is_empty() {
            line.push_str(&format!(
                " It is not sent to {}: here only the trader chooses that, under \"Also send to\" beside it. Tell them so.",
                self.left.labels()
            ));
        }
        line
    }
}

/// What the row that started an answer was set with; nothing for any other
/// answer.
fn started_with(conn: &Connection, started_for: Option<StartedFor>) -> Result<SetWith> {
    match started_for {
        Some(StartedFor {
            origin: TurnOrigin::CheckBack | TurnOrigin::Watch,
            row,
        }) => check_backs::store::set_with(conn, row),
        Some(StartedFor {
            origin: TurnOrigin::Routine,
            row,
        }) => Ok(SetWith {
            to: sends_to(conn, row)?,
            ..SetWith::default()
        }),
        None => Ok(SetWith::default()),
    }
}

/// Whether an answer started for this is also sent to an alert channel.
pub fn goes_out(conn: &Connection, started_for: Option<StartedFor>) -> Result<bool> {
    Ok(!started_with(conn, started_for)?.to.is_empty())
}

/// What an answer is told that is also sent to an alert channel (the web's
/// `SENT_AS_TEXT_SECTION`): which figures go with it as text tables
/// ([`crate::agent::data::drawn`]), and which it has to write out.
pub fn section(
    conn: &Connection,
    started_for: Option<StartedFor>,
) -> Result<Option<PromptSection>> {
    Ok(goes_out(conn, started_for)?.then(|| {
        PromptSection::new(
            "sent_as_text",
            "THIS TURN: ALSO SENT AS TEXT",
            SENT_AS_TEXT,
            72,
        )
    }))
}

/// The channels that are set up now, which "Also send to" offers.
pub fn set_up(app: &AppState) -> Result<Vec<&'static str>> {
    let mut names = Vec::new();
    for channel in ChannelName::ALL {
        if channels::status(app, channel)?.configured {
            names.push(channel.name());
        }
    }
    Ok(names)
}

/// What a check-back or a watch was set with, and its answer starts with:
/// the switches of the chat it was set in, and where the answer also goes
/// (the web's `options`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetWith {
    #[serde(default)]
    pub trading_enabled: bool,
    #[serde(default)]
    pub web_search: bool,
    #[serde(flatten)]
    pub to: SendTo,
}

impl SetWith {
    /// As it is stored.
    pub fn stored(&self) -> Result<String> {
        Ok(serde_json::to_string(self)?)
    }

    /// As it was stored; with everything off where that cannot be read.
    pub fn read(stored: &str) -> SetWith {
        serde_json::from_str(stored).unwrap_or_else(|e| {
            tracing::error!(
                "What a check-back or a watch was set with cannot be read, so its answer has no order tools: {}",
                e
            );
            SetWith::default()
        })
    }
}

#[cfg(test)]
mod tests;
