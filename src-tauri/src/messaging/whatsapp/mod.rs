//! WhatsApp (web `services/whatsapp_bot_service.py` and
//! `services/whatsapp_alert_service.py`) on whatsapp-rust directly.
//!
//! Pairing: one owned task builds a client on a fresh in-memory session
//! store, streams `whatsapp_qr` / `whatsapp_pair_code` to the page, and once
//! WhatsApp confirms the login it closes the client, seals the session
//! snapshot into `whatsapp_config.session_blob`, emits `whatsapp_paired` and
//! `whatsapp_pair_status`, and starts the bot, as the web does.
//!
//! Bot: one owned task per start restores the session from the sealed blob
//! and keeps a client connected. whatsapp-rust reconnects dropped sockets by
//! itself; when its run loop ends without a logout the task rebuilds the
//! client with a capped backoff. The live session is saved back a minute
//! after each login, every five minutes when it changed, and at stop. A
//! logout by WhatsApp clears the stored session (unless a newer pairing
//! replaced it) and every surface then says to pair again. Slash commands
//! from the paired owner, and what they write to their Agent bots in the chat
//! with themselves (`incoming`), run on a worker task owned by the same run.
//!
//! SECURITY: a run is of the linking it was started from (`db::Linking`: who
//! linked the phone and when). Linked again, a phone is another account's: the
//! earlier run is ended and waited for before a pairing begins, when a bot is
//! started for the new linking and when the device is unlinked, and what such a
//! run still hands on is not done.
//!
//! Both tasks are `tasks`; this module keeps the service that owns them.
//! Messages about a scalping stop wait for the connection in `stop_notices`.

pub mod commands;
pub mod db;
pub mod http;
mod incoming;
#[cfg(test)]
mod linking_tests;
pub mod page;
mod sent;
mod stop_notices;
pub mod store;
mod tasks;
#[cfg(test)]
pub(crate) mod testkit;

use crate::events::OrderMeta;
use crate::messaging::alerts;
use crate::messaging::channels::bots::render_whatsapp;
use crate::messaging::channels::formatting::{build_message, AlertMessage};
use crate::messaging::channels::notice;
use crate::messaging::format::redact_phone;
use crate::state::AppState;
use db::Linking;
use incoming::Incoming;
use parking_lot::RwLock;
use serde::Serialize;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use stop_notices::Connection;
use store::SnapshotStore;
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use whatsapp_rust::bot::Bot;
use whatsapp_rust::pair_code::PairCodeOptions;
use whatsapp_rust::prelude::{Event, EventKind};
use whatsapp_rust::transport::TokioWebSocketTransportFactory;
use whatsapp_rust::{Client, Jid, TokioRuntime};

use tasks::{bot_task, pair_task};

pub const CONNECTING_MESSAGE: &str =
    "WhatsApp is still connecting. Check the status in a few seconds.";
pub const SEND_ABANDONED_ERROR: &str = "WhatsApp disconnected before this message was sent.";
pub const LOGGED_OUT_MESSAGE: &str = "WhatsApp logged this device out, so alerts cannot be sent. Pair it again from the /whatsapp page in OpenAlgo.";
pub const NOT_PAIRED_MESSAGE: &str = "Device not paired. Pair from /whatsapp first.";
pub const PAIR_TIMEOUT_MESSAGE: &str = "Pairing timed out — please try again";
/// Most recipients one send reaches (web `MAX_RECIPIENTS`).
pub const MAX_RECIPIENTS: usize = 5;
const SEND_TIMEOUT: Duration = Duration::from_secs(30);
const STOP_JOIN: Duration = Duration::from_secs(10);
const START_WAIT: Duration = Duration::from_secs(15);

/// Connection settings, adjustable by tests (which point the socket at a
/// local closed port and block HTTP so nothing reaches WhatsApp).
#[derive(Debug, Clone)]
pub struct ConnSettings {
    pub ws_url: Option<String>,
    pub http_blocked: bool,
    pub version: Option<(u32, u32, u32)>,
    pub pair_timeout: Duration,
    pub reconnect_base: Duration,
    pub reconnect_max: Duration,
    pub first_save: Duration,
    pub save_interval: Duration,
}

impl Default for ConnSettings {
    fn default() -> Self {
        Self {
            ws_url: None,
            http_blocked: false,
            version: None,
            pair_timeout: Duration::from_secs(300),
            reconnect_base: Duration::from_secs(2),
            reconnect_max: Duration::from_secs(60),
            first_save: Duration::from_secs(60),
            save_interval: Duration::from_secs(300),
        }
    }
}

/// The pairing state the page polls (`/whatsapp/pair/status`).
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct PairState {
    pub status: String,
    pub qr_data_url: Option<String>,
    pub pair_code: Option<String>,
    pub error: Option<String>,
    pub started_at: Option<String>,
    pub paired_at: Option<String>,
}

impl Default for PairState {
    fn default() -> Self {
        Self {
            status: "idle".into(),
            qr_data_url: None,
            pair_code: None,
            error: None,
            started_at: None,
            paired_at: None,
        }
    }
}

impl PairState {
    pub fn to_json(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

/// What the pairing task learns.
#[derive(Debug, Clone)]
pub enum PairEvent {
    Qr(String),
    Code(String),
    Paired {
        own_jid: Option<String>,
        own_phone: Option<String>,
    },
    Failed(String),
}

fn iso_now() -> String {
    chrono::Utc::now()
        .naive_utc()
        .format("%Y-%m-%dT%H:%M:%S%.6f")
        .to_string()
}

/// The pairing state machine: apply an event, return the Socket.IO events
/// to emit (names and payloads as the web's).
pub fn apply_pair_event(state: &mut PairState, ev: PairEvent) -> Vec<(&'static str, Value)> {
    match ev {
        PairEvent::Qr(code) => {
            let url = match crate::security::totp::qr_png_base64(&code) {
                Ok(b) => Some(format!("data:image/png;base64,{}", b)),
                Err(e) => {
                    tracing::error!("Could not draw the WhatsApp QR code: {}", e);
                    None
                }
            };
            state.status = "awaiting_scan".into();
            state.qr_data_url = url.clone();
            vec![("whatsapp_qr", json!({"data_url": url}))]
        }
        PairEvent::Code(code) => {
            state.status = "awaiting_scan".into();
            state.pair_code = Some(code.clone());
            vec![("whatsapp_pair_code", json!({"code": code}))]
        }
        PairEvent::Paired { own_jid, own_phone } => {
            state.status = "paired".into();
            state.paired_at = Some(iso_now());
            vec![
                (
                    "whatsapp_paired",
                    json!({"own_phone": own_phone, "own_jid": own_jid}),
                ),
                ("whatsapp_pair_status", state.to_json()),
            ]
        }
        PairEvent::Failed(err) => {
            state.status = "failed".into();
            state.error = Some(err);
            vec![("whatsapp_pair_status", state.to_json())]
        }
    }
}

/// What a client's event handler forwards to its owning task.
#[derive(Debug)]
enum Raw {
    Qr(String),
    Code(String),
    Connected,
    LoggedOut,
    Message(Incoming),
}

/// What a sender of a slash command is told when it is not the owner.
pub const OWNER_ONLY: &str =
    "This WhatsApp bot answers only the OpenAlgo account it is paired with.";

/// The decision of the command gate.
#[derive(Debug, PartialEq, Eq)]
pub enum WaGate {
    Allow,
    /// Reply with this text in that chat and do nothing else.
    Deny(&'static str),
    /// Say nothing.
    Ignore,
}

fn same_user(a: &str, b: &str) -> bool {
    let user = |j: &str| {
        j.split('@')
            .next()
            .unwrap_or("")
            .split(':')
            .next()
            .unwrap_or("")
            .to_string()
    };
    let (ua, ub) = (user(a), user(b));
    !ua.is_empty() && ua == ub && a.rsplit('@').next() == b.rsplit('@').next()
}

/// The one gate every slash command passes (the web lets only the paired
/// owner's own messages drive the bot). Group, broadcast and channel chats
/// are ignored. The owner is answered only in their own "Message yourself"
/// chat (`own` holds the device's phone and LID JIDs), so account data never
/// lands in a chat with someone else. Anyone else gets one refusal line.
pub fn command_gate(is_from_me: bool, is_group: bool, chat: &str, own: &[String]) -> WaGate {
    if is_group
        || chat.ends_with("@g.us")
        || chat.ends_with("@broadcast")
        || chat.ends_with("@newsletter")
    {
        return WaGate::Ignore;
    }
    if !is_from_me {
        return WaGate::Deny(OWNER_ONLY);
    }
    if own.iter().any(|o| same_user(o, chat)) {
        WaGate::Allow
    } else {
        WaGate::Ignore
    }
}

/// What happens to one incoming slash command.
#[derive(Debug, PartialEq, Eq)]
pub enum WaRoute {
    /// Run it (the owner, within the reply caps).
    Dispatch,
    /// Send this one line back to the chat.
    Reply(&'static str),
    /// Say nothing.
    Drop,
}

/// The gate plus the reply caps: a stranger gets the refusal at most once
/// an hour, the owner at most `MEMBER_PER_MINUTE` replies a minute, the bot
/// at most `GLOBAL_PER_MINUTE` in all; groups and broadcasts never.
pub fn route_command(
    is_from_me: bool,
    is_group: bool,
    chat: &str,
    own: &[String],
    replies: &crate::messaging::ReplyLimiter,
    now: chrono::DateTime<chrono::Utc>,
) -> WaRoute {
    use crate::messaging::ReplyClass;
    match command_gate(is_from_me, is_group, chat, own) {
        WaGate::Ignore => WaRoute::Drop,
        WaGate::Deny(m) => {
            if replies.allow(&format!("wa:{}", chat), ReplyClass::Stranger, now) {
                WaRoute::Reply(m)
            } else {
                WaRoute::Drop
            }
        }
        WaGate::Allow => {
            if replies.allow("wa:owner", ReplyClass::Member, now) {
                WaRoute::Dispatch
            } else {
                WaRoute::Drop
            }
        }
    }
}

/// Web `normalize_phone`: digits only, 7 to 15 of them; floats and booleans
/// are refused.
pub fn normalize_phone(raw: &Value) -> String {
    let text = match raw {
        Value::String(s) => s.clone(),
        Value::Number(n) if n.is_i64() || n.is_u64() => n.to_string(),
        _ => return String::new(),
    };
    let digits: String = text.chars().filter(|c| c.is_ascii_digit()).collect();
    if (7..=15).contains(&digits.len()) {
        digits
    } else {
        String::new()
    }
}

pub fn phone_to_jid(digits: &str) -> String {
    format!("{}@s.whatsapp.net", digits)
}

pub fn jid_to_phone(jid: &str) -> String {
    if !jid.contains("@s.whatsapp.net") {
        return String::new();
    }
    jid.split('@').next().unwrap_or("").to_string()
}

/// Per-recipient result of a send (web `send_sync` report).
#[derive(Debug, Clone, Default, Serialize)]
pub struct Report {
    pub sent: Vec<String>,
    pub failed: Vec<Value>,
    pub skipped: usize,
}

impl Report {
    fn failed_all(error: &str) -> Self {
        Self {
            sent: vec![],
            failed: vec![json!({"to": "<bot>", "error": error})],
            skipped: 0,
        }
    }
}

struct Run {
    cancel: CancellationToken,
    join: JoinHandle<()>,
    /// What a bot's run was started from; none for a pairing.
    linking: Option<Linking>,
}

impl Run {
    fn alive(&self) -> bool {
        !self.join.is_finished()
    }
    async fn end(self) {
        self.cancel.cancel();
        let mut join = self.join;
        if tokio::time::timeout(STOP_JOIN, &mut join).await.is_err() {
            tracing::warn!("WhatsApp did not stop in time; ending it");
            join.abort();
            let _ = join.await;
        }
    }
}

/// The client of a run, and the linking that run was started from.
#[derive(Clone)]
struct Up {
    client: Arc<Client>,
    linking: Linking,
}

#[derive(Default)]
struct Tasks {
    pair: Option<Run>,
    bot: Option<Run>,
}

pub struct WhatsAppService {
    tasks: tokio::sync::Mutex<Tasks>,
    pair: parking_lot::Mutex<PairState>,
    running: AtomicBool,
    logged_out: AtomicBool,
    /// A logout's check and notice, and a new pairing's or an unlink's
    /// reset, one at a time (web `_logout_lock`), so the later of the two
    /// has the last word. Held only around database calls, never across an
    /// `.await`.
    logout_gate: parking_lot::Mutex<()>,
    client: RwLock<Option<Up>>,
    settings: RwLock<ConnSettings>,
    /// Clients built so far (pairing and bot), for tests.
    builds: AtomicU64,
    stop_notices: stop_notices::StopNotices,
    sent: sent::SentTexts,
    /// The device, when a test plays it.
    #[cfg(test)]
    pub(crate) phone: RwLock<Option<Arc<testkit::Phone>>>,
}

impl Default for WhatsAppService {
    fn default() -> Self {
        Self::new()
    }
}

impl WhatsAppService {
    pub fn new() -> Self {
        Self {
            tasks: tokio::sync::Mutex::new(Tasks::default()),
            pair: parking_lot::Mutex::new(PairState::default()),
            running: AtomicBool::new(false),
            logged_out: AtomicBool::new(false),
            logout_gate: parking_lot::Mutex::new(()),
            client: RwLock::new(None),
            settings: RwLock::new(ConnSettings::default()),
            builds: AtomicU64::new(0),
            stop_notices: stop_notices::StopNotices::default(),
            sent: sent::SentTexts::default(),
            #[cfg(test)]
            phone: RwLock::new(None),
        }
    }

    pub fn set_settings(&self, s: ConnSettings) {
        *self.settings.write() = s;
    }

    pub fn builds(&self) -> u64 {
        self.builds.load(Ordering::SeqCst)
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    pub fn pair_state(&self) -> PairState {
        self.pair.lock().clone()
    }

    pub async fn tasks_alive(&self) -> (bool, bool) {
        let t = self.tasks.lock().await;
        (
            t.pair.as_ref().map(Run::alive).unwrap_or(false),
            t.bot.as_ref().map(Run::alive).unwrap_or(false),
        )
    }

    /// How far WhatsApp has come now. `is_ready` is true already while a
    /// started bot is still connecting.
    async fn connection(&self) -> Connection {
        #[cfg(test)]
        {
            let phone = self.phone.read().clone();
            if let Some(phone) = phone {
                return Connection::of(&*phone).await;
            }
        }
        let client = self.client.read().clone();
        match client.filter(|_| self.is_running()) {
            Some(up) => Connection::of(&*up.client).await,
            None => Connection::Away,
        }
    }

    /// Web `is_ready`: paired and connected.
    pub fn is_ready(&self, ctx: &AppState) -> bool {
        #[cfg(test)]
        if let Some(phone) = &*self.phone.read() {
            return phone.answers();
        }
        self.is_running() && self.client.read().is_some() && Self::is_paired(ctx)
    }

    /// What the bot task records when WhatsApp logs the device out, for
    /// tests of what callers then answer.
    #[cfg(test)]
    pub(crate) fn mark_logged_out(&self) {
        self.logged_out.store(true, Ordering::SeqCst);
    }

    /// WhatsApp logged out the session `stored` (its sealed copy). Unless
    /// a new pairing has replaced that session, it is forgotten and every
    /// surface says to pair again; the first logout since the device was
    /// last paired or unlinked also tells the trader on the other alert
    /// channels (web `_on_logged_out`, #2781). Returns whether the logout
    /// applies. `refused` is the run's saver having found another session
    /// stored. The logged-out session is cleared, so a restart cannot meet
    /// the same logout again and tell twice.
    pub(super) fn logged_out_by_whatsapp(
        &self,
        ctx: &AppState,
        stored: &str,
        refused: bool,
    ) -> bool {
        let _gate = self.logout_gate.lock();
        let cleared = ctx
            .sqlite
            .conn()
            .and_then(|cn| db::clear_rejected(&cn, stored))
            .unwrap_or(false);
        let replaced = !cleared
            && (refused
                || ctx
                    .sqlite
                    .conn()
                    .and_then(|cn| db::holds_other_session(&cn, stored))
                    .unwrap_or(false));
        if replaced {
            return false;
        }
        if !self.logged_out.swap(true, Ordering::SeqCst) {
            notice::logged_out(ctx);
        }
        true
    }

    /// A new pairing is saved by `save`; once saved, the next logout is
    /// told again.
    pub(super) fn save_pairing<T, E>(
        &self,
        ctx: &AppState,
        save: impl FnOnce() -> Result<T, E>,
    ) -> Result<T, E> {
        let _gate = self.logout_gate.lock();
        let saved = save();
        if saved.is_ok() {
            self.logged_out.store(false, Ordering::SeqCst);
            notice::over(ctx, notice::PAIRED_AGAIN);
        }
        saved
    }

    /// Web `unavailable_reason`.
    pub fn unavailable_reason(&self) -> Option<&'static str> {
        (self.logged_out.load(Ordering::SeqCst) && !self.is_running()).then_some(LOGGED_OUT_MESSAGE)
    }

    /// The `whatsapp_status` payload.
    pub fn status_payload(&self, ctx: &AppState) -> Value {
        json!({
            "is_running": self.is_running(),
            "is_paired": Self::is_paired(ctx),
            "status_message": self.unavailable_reason(),
        })
    }

    async fn emit_status(&self, ctx: &AppState) {
        crate::messaging::emit(ctx, "whatsapp_status", self.status_payload(ctx)).await;
    }

    async fn build(
        &self,
        ctx: &AppState,
        store: Arc<SnapshotStore>,
        tx: mpsc::Sender<Raw>,
        phone: Option<String>,
    ) -> Result<Bot, String> {
        self.builds.fetch_add(1, Ordering::SeqCst);
        let s = self.settings.read().clone();
        let mut factory = TokioWebSocketTransportFactory::new();
        if let Some(u) = &s.ws_url {
            factory = factory.with_url(u.clone());
        }
        let kinds = [
            EventKind::PairingQrCode,
            EventKind::PairingCode,
            EventKind::Connected,
            EventKind::LoggedOut,
            EventKind::Message,
        ];
        let mut b = Bot::builder()
            .with_backend_arc(store)
            .with_transport_factory(factory)
            .with_http_client(http::ReqwestHttp::new(ctx.http.clone(), s.http_blocked))
            .with_runtime(TokioRuntime)
            .skip_history_sync()
            .on_event_for(&kinds, move |ev: Arc<Event>, _c| {
                let raw = match &*ev {
                    Event::PairingQrCode { code, .. } => Some(Raw::Qr(code.clone())),
                    Event::PairingCode { code, .. } => Some(Raw::Code(code.clone())),
                    Event::Connected(_) => Some(Raw::Connected),
                    Event::LoggedOut(_) => Some(Raw::LoggedOut),
                    Event::Message(m, info) => Some(Raw::Message(Incoming::of(m, info))),
                    _ => None,
                };
                let tx = tx.clone();
                async move {
                    if let Some(r) = raw {
                        if tx.try_send(r).is_err() {
                            tracing::debug!("WhatsApp event dropped: queue full");
                        }
                    }
                }
            });
        if let Some(v) = s.version {
            b = b.with_version(v);
        }
        if let Some(p) = phone {
            b = b.with_pair_code(PairCodeOptions::for_phone(p));
        }
        b.build().await.map_err(|e| e.to_string())
    }

    // ------------------------------------------------------------- pairing

    /// Web `start_pair`. Non-blocking: the QR and pair code arrive over
    /// Socket.IO and `/whatsapp/pair/status`.
    pub async fn start_pair(
        &self,
        ctx: &Arc<AppState>,
        phone: Option<String>,
        owner_user_id: Option<i64>,
        owner_username: Option<String>,
    ) -> (bool, String) {
        let mut t = self.tasks.lock().await;
        {
            let p = self.pair.lock();
            if matches!(p.status.as_str(), "starting" | "awaiting_scan")
                && t.pair.as_ref().map(Run::alive).unwrap_or(false)
            {
                return (false, "Pairing already in progress".into());
            }
        }
        if self.is_running() {
            return (
                false,
                "Bot is currently connected. Stop it before re-pairing.".into(),
            );
        }
        // The bot may still be trying to connect as the phone that was linked
        // until now. Once paired anew, nothing of that one is left.
        for old in [t.pair.take(), t.bot.take()].into_iter().flatten() {
            old.end().await;
        }
        *self.pair.lock() = PairState {
            status: "starting".into(),
            started_at: Some(iso_now()),
            ..Default::default()
        };
        let cancel = ctx.shutdown.child_token();
        let join = tokio::spawn(pair_task(
            Arc::downgrade(ctx),
            phone,
            owner_user_id,
            owner_username,
            cancel.clone(),
        ));
        t.pair = Some(Run {
            cancel,
            join,
            linking: None,
        });
        (true, "Pairing started. Watch for QR or pair code.".into())
    }

    async fn pair_event(&self, ctx: &AppState, ev: PairEvent) {
        let emits = {
            let mut p = self.pair.lock();
            apply_pair_event(&mut p, ev)
        };
        for (name, payload) in emits {
            crate::messaging::emit(ctx, name, payload).await;
        }
    }

    // ----------------------------------------------------------------- bot

    /// Web `start_bot`: single flight; waits for the client to come up.
    pub async fn start_bot(&self, ctx: &Arc<AppState>) -> (bool, String) {
        let mut t = self.tasks.lock().await;
        if let Some(run) = t.bot.as_ref() {
            if run.alive() && Self::still_linked(ctx, run) {
                return if self.is_running() && self.client.read().is_some() {
                    (true, "Bot already running".into())
                } else {
                    (false, CONNECTING_MESSAGE.into())
                };
            }
        }
        if let Some(old) = t.bot.take() {
            old.end().await;
        }
        let loaded = ctx
            .sqlite
            .conn()
            .and_then(|c| db::load_session(&c, &ctx.security));
        let session = match loaded {
            Ok(Some(s)) => s,
            Ok(None) => {
                return (
                    false,
                    self.unavailable_reason()
                        .unwrap_or(NOT_PAIRED_MESSAGE)
                        .into(),
                )
            }
            Err(e) => {
                tracing::error!("Could not open the stored WhatsApp session: {}", e);
                return (
                    false,
                    "The saved WhatsApp session could not be opened. Pair the device again from this page."
                        .into(),
                );
            }
        };
        let (ready_tx, ready_rx) = oneshot::channel();
        let cancel = ctx.shutdown.child_token();
        let linking = Some(session.linking.clone());
        let join = tokio::spawn(bot_task(
            Arc::downgrade(ctx),
            session,
            cancel.clone(),
            ready_tx,
        ));
        t.bot = Some(Run {
            cancel,
            join,
            linking,
        });
        drop(t);
        match tokio::time::timeout(START_WAIT, ready_rx).await {
            Ok(Ok(true)) => (true, "Bot started".into()),
            Ok(_) => (
                false,
                "WhatsApp could not be started. Check the server logs for the cause.".into(),
            ),
            Err(_) => (
                false,
                "WhatsApp did not come up within 15 seconds. Check the status in a few seconds."
                    .into(),
            ),
        }
    }

    /// Whether a run is of the phone that is linked now; one that cannot be
    /// told is left alone.
    fn still_linked(ctx: &AppState, run: &Run) -> bool {
        match ctx.sqlite.conn().and_then(|c| db::get_config(&c)) {
            Ok(config) => config.linking() == run.linking,
            Err(e) => {
                tracing::error!("The WhatsApp settings could not be read: {}", e);
                true
            }
        }
    }

    /// Whether `linking` is the one that stands now.
    pub(crate) async fn is_linked_as(app: &Arc<AppState>, linking: &Linking) -> bool {
        let config = app.blocking(|ctx| db::get_config(&*ctx.sqlite.conn()?));
        match config.await {
            Ok(config) => config.linking().as_ref() == Some(linking),
            Err(e) => {
                tracing::error!("The WhatsApp settings could not be read: {}", e);
                false
            }
        }
    }

    /// Web `stop_bot`: the session is saved one last time on the way out.
    pub async fn stop_bot(&self, ctx: &AppState) -> (bool, String) {
        self.stop_held(ctx, &mut *self.tasks.lock().await).await
    }

    /// Stop the bot; whoever holds the tasks keeps another from starting.
    async fn stop_held(&self, ctx: &AppState, tasks: &mut Tasks) -> (bool, String) {
        let was_running = self.is_running();
        let run = tasks.bot.take();
        match run {
            Some(r) => {
                let alive = r.alive();
                r.end().await;
                if !alive && !was_running {
                    return (true, "Bot is not running".into());
                }
            }
            None if !was_running => return (true, "Bot is not running".into()),
            None => {}
        }
        self.running.store(false, Ordering::SeqCst);
        *self.client.write() = None;
        let _ = ctx.sqlite.conn().and_then(|c| db::set_active(&c, false));
        tracing::info!("WhatsApp bot stopped");
        (
            true,
            if was_running {
                "Bot stopped".into()
            } else {
                "Bot is not running".into()
            },
        )
    }

    /// Web `unlink`: stop, then forget the session.
    pub async fn unlink(&self, ctx: &AppState) -> (bool, String) {
        // Held until the session is forgotten: no run starts from it meanwhile.
        let mut tasks = self.tasks.lock().await;
        self.stop_held(ctx, &mut tasks).await;
        let ok = {
            let _gate = self.logout_gate.lock();
            let ok = ctx
                .sqlite
                .conn()
                .and_then(|c| db::clear_session(&c))
                .unwrap_or(false);
            // The next logout is told again.
            self.logged_out.store(false, Ordering::SeqCst);
            if ok {
                notice::over(ctx, notice::UNLINKED);
            }
            ok
        };
        drop(tasks);
        crate::messaging::emit(
            ctx,
            "whatsapp_status",
            json!({"is_running": false, "is_paired": false, "status_message": null}),
        )
        .await;
        (
            ok,
            if ok {
                "Device unlinked".into()
            } else {
                "Failed to unlink".into()
            },
        )
    }

    /// App exit: end pairing and the bot (the bot saves its session).
    pub async fn shutdown(&self) {
        let (pair, bot) = {
            let mut t = self.tasks.lock().await;
            (t.pair.take(), t.bot.take())
        };
        if let Some(p) = pair {
            p.end().await;
        }
        if let Some(b) = bot {
            b.end().await;
        }
        self.running.store(false, Ordering::SeqCst);
        *self.client.write() = None;
    }

    // ---------------------------------------------------------------- send

    /// Web `send_sync`. `to` empty means the paired device itself.
    pub async fn send(&self, ctx: &AppState, to: &[String], text: &str) -> Report {
        self.sent.add(text, ctx.now());
        #[cfg(test)]
        if let Some(phone) = &*self.phone.read() {
            return phone.send(to, text);
        }
        let client = self.client.read().clone();
        let Some(Up { client, .. }) = client.filter(|_| self.is_running()) else {
            tracing::warn!("WhatsApp send: bot not running, dropping message");
            return Report::failed_all(self.unavailable_reason().unwrap_or("Bot not connected"));
        };
        let mut report = Report::default();
        let mut targets: Vec<String> = to.iter().filter(|s| !s.is_empty()).cloned().collect();
        if targets.is_empty() {
            let own = Self::config(ctx)
                .own_jid
                .or_else(|| client.get_pn().map(|j| j.to_non_ad_string()));
            match own {
                Some(j) => targets.push(j),
                None => {
                    report
                        .failed
                        .push(json!({"to": "<self>", "error": "No recipient resolved"}));
                    return report;
                }
            }
        }
        if targets.len() > MAX_RECIPIENTS {
            report.skipped = targets.len() - MAX_RECIPIENTS;
            targets.truncate(MAX_RECIPIENTS);
        }
        for jid_s in targets {
            let jid: Jid = match jid_s.parse() {
                Ok(j) => j,
                Err(_) => {
                    report.failed.push(
                        json!({"to": jid_s, "error": "This is not a valid WhatsApp number."}),
                    );
                    continue;
                }
            };
            match tokio::time::timeout(SEND_TIMEOUT, client.send_text(jid, text)).await {
                Ok(Ok(_)) => {
                    tracing::info!("WhatsApp message sent to {}", redact_phone(&jid_s));
                    report.sent.push(jid_s);
                }
                Ok(Err(e)) => {
                    tracing::error!("WhatsApp send to {} failed: {}", redact_phone(&jid_s), e);
                    report.failed.push(json!({"to": jid_s,
                        "error": "WhatsApp did not accept the message. Check the number and that the device is still linked."}));
                }
                Err(_) => {
                    report
                        .failed
                        .push(json!({"to": jid_s, "error": "send timeout"}));
                }
            }
        }
        report
    }

    /// Web `send_alert_sync`: true when at least one recipient got it;
    /// dropped (not queued) while the bot cannot send.
    pub async fn send_alert(&self, ctx: &AppState, to: &[String], text: &str) -> bool {
        if !self.is_ready(ctx) {
            tracing::debug!("WhatsApp alert dropped: bot not paired or connected");
            return false;
        }
        !self.send(ctx, to, text).await.sent.is_empty()
    }

    /// Web `send_order_alert`: to the paired owner, plus a linked user.
    pub async fn send_order_alert(&self, ctx: &AppState, meta: &OrderMeta) {
        let message = build_message(
            &meta.api_type,
            &meta.request_data,
            &meta.response_data,
            alerts::is_analyze(meta),
            &alerts::local_time(ctx),
        );
        let text = render_whatsapp(&message);
        for to in Self::alert_recipients(ctx) {
            self.send_alert(ctx, &to, &text).await;
        }
    }

    /// An alert that the trader has to act on (a scalping stop, something in
    /// the Inbox), to those an order alert goes to: it waits for WhatsApp to
    /// connect, and the caller does not wait for it.
    pub fn send_notice(&self, ctx: &Arc<AppState>, message: &AlertMessage) {
        let text = render_whatsapp(message);
        for to in Self::alert_recipients(ctx) {
            self.stop_notices.send(ctx, to, text.clone());
        }
    }

    /// Who the trader's alerts go to, one send each: the paired owner (no
    /// address: the device itself), and a linked user.
    fn alert_recipients(ctx: &AppState) -> Vec<Vec<String>> {
        let mut recipients = Vec::new();
        let Some(username) = crate::messaging::account_username(ctx) else {
            return recipients;
        };
        let cfg = Self::config(ctx);
        if cfg.is_paired && cfg.owner_username.as_deref() == Some(username.as_str()) {
            recipients.push(Vec::new());
        }
        let linked = ctx
            .sqlite
            .conn()
            .and_then(|c| db::get_user_by_username(&c, &username))
            .ok()
            .flatten();
        if let Some(u) = linked.filter(|u| u.notifications_enabled) {
            recipients.push(vec![u.whatsapp_jid]);
        }
        recipients
    }

    /// Fan a message out to linked users (web `send_broadcast_alert`):
    /// (queued, skipped). Sends run on a task owned by the app context.
    pub fn broadcast(
        &self,
        ctx: &Arc<AppState>,
        message: &str,
        broker: Option<String>,
        notif: Option<bool>,
    ) -> (usize, usize) {
        let users = ctx
            .sqlite
            .conn()
            .and_then(|c| db::all_users(&c, broker.as_deref(), notif))
            .unwrap_or_default();
        let mut targets = Vec::new();
        let mut skipped = 0;
        for u in users {
            if u.notifications_enabled {
                targets.push(u.whatsapp_jid);
            } else {
                skipped += 1;
            }
        }
        let queued = targets.len();
        let weak = Arc::downgrade(ctx);
        let msg = message.to_string();
        ctx.spawn(async move {
            for t in targets {
                let Some(ctx) = weak.upgrade() else { return };
                ctx.messaging.whatsapp.send_alert(&ctx, &[t], &msg).await;
            }
        });
        (queued, skipped)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairing_state_machine_and_events() {
        let mut s = PairState {
            status: "starting".into(),
            started_at: Some("t".into()),
            ..Default::default()
        };
        let e = apply_pair_event(&mut s, PairEvent::Qr("2@abc,def".into()));
        assert_eq!(s.status, "awaiting_scan");
        assert_eq!(e[0].0, "whatsapp_qr");
        let url = e[0].1["data_url"].as_str().unwrap();
        assert!(url.starts_with("data:image/png;base64,"));
        assert_eq!(s.qr_data_url.as_deref(), Some(url));
        let e = apply_pair_event(&mut s, PairEvent::Code("ABCD1234".into()));
        assert_eq!(e, vec![("whatsapp_pair_code", json!({"code": "ABCD1234"}))]);
        let e = apply_pair_event(
            &mut s,
            PairEvent::Paired {
                own_jid: Some("91@s.whatsapp.net".into()),
                own_phone: Some("91".into()),
            },
        );
        assert_eq!(s.status, "paired");
        assert!(s.paired_at.is_some());
        assert_eq!(
            e[0],
            (
                "whatsapp_paired",
                json!({"own_phone": "91", "own_jid": "91@s.whatsapp.net"})
            )
        );
        assert_eq!(e[1].0, "whatsapp_pair_status");
        assert_eq!(e[1].1["status"], "paired");
        let mut f = PairState::default();
        let e = apply_pair_event(&mut f, PairEvent::Failed(PAIR_TIMEOUT_MESSAGE.into()));
        assert_eq!(e[0].1["status"], "failed");
        assert_eq!(e[0].1["error"], PAIR_TIMEOUT_MESSAGE);
        let keys: Vec<_> = PairState::default()
            .to_json()
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect();
        assert_eq!(keys.len(), 6);
    }

    #[test]
    fn phones_and_command_gate() {
        assert_eq!(normalize_phone(&json!("+91 98765-43210")), "919876543210");
        assert_eq!(normalize_phone(&json!(919876543210u64)), "919876543210");
        assert_eq!(normalize_phone(&json!(919876543210.0)), "");
        assert_eq!(normalize_phone(&json!(true)), "");
        assert_eq!(normalize_phone(&json!("123")), "");
        assert_eq!(phone_to_jid("91"), "91@s.whatsapp.net");
        assert_eq!(jid_to_phone("91@s.whatsapp.net"), "91");
        assert_eq!(jid_to_phone("1203@g.us"), "");
    }

    #[test]
    fn replies_are_capped_per_sender_and_never_go_to_groups() {
        use crate::messaging::ReplyLimiter;
        use chrono::TimeZone;
        let own = vec!["919876543210@s.whatsapp.net".to_string()];
        let t0 = chrono::Utc.with_ymd_and_hms(2026, 10, 7, 10, 0, 0).unwrap();
        let r = ReplyLimiter::default();
        // 500 commands from one stranger: exactly one reply.
        let stranger = (0..500)
            .map(|i| {
                route_command(
                    false,
                    false,
                    "915555555555@s.whatsapp.net",
                    &own,
                    &r,
                    t0 + chrono::Duration::seconds(i),
                )
            })
            .filter(|x| *x != WaRoute::Drop)
            .count();
        assert_eq!(stranger, 1);
        // Groups and the owner's messages in other chats: none.
        for i in 0..100 {
            assert_eq!(
                route_command(false, true, "1203@g.us", &own, &r, t0),
                WaRoute::Drop,
                "{}",
                i
            );
            assert_eq!(
                route_command(true, false, "1203@g.us", &own, &r, t0),
                WaRoute::Drop
            );
            assert_eq!(
                route_command(true, false, "915555555555@s.whatsapp.net", &own, &r, t0),
                WaRoute::Drop
            );
        }
        // The owner over the limit: nothing more until the minute passes.
        let r = ReplyLimiter::default();
        let ran = (0..50)
            .filter(|_| route_command(true, false, &own[0], &own, &r, t0) == WaRoute::Dispatch)
            .count();
        assert_eq!(ran, ReplyLimiter::MEMBER_PER_MINUTE);
        assert_eq!(
            route_command(
                true,
                false,
                &own[0],
                &own,
                &r,
                t0 + chrono::Duration::seconds(30)
            ),
            WaRoute::Drop
        );
        assert_eq!(
            route_command(
                true,
                false,
                &own[0],
                &own,
                &r,
                t0 + chrono::Duration::seconds(61)
            ),
            WaRoute::Dispatch
        );
    }

    #[test]
    fn every_command_passes_the_owner_gate() {
        let own = vec![
            "919876543210@s.whatsapp.net".to_string(),
            "1000@lid".to_string(),
        ];
        for cmd in commands::COMMANDS {
            // Every command reaches `dispatch` only through this gate; the
            // gate does not depend on which command it is.
            let _ = cmd;
            // The owner in "Message yourself" (phone or LID addressing).
            assert_eq!(
                command_gate(true, false, "919876543210@s.whatsapp.net", &own),
                WaGate::Allow
            );
            assert_eq!(command_gate(true, false, "1000@lid", &own), WaGate::Allow);
            // The owner typing in a chat with someone else: no account data there.
            assert_eq!(
                command_gate(true, false, "915555555555@s.whatsapp.net", &own),
                WaGate::Ignore
            );
            // Anyone else: one refusal line.
            assert_eq!(
                command_gate(false, false, "915555555555@s.whatsapp.net", &own),
                WaGate::Deny(OWNER_ONLY)
            );
            // Groups, broadcasts, channels: nothing, from anyone.
            for chat in ["1203@g.us", "status@broadcast", "1@newsletter"] {
                assert_eq!(command_gate(true, false, chat, &own), WaGate::Ignore);
                assert_eq!(command_gate(false, false, chat, &own), WaGate::Ignore);
            }
            assert_eq!(
                command_gate(true, true, "919876543210@s.whatsapp.net", &own),
                WaGate::Ignore
            );
        }
        // Not paired yet (no own JID): nothing is allowed.
        assert_eq!(
            command_gate(true, false, "919876543210@s.whatsapp.net", &[]),
            WaGate::Ignore
        );
    }

    /// Web test/test_gthread_messaging_whatsapp.py (#2781): a logout tells
    /// the trader once, even across two logout events; a session a new
    /// pairing replaced tells nobody; pairing again or unlinking means the
    /// next logout is told again.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_logout_is_told_once_until_paired_again_or_unlinked() {
        use crate::messaging::channels::settings;
        use crate::messaging::channels::testkit::{url, with_provider, SLACK_URL};
        use crate::messaging::channels::webhook::WebhookKind;
        let (t, p) = with_provider();
        settings::save_webhook(&t.ctx, &url(WebhookKind::Slack, SLACK_URL)).unwrap();
        let ctx = &t.ctx;
        let svc = &ctx.messaging.whatsapp;
        let pair = |sealed: &str| {
            svc.save_pairing(ctx, || {
                Ok::<_, crate::error::AppError>(ctx.sqlite.conn()?.execute(
                    "UPDATE whatsapp_config SET session_blob = ?1, is_paired = 1 WHERE id = 1",
                    [sealed],
                )?)
            })
            .unwrap();
        };
        let p = &p;
        let told = |n: usize| async move {
            for _ in 0..500 {
                if p.count() >= n {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            assert_eq!(p.count(), n, "notices sent");
        };

        pair("S1");
        assert!(svc.logged_out_by_whatsapp(ctx, "S1", false));
        told(1).await;
        let text = p.text(0);
        assert!(text.starts_with("*WhatsApp Logged Out*"), "{}", text);
        assert!(text.contains("/whatsapp"), "{}", text);
        assert!(!WhatsAppService::is_paired(ctx), "the session is forgotten");

        // The same logout again (a second event, or a restart): nobody is told.
        assert!(svc.logged_out_by_whatsapp(ctx, "S1", false));
        told(1).await;

        // Paired again: the old session's logout tells nobody, a new one does.
        pair("S2");
        assert!(!svc.logged_out_by_whatsapp(ctx, "S1", false));
        told(1).await;
        assert!(svc.logged_out_by_whatsapp(ctx, "S2", false));
        told(2).await;

        // Unlinked: the next logout is told again.
        svc.unlink(ctx).await;
        assert!(svc.logged_out_by_whatsapp(ctx, "S2", false));
        told(3).await;
    }
}
