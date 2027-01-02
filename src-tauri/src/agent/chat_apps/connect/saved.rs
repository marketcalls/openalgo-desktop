//! The Slack and Discord connections the trader saved (the web's
//! `services/agent/chat_app_store.py`).
//!
//! - **The tokens are sealed in the Agent's vault**
//!   ([`crate::agent::models::secrets`], `chat_app:{app}:{field}`), like its
//!   other keys: a copy of the database does not open them, and a fresh start
//!   or an account reset drops them.
//! - **What is not secret** (whose bot it is, the workspace, the Discord channel
//!   the trader picked) is one Agent setting for each app.
//!
//! SECURITY: a token is read here and given to the app's own connection only.
//! The page is told whether one is saved, and nothing of it.

use crate::agent::models::secrets;
use crate::agent::settings::store as settings;
use crate::db::sqlite::write_transaction;
use crate::error::Result;
use crate::messaging::channels::ChannelName;
use crate::security::{Secret, SecurityManager};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Slack's token for the connection, and the one that sends. Discord has the
/// second only.
const APP_TOKEN: &str = "app_token";
const BOT_TOKEN: &str = "bot_token";
const TOKEN_CHARS: usize = 300;
/// The events kept across a restart: Slack sends one again for a few minutes.
const KEPT_EVENTS: usize = 100;
/// What the page shows of a name the app gave.
const NAME_CHARS: usize = 120;

const NOT_A_SLACK_APP_TOKEN: &str = "That is not a Slack app-level token. Make one under Basic \
     Information, App-Level Tokens, with the connections:write scope; it starts with xapp-.";
const NOT_A_SLACK_BOT_TOKEN: &str = "That is not a Slack bot token. Copy the Bot User OAuth Token \
     from OAuth and Permissions after installing the app; it starts with xoxb-.";
const NOT_A_DISCORD_TOKEN: &str = "That is not a Discord bot token. Copy it from the Bot page of \
     your application in the Discord Developer Portal (Reset Token shows it once).";

/// An app's tokens; Discord has no app token.
#[derive(Debug, Clone, Default)]
pub(in crate::agent::chat_apps) struct Tokens {
    pub app: Secret,
    pub bot: Secret,
}

/// Whose bot the tokens are, as the app said when they were checked.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(in crate::agent::chat_apps) struct Identity {
    /// The bot's own id there, whose messages are not read.
    pub bot_user_id: String,
    pub bot_name: String,
    /// Slack's workspace, in which an id is one member's only.
    pub team_id: String,
    pub workspace: String,
    /// Discord's id of the application, which its commands are of.
    pub application_id: String,
    /// The Discord channel the trader is also answered in; empty is none.
    pub channel_id: String,
}

impl Identity {
    /// What a pairing made with this bot is of
    /// ([`Account::through`](super::super::store::Account::through)).
    pub(in crate::agent::chat_apps) fn through(&self) -> String {
        format!("{}:{}", self.team_id, self.bot_user_id)
    }

    /// The names as they are kept: no longer than a page shows.
    pub(in crate::agent::chat_apps) fn named(mut self) -> Identity {
        for name in [&mut self.bot_name, &mut self.workspace] {
            *name = name.chars().take(NAME_CHARS).collect();
        }
        self
    }
}

/// What is saved of a connection, for the page (the web's `token_state`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kept {
    Set,
    Missing,
    /// Only some of it, after a save that broke off.
    Partial,
    /// Sealed with keys this install has not.
    Unreadable,
}

impl Kept {
    pub(super) fn name(self) -> &'static str {
        match self {
            Kept::Set => "set",
            Kept::Missing => "missing",
            Kept::Partial => "partial",
            Kept::Unreadable => "unreadable",
        }
    }
}

fn fields(app: ChannelName) -> &'static [&'static str] {
    match app {
        ChannelName::Slack => &[APP_TOKEN, BOT_TOKEN],
        _ => &[BOT_TOKEN],
    }
}

fn secret_name(app: ChannelName, field: &str) -> String {
    format!("chat_app:{}:{}", app.name(), field)
}

fn setting(app: ChannelName) -> String {
    format!("chat_app_{}", app.name())
}

fn seen(app: ChannelName) -> String {
    format!("chat_app_{}_seen", app.name())
}

fn is_slack_token(text: &str, kind: &str) -> bool {
    let is_one = |c: char| c.is_ascii_alphanumeric() || c == '-';
    let rest = text.strip_prefix(kind);
    rest.is_some_and(|rest| rest.len() >= 10 && rest.chars().all(is_one))
}

fn is_discord_token(text: &str) -> bool {
    let is_one = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    let parts: Vec<&str> = text.split('.').collect();
    let [id, time, rest] = parts[..] else {
        return false;
    };
    let long = (20..=40).contains(&id.len())
        && (4..=10).contains(&time.len())
        && (20..=60).contains(&rest.len());
    long && parts.iter().all(|part| part.chars().all(is_one))
}

/// Whether `id` is one of Discord's, as its clients copy a channel's.
pub(in crate::agent::chat_apps) fn is_discord_id(id: &str) -> bool {
    (15..=22).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit())
}

/// The tokens the page sent for `app`, or why they cannot be its.
pub(super) fn given(
    app: ChannelName,
    sent: &Map<String, Value>,
) -> std::result::Result<Tokens, String> {
    let fields = fields(app);
    if sent.len() != fields.len() || !fields.iter().all(|f| sent.contains_key(*f)) {
        return Err(format!("Send {}, each as text.", fields.join(" and ")));
    }
    let token = |field: &str, is_one: &dyn Fn(&str) -> bool, hint: &str| {
        let text = sent.get(field).and_then(Value::as_str).map(str::trim);
        let text = text.filter(|t| t.len() <= TOKEN_CHARS && is_one(t));
        text.map(Secret::from).ok_or_else(|| hint.to_string())
    };
    if app == ChannelName::Slack {
        let app_level = |t: &str| is_slack_token(t, "xapp-");
        let bot = |t: &str| is_slack_token(t, "xoxb-");
        return Ok(Tokens {
            app: token(APP_TOKEN, &app_level, NOT_A_SLACK_APP_TOKEN)?,
            bot: token(BOT_TOKEN, &bot, NOT_A_SLACK_BOT_TOKEN)?,
        });
    }
    Ok(Tokens {
        app: Secret::default(),
        bot: token(BOT_TOKEN, &is_discord_token, NOT_A_DISCORD_TOKEN)?,
    })
}

/// Whose bot `app` is connected as; none when nothing readable is saved.
pub(in crate::agent::chat_apps) fn identity(
    conn: &Connection,
    app: ChannelName,
) -> Result<Option<Identity>> {
    let Some(text) = settings::read(conn, &setting(app))? else {
        return Ok(None);
    };
    let read = serde_json::from_str(&text);
    if read.is_err() {
        tracing::warn!("The saved {} connection could not be read", app.label());
    }
    Ok(read.ok())
}

pub(super) fn tokens(
    conn: &Connection,
    security: &SecurityManager,
    app: ChannelName,
) -> Option<Tokens> {
    let token = |field| secrets::get(conn, security, &secret_name(app, field));
    Some(Tokens {
        app: match app {
            ChannelName::Slack => token(APP_TOKEN)?,
            _ => Secret::default(),
        },
        bot: token(BOT_TOKEN)?,
    })
}

pub(super) fn kept(
    conn: &Connection,
    security: &SecurityManager,
    app: ChannelName,
) -> Result<Kept> {
    let names: Vec<String> = fields(app).iter().map(|f| secret_name(app, f)).collect();
    let held = secrets::describe(conn, &names)?.len();
    let named = settings::read(conn, &setting(app))?.is_some();
    Ok(match (held == names.len(), named) {
        (true, true) if tokens(conn, security, app).is_some() => Kept::Set,
        (true, true) => Kept::Unreadable,
        (false, false) if held == 0 => Kept::Missing,
        _ => Kept::Partial,
    })
}

/// Keep `tokens` and whose they are, both or neither; whether the tokens could
/// be sealed. The Discord channel picked before stays with the same bot.
pub(super) fn save(
    conn: &Connection,
    security: &SecurityManager,
    app: ChannelName,
    tokens: &Tokens,
    mut whose: Identity,
) -> Result<bool> {
    let tx = write_transaction(conn)?;
    let before = identity(&tx, app)?;
    if let Some(same) = before.filter(|b| b.through() == whose.through()) {
        whose.channel_id = same.channel_id;
    }
    for field in fields(app) {
        let token = match *field {
            APP_TOKEN => &tokens.app,
            _ => &tokens.bot,
        };
        if secrets::set(&tx, security, &secret_name(app, field), token.expose()).is_err() {
            return Ok(false);
        }
    }
    settings::write(&tx, &setting(app), &serde_json::to_string(&whose)?)?;
    tx.commit()?;
    Ok(true)
}

/// Answer the trader in the Discord channel `id` too, and in none when it is
/// empty; false when Discord is not connected.
pub(super) fn pick_channel(conn: &Connection, id: &str) -> Result<bool> {
    let app = ChannelName::Discord;
    let tx = write_transaction(conn)?;
    let Some(mut whose) = identity(&tx, app)? else {
        return Ok(false);
    };
    whose.channel_id = id.into();
    settings::write(&tx, &setting(app), &serde_json::to_string(&whose)?)?;
    tx.commit()?;
    Ok(true)
}

/// Forget an app's connection, tokens and all, inside the caller's
/// transaction.
pub(super) fn forget(tx: &Connection, app: ChannelName) -> Result<()> {
    for field in fields(app) {
        secrets::delete(tx, &secret_name(app, field))?;
    }
    settings::delete(tx, &setting(app))?;
    settings::delete(tx, &seen(app))?;
    Ok(())
}

/// Whether the event `id` is new, and it is from now on known, also after a
/// restart.
pub(in crate::agent::chat_apps) fn claim_event(
    conn: &Connection,
    app: ChannelName,
    id: &str,
) -> Result<bool> {
    let key = seen(app);
    let tx = write_transaction(conn)?;
    let text = settings::read(&tx, &key)?.unwrap_or_default();
    let mut known: Vec<String> = serde_json::from_str(&text).unwrap_or_default();
    if known.iter().any(|k| k == id) {
        return Ok(false);
    }
    known.push(id.into());
    let first = known.len().saturating_sub(KEPT_EVENTS);
    settings::write(&tx, &key, &serde_json::to_string(&known[first..])?)?;
    tx.commit()?;
    Ok(true)
}

#[cfg(test)]
mod tests;
