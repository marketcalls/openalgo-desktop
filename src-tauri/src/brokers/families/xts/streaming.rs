//! XTS market-data feed (web `streaming/*_websocket.py`, `*_adapter.py`).
//!
//! Transport: Socket.IO (Engine.IO v4 over WebSocket), implemented here on
//! tokio-tungstenite rather than with a Socket.IO crate, on the shared
//! `WebSocketManager`. Before every (re)connect `XtsFeed::prepare` does the
//! XTS work:
//!
//! 1. market-data login `POST {base}{socket_login_path}` with the market
//!    keys when this process knows them (web: on every connect), else the
//!    stored feed token and user id from the broker login. A member that
//!    feeds on the stored session (5paisa XTS, web #2484) connects with the
//!    session quotes and history use, read at every connect, and logs in
//!    only when none is known (`Connector::known_session`);
//! 2. `wss://host{socket_path}/?token&userID&publishFormat=JSON
//!    &broadcastMode=FULL&EIO=4&transport=websocket` (no auth header).
//!
//! The feed speaks Engine.IO through `FeedEvent::Reply`: the Socket.IO
//! connect `40` after the server's open, pongs to server pings (with a
//! heartbeat so a quiet market is not mistaken for a stall); the connect
//! ack accepts the session and `44` refuses it. A server that ends the
//! session while the socket stays open (an Engine.IO close `1` or a
//! namespace disconnect `41`) ends the connection: the feed closes the
//! socket and the manager reconnects (audit appendix item 6).
//! Subscriptions are REST, not socket frames:
//! `POST {subscription_path}/instruments/subscription`
//! (`PUT` to unsubscribe) with `Authorization: <socket token>`, at most 50
//! instruments per call, 0.5 s apart, run in order by one worker task the
//! feed owns (`worker`: aborted on reconnect and when the feed is dropped;
//! a batch that failed for a passing reason is sent again, BF-03). XTS
//! refuses a whole batch when one instrument in it is already subscribed
//! ("e-session-0002"); a member's `XtsHooks::split_refused_batch` says
//! whether such a batch is retried one instrument at a time so the others
//! still start (rmoney, web #2176), or any refused batch is (wisdom, web
//! #2469; 5paisa XTS, web #2504); for the others the refusal is
//! non-fatal, as in their web adapters. The
//! snapshots in the subscribe answer (`listQuotes`) are decoded like live
//! events with the next frame.
//!
//! `XtsFeed::parse` decodes `NNNN-json-full|partial` events (payload a
//! JSON string or object), `1105` text events and, for jainamxts/rmoney,
//! `xts-binary-packet` attachments. Instruments are matched by
//! `(segment, instrument id)` against the feed's own subscription book, so
//! index tokens (NSE 26000, BSE 1, ...) resolve to their `*_INDEX` rows.
//! Order updates come on a socket of their own (`order_feed`), for a
//! member that asks for them (RMoney); the others poll the order book.
//!
//! A member allowed one market-data session per key (RMoney,
//! `XtsHooks::one_market_session`) shares its session with quotes and
//! history (`shared`): it logs in only when its token was refused and
//! nobody renewed it since, and reconnects when another caller renewed it.

use super::auth::{market_login_with, MarketSession};
use super::binary;
use super::mapping;
use super::session::{market_data_user_id, MarketSessions};
use super::socketio::{self, EioPacket, SioPacket};
use super::{BinaryDecoder, EventCode, MarketKeys, XtsConfig};
use crate::brokers::common::mapping::Exchange;
use crate::brokers::common::streaming::{
    BrokerFeed, Ended, FeedEvent, FeedMode, FeedSubscription, Message, PrepareError, Reconnect,
    ReleaseAnswer, WsRequest,
};
use crate::error::{AppError, Result};
use crate::security::Secret;
use async_trait::async_trait;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use worker::{subscription_worker, WorkerSetup};

mod calls;
mod normalise;
mod release;
mod shared;
mod sides;
mod variants;
pub(crate) mod worker;

pub use calls::{
    is_already_subscribed, is_invalid_token, run_command, subscription_call,
    token_transport_allowed, CallError, CallOutcome, Command, CommandReport, SubscriptionTarget,
};
pub use normalise::{normalise_message, xts_time_ms, XTS_EPOCH_OFFSET_SECS};

/// Instruments per subscription call (web F `adapter.py:36`).
pub const SUBSCRIBE_BATCH: usize = 50;
/// Gap between subscription calls (web F `adapter.py:39`).
pub const SUBSCRIBE_GAP: Duration = Duration::from_millis(500);
/// Pending subscription commands per session.
const COMMAND_QUEUE: usize = 256;
/// Undelivered subscribe snapshots per session (extra ones are dropped;
/// live events follow anyway).
const SNAPSHOT_QUEUE: usize = 512;

/// Credentials the feed connects with.
#[derive(Clone, Default)]
pub struct FeedSource {
    pub(crate) keys: Option<MarketKeys>,
    pub token: Option<Secret>,
    pub user_id: Option<String>,
    /// The session quotes and history renew (`session`), read at every
    /// connect by a member that feeds on the stored session.
    pub(crate) shared: Option<Arc<MarketSessions>>,
}

impl FeedSource {
    /// A source from a stored feed token and user id (no re-login).
    pub fn stored(token: &str, user_id: &str) -> Self {
        Self {
            token: Some(Secret::new(token)),
            user_id: Some(user_id.to_string()),
            ..Self::default()
        }
    }

    /// A source that logs in with market keys on every connect.
    pub fn with_keys(key: &str, secret: &str) -> Self {
        Self {
            keys: Some(MarketKeys {
                key: Secret::new(key),
                secret: Secret::new(secret),
            }),
            ..Self::default()
        }
    }
}

// ---------------------------------------------------------------------------
// Connect work (before every connect)
// ---------------------------------------------------------------------------

/// Where the feed connects and how it logs in.
struct Connector {
    cfg: &'static XtsConfig,
    http: reqwest::Client,
    base_url: String,
    /// Socket host when it is not the REST host (tests).
    socket_base: Option<String>,
    source: FeedSource,
}
pub fn ws_base(base: &str) -> String {
    if let Some(rest) = base.strip_prefix("https://") {
        format!("wss://{}", rest)
    } else if let Some(rest) = base.strip_prefix("http://") {
        format!("ws://{}", rest)
    } else {
        base.to_string()
    }
}

/// The socket URL (python-socketio: `url + socketio_path + "/?" + query`).
pub fn socket_url(cfg: &XtsConfig, base: &str, token: &str, user_id: &str) -> String {
    let enc = |s: &str| urlencoding::encode(s).into_owned();
    format!(
        "{}{}/?token={}&userID={}&publishFormat=JSON&broadcastMode={}&EIO=4&transport=websocket",
        ws_base(base),
        cfg.socket_path,
        enc(token),
        enc(user_id),
        cfg.broadcast_mode
    )
}

impl Connector {
    /// The session already known, for a member that feeds on it
    /// (`XtsHooks::feed_on_stored_session`, web fivepaisaxts #2484): the one
    /// quotes and history renewed, else the one stored at sign-in, read
    /// afresh at every connect. The user id the address takes is read from
    /// the token as the web reads it, else the one XTS gave with it. `None`
    /// when neither is known: the feed then logs in itself, at the path
    /// where several sessions coexist.
    ///
    /// Deviation: a token that names no user (not a JWT, or no `userID`
    /// claim) is connected with the user id XTS answered with it at its
    /// login (the sign-in's or a renewal's), where the web logs in again
    /// (`_use_stored_feed_token` declines it and `connect` calls
    /// `marketdata_login`). XTS issues its market data tokens as JWTs with
    /// that claim, so neither path is expected to run; this one keeps
    /// #2484's rule of no login while a session is stored, with the pair
    /// XTS itself issued.
    fn known_session(&self) -> Option<MarketSession> {
        let renewed = self.source.shared.as_ref().and_then(|s| s.current());
        let (token, given_user) = match renewed {
            Some(s) => (s.token, Some(s.user_id)),
            None => (self.source.token.clone()?, self.source.user_id.clone()),
        };
        if token.is_empty() {
            return None;
        }
        let user_id = market_data_user_id(token.expose())
            .or(given_user)
            .filter(|u| !u.is_empty())?;
        Some(MarketSession {
            token: token.expose().to_string(),
            user_id,
        })
    }

    /// The session to connect with, and whether this feed logged in for
    /// it. `stale` is the token XTS just refused, for a member with one
    /// session per key (`shared`).
    async fn session_token(
        &self,
        stale: Option<String>,
    ) -> std::result::Result<(MarketSession, bool), PrepareError> {
        if self.cfg.hooks.one_market_session {
            return self.shared_session(stale.as_deref()).await;
        }
        self.own_session().await.map(|s| (s, true))
    }

    async fn own_session(&self) -> std::result::Result<MarketSession, PrepareError> {
        if self.cfg.hooks.feed_on_stored_session {
            if let Some(known) = self.known_session() {
                return Ok(known);
            }
        }
        if let Some(keys) = &self.source.keys {
            let url = format!("{}{}", self.base_url, self.cfg.socket_login_path);
            return match market_login_with(
                &self.http,
                self.cfg.id,
                &url,
                keys,
                self.cfg.socket_login_source,
            )
            .await
            {
                Ok(s) if !s.user_id.is_empty() => Ok(s),
                Ok(_) => Err(PrepareError::Unavailable),
                Err(AppError::Auth(m)) => Err(PrepareError::AuthFailed(m)),
                Err(_) => Err(PrepareError::Unavailable),
            };
        }
        match (&self.source.token, &self.source.user_id) {
            (Some(t), Some(u)) if !t.is_empty() && !u.is_empty() => Ok(MarketSession {
                token: t.expose().to_string(),
                user_id: u.clone(),
            }),
            _ => Err(PrepareError::AuthFailed(format!(
                "Live market data needs the {} market data API key. Add it on the Broker Configuration page, then log in again.",
                self.cfg.name
            ))),
        }
    }
}

// ---------------------------------------------------------------------------
// Feed (manager side)
// ---------------------------------------------------------------------------

pub struct XtsFeed {
    cfg: &'static XtsConfig,
    connector: Connector,
    /// Socket address and token from the last `prepare`.
    socket: Option<(Secret, Secret)>,
    /// `(segment code, instrument id)` -> subscription.
    book: HashMap<(i64, String), FeedSubscription>,
    /// RMoney's last book sides per instrument (`sides`, audit R107-09).
    sides: sides::KeptSides,
    commands: Option<mpsc::Sender<Command>>,
    worker: Option<JoinHandle<()>>,
    snapshots_tx: mpsc::Sender<String>,
    snapshots_rx: mpsc::Receiver<String>,
    pending_attachments: usize,
    /// When market data last arrived (epoch seconds), for the data-stall
    /// watchdog (`XtsHooks::data_stall_watchdog`).
    last_data: Option<i64>,
    /// Set when the subscriptions may no longer match the book (the
    /// command queue was full, or the server ended the session): the feed
    /// reconnects, which subscribes the whole book again (BF-03).
    resync: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// Set when XTS refused the socket's token (a subscription call, or a
    /// refused connect of a member with one session per key): the feed
    /// reconnects, and that member renews the session first.
    token_refused: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// The socket's token came from a login this feed made, not one
    /// already known (a refusal then needs the trader).
    fresh_login: bool,
}

/// Whether an HTTP status at the WebSocket upgrade refuses the token.
fn refuses_token(status: u16) -> bool {
    matches!(status, 400 | 401 | 403)
}

/// Silence during an open session after which the feed reconnects (web
/// fivepaisaxts `DATA_TIMEOUT`, #2155).
pub const DATA_STALL_SECS: i64 = 90;
/// IST session windows in minutes after midnight, end excluded (web
/// `_EQUITY_SESSION`, `_MCX_SESSION`).
const EQUITY_SESSION: (u32, u32) = (9 * 60 + 15, 15 * 60 + 30);
const MCX_SESSION: (u32, u32) = (9 * 60, 23 * 60 + 30);
/// MCX segment codes: 51 in XTS, 5 in the web's 5paisa constants.
const MCX_SEGMENTS: [i64; 2] = [5, 51];

/// The instant silence is measured from, or `None` when no subscribed
/// segment's session is open (web fivepaisaxts `_stall_reference`): no
/// subscriptions, a weekend in IST, or outside every subscribed segment's
/// window. Otherwise the later of the last market data and the open of the
/// earliest live session, so a socket quiet since before the open is not
/// reconnected the moment trading starts.
pub fn stall_reference(
    now: i64,
    last_data: Option<i64>,
    segments: impl IntoIterator<Item = i64>,
) -> Option<i64> {
    use chrono::{Datelike, TimeZone, Timelike};
    let ist = chrono_tz::Asia::Kolkata.timestamp_opt(now, 0).single()?;
    if ist.weekday().number_from_monday() >= 6 {
        return None;
    }
    let minute = ist.hour() * 60 + ist.minute();
    let midnight = now - i64::from(ist.num_seconds_from_midnight());
    let mut segments = segments.into_iter().peekable();
    segments.peek()?;
    let open = segments
        .filter_map(|seg| {
            let (start, end) = if MCX_SEGMENTS.contains(&seg) {
                MCX_SESSION
            } else {
                EQUITY_SESSION
            };
            (start <= minute && minute < end).then_some(midnight + i64::from(start) * 60)
        })
        .min()?;
    Some(last_data.unwrap_or(0).max(open))
}

/// A Socket.IO market-data event the watchdog counts (web: the handlers
/// wrapped by `_stamped`), whether or not its payload is later used.
fn is_market_event(name: &str) -> bool {
    matches!(
        name.split_once('-'),
        Some((
            "1501" | "1502" | "1505" | "1510" | "1512" | "1105",
            "json-full" | "json-partial"
        ))
    )
}

/// The code an event's name carries (`1502` in `1502-json-full`).
fn event_code(name: &str) -> Option<i64> {
    name.split_once('-')?.0.parse().ok()
}

/// `MessageCode` set to `code` (a JSON message object).
fn set_code(v: &mut Value, code: i64) {
    if let Value::Object(m) = v {
        m.insert("MessageCode".into(), Value::from(code));
    }
}

fn now_secs() -> i64 {
    chrono::Utc::now().timestamp()
}

impl Drop for XtsFeed {
    fn drop(&mut self) {
        if let Some(w) = self.worker.take() {
            w.abort();
        }
    }
}

impl XtsFeed {
    pub fn new(
        cfg: &'static XtsConfig,
        http: reqwest::Client,
        base_url: String,
        socket_base: Option<String>,
        source: FeedSource,
    ) -> Self {
        let (snapshots_tx, snapshots_rx) = mpsc::channel(SNAPSHOT_QUEUE);
        Self {
            cfg,
            connector: Connector {
                cfg,
                http,
                base_url,
                socket_base,
                source,
            },
            socket: None,
            book: HashMap::new(),
            sides: Default::default(),
            commands: None,
            worker: None,
            snapshots_tx,
            snapshots_rx,
            pending_attachments: 0,
            last_data: None,
            resync: Default::default(),
            token_refused: Default::default(),
            fresh_login: false,
        }
    }

    /// Has market data stopped during an open session (as of `now`, epoch
    /// seconds)? Always false for a member without the watchdog.
    pub(crate) fn stalled_at(&self, now: i64) -> bool {
        if !self.cfg.hooks.data_stall_watchdog {
            return false;
        }
        stall_reference(now, self.last_data, self.book.keys().map(|(seg, _)| *seg))
            .is_some_and(|reference| now - reference > DATA_STALL_SECS)
    }

    #[cfg(test)]
    pub(crate) fn set_last_data(&mut self, at: Option<i64>) {
        self.last_data = at;
    }

    #[cfg(test)]
    pub(crate) fn last_data(&self) -> Option<i64> {
        self.last_data
    }

    /// Stop the subscription worker of the previous connection.
    fn stop_worker(&mut self) {
        self.commands = None;
        if let Some(w) = self.worker.take() {
            w.abort();
        }
    }

    fn enqueue(&mut self, cmd: Command) {
        if self.commands.is_none() {
            let Ok(handle) = tokio::runtime::Handle::try_current() else {
                tracing::warn!(broker = self.cfg.id, "Subscription needs the async runtime");
                return;
            };
            let token = self
                .socket
                .as_ref()
                .map(|(_, t)| t.clone())
                .or_else(|| self.connector.source.token.clone())
                .unwrap_or_default();
            let (tx, rx) = mpsc::channel(COMMAND_QUEUE);
            self.worker = Some(handle.spawn(subscription_worker(
                WorkerSetup {
                    broker: self.cfg.id,
                    split: self.cfg.hooks.split_refused_batch,
                    http: self.connector.http.clone(),
                    url: format!(
                        "{}{}/instruments/subscription",
                        self.connector.base_url, self.cfg.subscription_path
                    ),
                    token,
                    snapshots: self.snapshots_tx.clone(),
                    token_refused: self.token_refused.clone(),
                },
                rx,
            )));
            self.commands = Some(tx);
        }
        if let Some(tx) = &self.commands {
            if tx.try_send(cmd).is_err() {
                tracing::warn!(
                    broker = self.cfg.id,
                    "Subscription queue full; reconnecting to subscribe again"
                );
                self.resync.store(true, std::sync::atomic::Ordering::SeqCst);
            }
        }
    }

    /// Whether the feed must reconnect to bring its subscriptions back in
    /// line (clears the request).
    pub(crate) fn take_resync(&self) -> bool {
        self.resync.swap(false, std::sync::atomic::Ordering::SeqCst)
    }

    /// Subscription snapshots received since the last frame.
    fn drain_snapshots(&mut self) -> Vec<FeedEvent> {
        let mut out = Vec::new();
        while let Ok(s) = self.snapshots_rx.try_recv() {
            out.extend(self.handle_payload(None, &Value::String(s)));
        }
        out
    }

    pub(super) fn key(sub: &FeedSubscription) -> Option<(i64, String)> {
        let ex: Exchange = sub.exchange.parse().ok()?;
        Some((mapping::segment_code(ex)?, sub.token.trim().to_string()))
    }

    /// The REST subscription requests for `subs`, one per message code.
    pub fn commands(&self, subs: &[FeedSubscription], subscribe: bool) -> Vec<Command> {
        let mut by_code: Vec<(u16, Vec<Value>)> = Vec::new();
        for s in subs {
            let Some((code, inst)) = self.instrument(s) else {
                continue;
            };
            match by_code.iter_mut().find(|(c, _)| *c == code) {
                Some((_, v)) => v.push(inst),
                None => by_code.push((code, vec![inst])),
            }
        }
        by_code
            .into_iter()
            .map(|(code, instruments)| Command {
                subscribe,
                code,
                instruments,
                waited: None,
                then_release: None,
            })
            .collect()
    }

    /// Decode one market-data message (JSON shape) into events, routed by
    /// `(segment, instrument id)` to its subscription.
    pub fn normalise(&mut self, v: &Value) -> Vec<FeedEvent> {
        let mut canonical = None;
        if self.cfg.hooks.payload_variants {
            let mut c = variants::canonical(v);
            let route = sides::route(&c);
            if self.book.contains_key(&route) {
                self.sides.complete(route, &mut c);
            }
            canonical = Some(c);
        }
        let v = canonical.as_ref().unwrap_or(v);
        let Some(sub) = self.book.get(&sides::route(v)) else {
            return Vec::new();
        };
        let code = mapping::i(v, "MessageCode");
        if self.cfg.hooks.oi_events && code == 1510 {
            return normalise::open_interest(v, sub).into_iter().collect();
        }
        if self.cfg.hooks.touchline_by_holding && code == 1501 && sub.mode == FeedMode::Ltp {
            let mut ltp = v.clone();
            set_code(&mut ltp, 1512);
            return normalise_message(&ltp, sub);
        }
        normalise_message(v, sub)
    }

    /// One event's payload (a 1105 text packet or a JSON message) with the
    /// code the member's web client gives it (audit FB-05). `event` is the
    /// Socket.IO event's name; a subscribe snapshot has none.
    fn handle_payload(&mut self, event: Option<&str>, payload: &Value) -> Vec<FeedEvent> {
        let cfg = self.cfg;
        let hooks = &cfg.hooks;
        let parsed;
        let v = match payload {
            Value::String(s) if s.starts_with("t:") => {
                let Some(mut v) = binary::parse_1105(s) else {
                    return Vec::new();
                };
                if hooks.text_1105_as_ltp {
                    set_code(&mut v, 1512);
                }
                let mut events = self.normalise(&v);
                if hooks.text_1105_doubles {
                    events.iter_mut().for_each(normalise::parsed_as_floats);
                }
                return events;
            }
            Value::String(s) => match serde_json::from_str::<Value>(s) {
                Ok(v) => {
                    parsed = v;
                    &parsed
                }
                Err(_) => return Vec::new(),
            },
            o @ Value::Object(_) => o,
            _ => return Vec::new(),
        };
        let from_event = match hooks.event_code {
            EventCode::Payload => None,
            EventCode::WhenMissing if v.get("MessageCode").is_some() => None,
            EventCode::WhenMissing | EventCode::Event => event.and_then(event_code),
        };
        match from_event {
            Some(code) => {
                let mut v = v.clone();
                set_code(&mut v, code);
                self.normalise(&v)
            }
            None => self.normalise(v),
        }
    }

    /// One Engine.IO / Socket.IO text frame.
    fn parse_text(&mut self, text: &str) -> Vec<FeedEvent> {
        let m = match socketio::decode_eio(text) {
            Some(EioPacket::Open(_)) => {
                return vec![FeedEvent::Reply(Message::Text(socketio::CONNECT.into()))]
            }
            Some(EioPacket::Ping(p)) => {
                return vec![
                    FeedEvent::Reply(Message::Text(socketio::pong(p))),
                    FeedEvent::Heartbeat,
                ]
            }
            Some(EioPacket::Message(m)) => m,
            Some(EioPacket::Close) => return self.server_ended("closed"),
            _ => return Vec::new(),
        };
        let (name, args) = match socketio::decode_sio(m) {
            Some(SioPacket::Connect(_)) => return vec![FeedEvent::AuthOk],
            Some(SioPacket::Disconnect) => return self.server_ended("disconnected"),
            Some(SioPacket::ConnectError(v)) => {
                tracing::warn!(
                    broker = self.cfg.id,
                    "Market data socket refused: {}",
                    socketio::error_message(&v)
                );
                if self.may_renew() {
                    self.token_refused
                        .store(true, std::sync::atomic::Ordering::SeqCst);
                    return vec![FeedEvent::Reply(Message::Close(None))];
                }
                return vec![FeedEvent::AuthFailed(format!(
                    "{} refused the live market data session. Log in to {} again.",
                    self.cfg.name, self.cfg.name
                ))];
            }
            Some(SioPacket::BinaryEvent {
                attachments, name, ..
            }) => {
                if name == "xts-binary-packet" {
                    self.pending_attachments += attachments;
                }
                return Vec::new();
            }
            Some(SioPacket::Event { name, args }) => (name, args),
            _ => return Vec::new(),
        };
        if is_market_event(&name) {
            self.last_data = Some(now_secs());
        }
        let wanted = name.ends_with("-json-full")
            || name.ends_with("-json-partial")
            || name == "message"
            || name == "xts-binary-packet";
        if !wanted {
            return Vec::new();
        }
        args.first()
            .map(|a| self.handle_payload(Some(name.as_str()), a))
            .unwrap_or_default()
    }

    /// The server ended the Engine.IO session (`1`) or the Socket.IO
    /// namespace (`41`) and left the socket open, so no more market data
    /// comes on it (audit appendix item 6). The feed closes the socket:
    /// the server's answer to the close ends the session, and the manager
    /// reconnects with its backoff and subscribes the book again. The
    /// resync flag bounds a server that never answers the close: the
    /// manager's stall watchdog reads it.
    fn server_ended(&self, how: &str) -> Vec<FeedEvent> {
        tracing::warn!(
            broker = self.cfg.id,
            "Market data server {} the session; reconnecting",
            how
        );
        self.resync.store(true, std::sync::atomic::Ordering::SeqCst);
        vec![FeedEvent::Reply(Message::Close(None))]
    }

    /// A binary attachment announced by an `xts-binary-packet` event.
    fn parse_binary(&mut self, data: &[u8]) -> Vec<FeedEvent> {
        if self.pending_attachments == 0 {
            return Vec::new();
        }
        self.pending_attachments -= 1;
        let data = socketio::strip_eio3_prefix(data);
        let decoded = match self.cfg.binary_decoder {
            Some(BinaryDecoder::Jainam) => binary::decode_jainam(data),
            Some(BinaryDecoder::Rmoney) => binary::decode_rmoney(data),
            None => None,
        };
        decoded.map(|v| self.normalise(&v)).unwrap_or_default()
    }

    #[cfg(test)]
    pub(crate) fn insert(&mut self, sub: FeedSubscription) {
        if let Some(k) = Self::key(&sub) {
            self.book.insert(k, sub);
        }
    }
}

#[async_trait]
impl BrokerFeed for XtsFeed {
    fn broker(&self) -> &'static str {
        self.cfg.id
    }

    /// Market-data login (web: on every connect) and the socket address.
    async fn prepare(&mut self) -> std::result::Result<(), PrepareError> {
        self.stop_worker();
        let refused = self
            .token_refused
            .swap(false, std::sync::atomic::Ordering::SeqCst);
        let stale = refused
            .then(|| self.socket.as_ref().map(|(_, t)| t.expose().to_string()))
            .flatten();
        let (session, fresh) = self.connector.session_token(stale).await?;
        self.fresh_login = fresh;
        let base = self
            .connector
            .socket_base
            .as_deref()
            .unwrap_or(&self.connector.base_url);
        let url = socket_url(self.cfg, base, &session.token, &session.user_id);
        self.socket = Some((Secret::new(url), Secret::new(session.token)));
        Ok(())
    }

    fn ws_request(&self) -> Result<WsRequest> {
        let invalid = || {
            tracing::error!(
                broker = self.cfg.id,
                "Market data socket address is invalid"
            );
            AppError::Broker(format!(
                "{} live market data could not be started. Log in to {} again.",
                self.cfg.name, self.cfg.name
            ))
        };
        let (url, _) = self.socket.as_ref().ok_or_else(invalid)?;
        url.expose().into_client_request().map_err(|_| invalid())
    }

    /// XTS answers a stale token with 400 as well as 401 / 403. The trader is
    /// asked to log in only when the feed cannot renew it itself (`on_ended`).
    fn is_auth_failure(&self, http_status: Option<u16>) -> bool {
        http_status.is_some_and(refuses_token) && !self.may_renew()
    }

    /// A refused upgrade is a refused token like a refused connect: renewed
    /// once, then connected again.
    fn on_ended(&mut self, ended: Ended<'_>) -> Reconnect {
        if matches!(ended, Ended::Refused(status) if refuses_token(status)) && self.may_renew() {
            self.token_refused
                .store(true, std::sync::atomic::Ordering::SeqCst);
        }
        Reconnect::Backoff
    }

    fn on_connected(&mut self) -> Vec<Message> {
        self.pending_attachments = 0;
        self.sides.clear();
        while self.snapshots_rx.try_recv().is_ok() {}
        // Web `_on_connect`: silence is measured from the connection.
        self.last_data = Some(now_secs());
        // A new connection subscribes the whole book again.
        self.take_resync();
        Vec::new()
    }

    fn data_stalled(&mut self) -> bool {
        let refused = self.token_refused.load(std::sync::atomic::Ordering::SeqCst);
        if self.take_resync() || refused {
            tracing::warn!(
                broker = self.cfg.id,
                "Market data subscriptions need to be sent again; reconnecting"
            );
            return true;
        }
        if self.renewed_elsewhere() {
            return true;
        }
        let now = now_secs();
        if !self.stalled_at(now) {
            return false;
        }
        tracing::warn!(
            broker = self.cfg.id,
            "No market data for over {} s during an open session; reconnecting",
            DATA_STALL_SECS
        );
        true
    }

    fn awaits_auth_ack(&self) -> bool {
        true
    }

    fn subscribe_frames(&mut self, subs: &[FeedSubscription]) -> Vec<Message> {
        self.remember(subs);
        for c in self.commands(subs, true) {
            self.enqueue(c);
        }
        Vec::new()
    }

    fn unsubscribe_frames(&mut self, subs: &[FeedSubscription]) -> Vec<Message> {
        self.forget(subs);
        for c in self.commands(subs, false) {
            self.enqueue(c);
        }
        Vec::new()
    }

    fn answers_admissions(&self) -> bool {
        true
    }

    fn release_frames(
        &mut self,
        subs: &[FeedSubscription],
    ) -> (Vec<Message>, Option<ReleaseAnswer>) {
        release::frames(self, subs, release::Kind::Release)
    }

    fn admission_frames(
        &mut self,
        subs: &[FeedSubscription],
    ) -> (Vec<Message>, Option<ReleaseAnswer>) {
        release::frames(self, subs, release::Kind::Admission)
    }

    fn resync_frames(
        &mut self,
        subs: &[FeedSubscription],
    ) -> (Vec<Message>, Option<ReleaseAnswer>) {
        release::frames(self, subs, release::Kind::Sync)
    }

    fn mode_upgrade_frames(
        &mut self,
        changes: &[(FeedSubscription, FeedSubscription)],
    ) -> (Vec<Message>, Option<ReleaseAnswer>) {
        release::upgrade_frames(self, changes)
    }

    fn mode_downgrade_frames(
        &mut self,
        changes: &[(FeedSubscription, FeedSubscription)],
    ) -> (Vec<Message>, Option<ReleaseAnswer>) {
        release::downgrade_frames(self, changes)
    }

    fn parse(&mut self, msg: &Message) -> Vec<FeedEvent> {
        let mut out = self.drain_snapshots();
        out.extend(match msg {
            Message::Text(t) => self.parse_text(t),
            Message::Binary(b) => self.parse_binary(b),
            Message::Ping(_) | Message::Pong(_) => vec![FeedEvent::Heartbeat],
            _ => Vec::new(),
        });
        out
    }
}
