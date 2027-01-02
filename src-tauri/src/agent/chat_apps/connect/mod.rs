//! Slack and Discord, connected from Agent settings, Chat apps (the web's
//! `services/agent/chat_app_service.py` and `blueprints/agent_chat_apps.py`).
//! Each has a bot of the trader's own, over a websocket OpenAlgo opens to the
//! app, so no address of this computer is given to anybody.
//!
//! - `saved`: the tokens, sealed, and whose bot they are.
//! - `connection`: the one task that keeps an app's connection open; `line`:
//!   its socket.
//! - `arriving`: what the paired account typed, which both apps read alike.
//!
//! The webhooks of the alert channels ([`crate::messaging::channels`]) are
//! something else: they only send.
//!
//! - **Connecting checks the tokens with the app first**, and keeps them only
//!   when it takes them. Changes to one app's connection run one at a time, and
//!   a Disconnect wins over a Connect that is still checking.
//! - **They run while somebody is signed in to OpenAlgo**: opened at a sign-in
//!   ([`start_saved`]), closed and waited for at a sign-out, a fresh start, an
//!   account reset and the quit ([`Connections::close_all`]).
//! - **Disconnect ends everything**: the connection, then the tokens and the
//!   trader's pairing there, in one transaction.

pub(super) mod arriving;
mod connection;
pub(super) mod line;
pub(super) mod saved;

pub(super) use connection::{Live, Session};

use super::{discord, slack, store};
use crate::agent::check_backs::page::on_rows;
use crate::agent::events;
use crate::agent::reply::Refusal;
use crate::error::Result as Stored;
use crate::messaging::channels::ChannelName;
use crate::messaging::ReplyLimiter;
use crate::state::AppState;
use connection::Connection;
use parking_lot::{Mutex, RwLock};
use rusqlite::Connection as Rows;
use saved::{Identity, Kept, Tokens};
use serde_json::{json, Map, Value};
use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{oneshot, Semaphore};

type Reply<T> = Result<T, Refusal>;

/// The two apps connected here.
const APPS: [ChannelName; 2] = [ChannelName::Slack, ChannelName::Discord];

/// Pressed buttons and commands of the apps' own that are taken at once.
const PLACES: usize = 16;

const UNKNOWN: &str = "Unknown chat app";
const TOKENS_REQUIRED: &str = "Send tokens: an object of the app's tokens, each as text.";
const CHANNEL_REQUIRED: &str = "Send channel_id: the channel's id as text, or null for none.";
const CHANNEL_SHAPE: &str = "That is not a Discord channel id. Turn on Developer Mode in Discord, \
     right-click the channel and choose Copy Channel ID.";
const ONLY_DISCORD: &str =
    "Only Discord answers in a channel; Slack answers in its direct message.";
const NOT_SAVED: &str = "OpenAlgo could not save the tokens. Try again in a moment.";
const DISCONNECTED_MEANWHILE: &str = "It was disconnected while the tokens were being checked, so \
     they were not saved. Connect again to use them.";
const REPLACED: &str =
    "Another change to this connection took its place. Refresh the page to see it.";
const NOT_CONNECTED: &str = "Connect it first, then pick the channel.";
const NO_TOKENS: &str = "Connect it first: no tokens are saved.";
const UNREADABLE: &str = "The saved tokens cannot be read on this install. Disconnect, then \
     connect with them again.";
const NOT_DISCONNECTED: &str = "OpenAlgo could not remove everything. Try Disconnect again.";

/// A scheme, and the hosts that are an app's own, with whatever is below them.
pub(crate) type Own = (&'static str, &'static [&'static str]);

/// Whether an address an app gave is one of its own.
pub(super) fn is_own(address: &str, (scheme, hosts): Own) -> bool {
    let Ok(url) = url::Url::parse(address) else {
        return false;
    };
    let Some(host) = url.host_str() else {
        return false;
    };
    let is_of = |of: &str| host == of || host.strip_suffix(of).is_some_and(|h| h.ends_with('.'));
    url.scheme() == scheme && hosts.iter().any(|of| is_of(of))
}

/// Where the two apps are, and how soon a connection that dropped is opened
/// again. Fixed; only a test has others.
#[derive(Debug, Clone)]
pub(crate) struct Outside {
    pub slack_api: String,
    /// What the address a Slack command is answered at begins with.
    pub slack_replies: String,
    /// Where the socket Slack gives is, and where it takes a file.
    pub slack_socket: Own,
    pub slack_files: Own,
    pub discord_api: String,
    pub discord_gateway: String,
    pub first_wait: Duration,
}

impl Default for Outside {
    fn default() -> Self {
        Outside {
            slack_api: "https://slack.com/api".into(),
            slack_replies: "https://hooks.slack.com/".into(),
            slack_socket: ("wss", &["slack.com", "slack-msgs.com"]),
            slack_files: ("https", &["slack.com"]),
            discord_api: "https://discord.com/api/v10".into(),
            discord_gateway: "wss://gateway.discord.gg/?v=10&encoding=json".into(),
            first_wait: Duration::from_secs(2),
        }
    }
}

/// One app, as it is changed and as it runs.
#[derive(Default)]
struct App {
    /// Held by whoever changes it: one at a time.
    changing: tokio::sync::Mutex<()>,
    /// How often it was disconnected, which a Connect that began before one
    /// tells it by.
    disconnects: AtomicU64,
    connection: Connection,
}

/// The connections of both apps, owned by the Agent.
pub(crate) struct Connections {
    slack: App,
    discord: App,
    outside: RwLock<Outside>,
    places: Arc<Semaphore>,
    /// How often accounts that are not paired are told what became of a code.
    strangers: ReplyLimiter,
    /// The Discord application whose commands were registered since the start.
    registered: Mutex<Option<String>>,
}

impl Default for Connections {
    fn default() -> Self {
        Connections {
            slack: App::default(),
            discord: App::default(),
            outside: RwLock::default(),
            places: Arc::new(Semaphore::new(PLACES)),
            strangers: ReplyLimiter::default(),
            registered: Mutex::default(),
        }
    }
}

impl Connections {
    fn of(&self, app: ChannelName) -> &App {
        match app {
            ChannelName::Slack => &self.slack,
            _ => &self.discord,
        }
    }

    /// What `app`'s connection was started with; none while it is off.
    ///
    /// SECURITY: every message goes out with the token of the connection that
    /// runs, so nothing is sent for one that was closed or replaced.
    pub(super) fn live(&self, app: ChannelName) -> Option<Arc<Live>> {
        self.of(app).connection.live()
    }

    pub(super) fn outside(&self) -> Outside {
        self.outside.read().clone()
    }

    #[cfg(test)]
    pub(crate) fn set_outside(&self, outside: Outside) {
        *self.outside.write() = outside;
    }

    fn places(&self) -> Arc<Semaphore> {
        self.places.clone()
    }

    pub(super) fn strangers(&self) -> &ReplyLimiter {
        &self.strangers
    }

    /// Whether the commands of a Discord application are still to be
    /// registered; `done` notes that they are.
    pub(super) fn to_register(&self, application: &str) -> bool {
        self.registered.lock().as_deref() != Some(application)
    }

    pub(super) fn done(&self, application: String) {
        *self.registered.lock() = Some(application);
    }

    /// Close both and wait until they are over: nobody is signed in any more,
    /// or OpenAlgo quits. Their tokens stay, for the next sign-in.
    pub(crate) async fn close_all(&self) {
        tokio::join!(
            self.slack.connection.close(),
            self.discord.connection.close(),
        );
    }
}

fn known(app: &str) -> Reply<ChannelName> {
    let app = ChannelName::parse(app).filter(|app| APPS.contains(app));
    app.ok_or_else(|| Refusal::new(404, UNKNOWN, None))
}

fn refuse(why: &str) -> Refusal {
    Refusal::new(409, why, None)
}

/// Do all of `work`, also when the page that asked for it goes away: half of a
/// change is none of those the page can show.
async fn to_its_end<T: Send + 'static>(
    app: &Arc<AppState>,
    work: impl Future<Output = Reply<T>> + Send + 'static,
) -> Reply<T> {
    let (tell, told) = oneshot::channel();
    app.spawn(async move {
        let _ = tell.send(work.await);
    });
    told.await.unwrap_or_else(|_| Err(refuse(REPLACED)))
}

/// How an app stands, for the settings page (the web's `status`): never a
/// token.
pub(super) fn standing(ctx: &AppState, conn: &Rows, app: ChannelName) -> Stored<Value> {
    let whose = saved::identity(conn, app)?.unwrap_or_default();
    let now = ctx
        .agent
        .chat_apps()
        .connections()
        .of(app)
        .connection
        .standing();
    let named = |name: String| Some(name).filter(|name| !name.is_empty());
    Ok(json!({
        "tokens": saved::kept(conn, &ctx.security, app)?.name(),
        "bot_name": named(whose.bot_name),
        "workspace": named(whose.workspace),
        "channel_id": named(whose.channel_id),
        "running": now.running,
        "connected": now.connected,
        "problem": now.problem,
    }))
}

async fn status(app: &Arc<AppState>, kind: ChannelName) -> Reply<Value> {
    let data = on_rows(app, super::pairing::UNREADABLE, move |ctx, conn| {
        Ok(Ok(standing(ctx, conn, kind)?))
    });
    Ok(json!({"status": "success", "data": data.await?}))
}

/// `PUT /agent/api/chat-apps/{app}` `{tokens}`: check the tokens with the app,
/// keep them and connect.
pub async fn connect(app: &Arc<AppState>, named: &str, body: &Map<String, Value>) -> Reply<Value> {
    let kind = known(named)?;
    let sent = body.get("tokens").and_then(Value::as_object);
    let sent = sent.ok_or_else(|| Refusal::bad_request(TOKENS_REQUIRED))?;
    let tokens = saved::given(kind, sent).map_err(Refusal::bad_request)?;
    let me = app.clone();
    to_its_end(app, async move {
        connect_with(&me, kind, tokens).await?;
        status(&me, kind).await
    })
    .await
}

async fn connect_with(app: &Arc<AppState>, kind: ChannelName, tokens: Tokens) -> Reply<()> {
    let one = app.agent.chat_apps().connections().of(kind);
    let before = one.disconnects.load(Ordering::SeqCst);
    let whose = match kind {
        ChannelName::Slack => slack::api::whose(app, &tokens).await,
        _ => discord::api::whose(app, &tokens).await,
    };
    let whose = whose.map_err(refuse)?;
    let _changing = one.changing.lock().await;
    if one.disconnects.load(Ordering::SeqCst) != before {
        return Err(refuse(DISCONNECTED_MEANWHILE));
    }
    let saved = app.blocking(move |ctx| {
        let conn = ctx.sqlite.conn()?;
        saved::save(&conn, &ctx.security, kind, &tokens, whose.named())
    });
    match saved.await {
        Ok(true) => open_saved(app, kind).await,
        Ok(false) => Err(refuse(NOT_SAVED)),
        Err(e) => {
            tracing::error!("The {} tokens could not be saved: {}", kind.label(), e);
            Err(refuse(NOT_SAVED))
        }
    }
}

/// Open the connection that is saved, in place of the one that runs. Called by
/// whoever changes the app.
async fn open_saved(app: &Arc<AppState>, kind: ChannelName) -> Reply<()> {
    let found = on_rows(app, UNREADABLE, move |ctx, conn| {
        let kept = saved::kept(conn, &ctx.security, kind)?;
        if kept == Kept::Unreadable {
            return Ok(Err(refuse(UNREADABLE)));
        }
        let tokens = saved::tokens(conn, &ctx.security, kind);
        let whose: Option<Identity> = saved::identity(conn, kind)?;
        let Some((tokens, whose)) = tokens.zip(whose) else {
            return Ok(Err(refuse(NO_TOKENS)));
        };
        Ok(Ok(Live {
            app: kind,
            tokens,
            whose,
        }))
    });
    let live = found.await?;
    let connections = app.agent.chat_apps().connections();
    let connection = &connections.of(kind).connection;
    if !connection.start(app, connections.outside(), live).await {
        return Err(refuse(REPLACED));
    }
    tracing::info!("The {} chat app is connecting", kind.label());
    events::channels_changed(app);
    Ok(())
}

/// `PATCH /agent/api/chat-apps/{app}` `{channel_id}`: the Discord channel the
/// trader is also answered in, or none. What OpenAlgo asks Discord to send it
/// depends on it, so it connects again.
pub async fn pick_channel(
    app: &Arc<AppState>,
    named: &str,
    body: &Map<String, Value>,
) -> Reply<Value> {
    let kind = known(named)?;
    if kind != ChannelName::Discord {
        return Err(Refusal::bad_request(ONLY_DISCORD));
    }
    let id = match body.get("channel_id") {
        Some(Value::Null) => String::new(),
        Some(Value::String(id)) => id.trim().to_string(),
        _ => return Err(Refusal::bad_request(CHANNEL_REQUIRED)),
    };
    if !id.is_empty() && !saved::is_discord_id(&id) {
        return Err(Refusal::bad_request(CHANNEL_SHAPE));
    }
    let me = app.clone();
    to_its_end(app, async move {
        let one = me.agent.chat_apps().connections().of(kind);
        let _changing = one.changing.lock().await;
        let picked = on_rows(&me, NOT_SAVED, move |_, conn| {
            Ok(Ok(saved::pick_channel(conn, &id)?))
        });
        if !picked.await? {
            return Err(refuse(NOT_CONNECTED));
        }
        open_saved(&me, kind).await?;
        status(&me, kind).await
    })
    .await
}

/// `DELETE /agent/api/chat-apps/{app}`: close the connection, forget its tokens
/// and end the trader's pairing there.
pub async fn disconnect(app: &Arc<AppState>, user: &str, named: &str) -> Reply<Value> {
    let kind = known(named)?;
    let (me, user) = (app.clone(), user.to_string());
    to_its_end(app, async move {
        let one = me.agent.chat_apps().connections().of(kind);
        one.disconnects.fetch_add(1, Ordering::SeqCst);
        let _changing = one.changing.lock().await;
        one.connection.close().await;
        let forgotten = on_rows(&me, NOT_DISCONNECTED, move |_, conn| {
            let tx = crate::db::sqlite::write_transaction(conn)?;
            saved::forget(&tx, kind)?;
            store::unpair(&tx, &user, kind)?;
            tx.commit()?;
            Ok(Ok(()))
        });
        forgotten.await?;
        tracing::info!("The {} chat app was disconnected", kind.label());
        events::channels_changed(&me);
        status(&me, kind).await
    })
    .await
}

/// Open what is saved, at a sign-in; one that runs is left alone.
pub(crate) async fn start_saved(app: &Arc<AppState>) {
    for kind in APPS {
        let connections = app.agent.chat_apps().connections();
        let one = connections.of(kind);
        let _changing = one.changing.lock().await;
        if one.connection.standing().running {
            continue;
        }
        let saved = app.blocking(move |ctx| saved::identity(&*ctx.sqlite.conn()?, kind));
        if !matches!(saved.await, Ok(Some(_))) {
            continue;
        }
        if let Err(refused) = open_saved(app, kind).await {
            let why = refused.message();
            tracing::warn!("The {} chat app did not start: {}", kind.label(), why);
        }
    }
}

/// A fresh start or an account reset: whose bots they were goes with the tokens
/// ([`crate::agent::models::secrets::wipe`]), in its transaction.
pub(crate) fn forget_all(tx: &Rows) -> Stored<()> {
    APPS.into_iter().try_for_each(|app| saved::forget(tx, app))
}

#[cfg(test)]
mod tests;
