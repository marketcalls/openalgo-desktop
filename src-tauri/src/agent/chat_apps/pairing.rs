//! Pairing a chat app, its switches and its end: what the settings page asks
//! (the web's channel routes) and what an account does from the app itself
//! (`services/agent/channels.py`).

use super::store::{self, Account, Pairing, Switches};
use super::{connect, through, whatsapp};
use crate::agent::chat::signed_out;
use crate::agent::check_backs::page::{input, on_rows};
use crate::agent::events;
use crate::agent::reply::Refusal;
use crate::error::Result as Stored;
use crate::messaging::channels::ChannelName;
use crate::messaging::telegram::db as telegram;
use crate::messaging::whatsapp::db as linked;
use crate::session::of_the_app;
use crate::state::AppState;
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use std::sync::Arc;

type Reply<T> = Result<T, Refusal>;

const UNKNOWN: &str = "Unknown chat app";
const NOT_PAIRED: &str = "That chat app is not paired";
pub(super) const UNREADABLE: &str = "Could not read the chat apps";
const NOT_CHANGED: &str = "Could not change the chat app";
const NOT_UNPAIRED: &str = "Could not unpair the chat app";
const NO_CODE: &str = "Could not make a code. Try again.";
const SEND_ONE: &str = "Send trading or enabled, true or false";
const NEEDS_A_CODE: &str = "That chat app pairs with a code";
const LINK_FIRST: &str = "Link WhatsApp on the WhatsApp page first.";
const LINKED_BY_ANOTHER: &str = "WhatsApp is linked to OpenAlgo by another user.";
const NOT_TURNED_ON: &str = "Could not turn on WhatsApp";
/// To a code sent to a bot whose token was replaced, which still runs.
const ANOTHER_BOT: &str = "OpenAlgo uses another bot now. Stop and start the bot in OpenAlgo, \
     then send the code to that one.";
const NOT_STORED: &str = "OpenAlgo could not save the pairing. Try again in a moment.";

/// The bot of an app, which a code is sent to.
struct AppBot {
    running: bool,
    name: Option<String>,
}

impl AppBot {
    fn of(ctx: &AppState, conn: &Connection, app: ChannelName) -> Stored<AppBot> {
        Ok(match app {
            ChannelName::Telegram => {
                let config = telegram::get_bot_config(conn, &ctx.security)?;
                AppBot {
                    running: config.token.is_some() && config.is_active,
                    name: config.bot_username.filter(|name| !name.is_empty()),
                }
            }
            // It has none: the trader writes to themselves there.
            ChannelName::WhatsApp => AppBot {
                running: false,
                name: None,
            },
            ChannelName::Slack | ChannelName::Discord => {
                let live = ctx.agent.chat_apps().connections().live(app);
                AppBot {
                    running: live.is_some(),
                    name: live.map(|live| live.whose.bot_name.clone()),
                }
            }
        })
    }

    fn to_json(&self) -> Value {
        json!({"running": self.running, "bot_username": self.name})
    }
}

/// The linked WhatsApp device: whether there is one, whether `user` linked it,
/// and whether it is connected (the web's `_whatsapp_device`).
fn device_json(device: &linked::WaConfig, user: &str) -> Value {
    json!({
        "linked": device.is_paired,
        "yours": whatsapp::linked_to(device, user).is_some(),
        "running": device.is_active,
    })
}

/// What to do first where an app has no bot running.
fn no_bot(app: ChannelName) -> Refusal {
    let why = match app {
        ChannelName::Telegram => {
            "Start OpenAlgo's Telegram bot on the Telegram page first: the code is sent to it."
                .to_string()
        }
        _ => format!(
            "Connect {} above first: the code is sent to its bot.",
            app.label()
        ),
    };
    Refusal::new(409, why, Some(json!({"kind": "config"})))
}

fn known(app: &str) -> Reply<ChannelName> {
    ChannelName::parse(app).ok_or_else(|| Refusal::new(404, UNKNOWN, None))
}

/// `GET /agent/api/channels`: the trader's pairings, and whether each app's
/// bot runs.
pub async fn list(app: &Arc<AppState>, user: &str) -> Reply<Value> {
    let user = user.to_string();
    let data = on_rows(app, UNREADABLE, move |ctx, conn| {
        let device = linked::get_config(conn)?;
        // One whose bot or phone was replaced reaches nothing any more.
        let mut paired = Vec::new();
        for pairing in store::of_user(conn, &user)? {
            paired.extend(here(ctx, conn, &pairing.account)?);
        }
        Ok(Ok(json!({
            "channels": paired.iter().map(Pairing::to_json).collect::<Vec<_>>(),
            "telegram": AppBot::of(ctx, conn, ChannelName::Telegram)?.to_json(),
            "whatsapp": device_json(&device, &user),
            "slack": connect::standing(ctx, conn, ChannelName::Slack)?,
            "discord": connect::standing(ctx, conn, ChannelName::Discord)?,
        })))
    });
    Ok(json!({"status": "success", "data": data.await?}))
}

/// `POST /agent/api/channels/{app}/code`: a one-time code that pairs the
/// trader's account there.
pub async fn make_code(app: &Arc<AppState>, user: &str, named: &str) -> Reply<Value> {
    let kind = known(named)?;
    let bot = on_rows(app, NO_CODE, move |ctx, conn| {
        Ok(Ok(AppBot::of(ctx, conn, kind)?))
    });
    let bot = bot.await?;
    if !bot.running {
        return Err(no_bot(kind));
    }
    let (session, _) = of_the_app(app).ok_or_else(signed_out)?;
    let codes = app.agent.chat_apps().codes();
    let code = codes.make(user, &session, kind, app.now());
    Ok(json!({
        "status": "success",
        "data": {
            "code": code.text,
            "expires_at": code.expires_at.to_rfc3339(),
            "bot_username": bot.name,
        },
    }))
}

/// `POST /agent/api/channels/{app}`: turn on WhatsApp for the trader who linked
/// it to OpenAlgo; it needs no code.
pub async fn turn_on(app: &Arc<AppState>, user: &str, named: &str) -> Reply<Value> {
    if known(named)? != ChannelName::WhatsApp {
        return Err(Refusal::new(404, NEEDS_A_CODE, None));
    }
    let (user, now) = (user.to_string(), app.now());
    let made = on_rows(app, NOT_TURNED_ON, move |_, conn| {
        let device = linked::get_config(conn)?;
        let Some(account) = whatsapp::linked_to(&device, &user) else {
            let why = match device.is_paired {
                true => LINKED_BY_ANOTHER,
                false => LINK_FIRST,
            };
            return Ok(Err(Refusal::new(409, why, Some(json!({"kind": "config"})))));
        };
        Ok(Ok(store::pair(conn, &user, &account, now)?))
    });
    let made = made.await?;
    events::channels_changed(app);
    Ok(json!({"status": "success", "data": made.to_json()}))
}

/// `PATCH /agent/api/channels/{app}` `{trading, enabled}`: whether orders can
/// be approved there, and whether it is answered at all.
pub async fn change(
    app: &Arc<AppState>,
    user: &str,
    named: &str,
    body: &Map<String, Value>,
) -> Reply<Value> {
    let kind = known(named)?;
    let asked = |field: &str| match body.get(field) {
        None => Ok(None),
        Some(Value::Bool(on)) => Ok(Some(*on)),
        Some(_) => Err(input(format!("{} must be true or false", field))),
    };
    let to = Switches {
        trading: asked("trading")?,
        enabled: asked("enabled")?,
    };
    if to == Switches::default() {
        return Err(input(SEND_ONE));
    }
    let user = user.to_string();
    let changed = on_rows(app, NOT_CHANGED, move |_, conn| {
        Ok(Ok(store::switch(conn, &user, kind, to)?))
    });
    if !changed.await? {
        return Err(Refusal::new(404, NOT_PAIRED, None));
    }
    events::channels_changed(app);
    let mut answer = json!({"status": "success"});
    for (field, on) in [("trading", to.trading), ("enabled", to.enabled)] {
        if let Some(on) = on {
            answer[field] = json!(on);
        }
    }
    Ok(answer)
}

/// `DELETE /agent/api/channels/{app}`.
pub async fn unpair(app: &Arc<AppState>, user: &str, named: &str) -> Reply<Value> {
    let kind = known(named)?;
    let user = user.to_string();
    let ended = on_rows(app, NOT_UNPAIRED, move |_, conn| {
        Ok(Ok(store::unpair(conn, &user, kind)?))
    });
    if !ended.await? {
        return Err(Refusal::new(404, NOT_PAIRED, None));
    }
    events::channels_changed(app);
    Ok(json!({"status": "success"}))
}

/// The pairing of an account that wrote or pressed something, if it has one,
/// by the bot or the phone that is in use now.
///
/// SECURITY: this is who may reach a bot. Every message, every press, the
/// claim of an approval and every part of an answer asks it again.
pub(crate) fn here(
    ctx: &AppState,
    conn: &Connection,
    account: &Account,
) -> Stored<Option<Pairing>> {
    match through::is_in_use(ctx, conn, account)? {
        true => store::of_account(conn, account),
        false => Ok(None),
    }
}

/// As [`here`]. One that cannot be read is an error, never nobody's.
pub(crate) async fn of(app: &Arc<AppState>, account: &Account) -> Stored<Option<Pairing>> {
    let account = account.clone();
    app.blocking(move |c| here(c, &*c.sqlite.conn()?, &account))
        .await
}

/// Pair the account that sent a code from its private chat: whose it is now,
/// or what it is told.
pub(crate) async fn pair(
    app: &Arc<AppState>,
    account: Account,
    typed: &str,
) -> Result<String, &'static str> {
    let (kind, sender) = (account.app, account.clone());
    let in_use = app.blocking(move |c| through::is_in_use(c, &*c.sqlite.conn()?, &sender));
    match in_use.await {
        Ok(true) => {}
        Ok(false) => return Err(ANOTHER_BOT),
        Err(e) => {
            tracing::error!("A code could not be taken: {}", e);
            return Err(NOT_STORED);
        }
    }
    let session = of_the_app(app).map(|(session, _)| session);
    let codes = app.agent.chat_apps().codes();
    let now = app.now();
    let user = codes.take(account.app, &account.id, typed, session.as_deref(), now)?;
    let owner = user.clone();
    let stored = app.blocking(move |c| store::pair(&*c.sqlite.conn()?, &owner, &account, now));
    if let Err(e) = stored.await {
        tracing::error!("The {} pairing was not stored: {}", kind.label(), e);
        return Err(NOT_STORED);
    }
    events::channels_changed(app);
    Ok(user)
}

/// End the pairing of the account that asked; whether it had one.
pub(crate) async fn unpair_account(app: &Arc<AppState>, account: Account) -> Stored<bool> {
    let ended = app
        .blocking(move |c| store::unpair_account(&*c.sqlite.conn()?, &account))
        .await?;
    if ended {
        events::channels_changed(app);
    }
    Ok(ended)
}
