//! Loopback relay between the shared `WebSocketManager` and CoinDCX's two
//! Socket.IO v2 (Engine.IO v3) streams (web `streaming/coindcx_websocket.py`).
//!
//! CoinDCX streams spot and futures on `stream.coindcx.com` and options on
//! `options-stream.coindcx.com`, which refuses a handshake without an
//! `Origin`. The manager holds one socket per feed, so the feed's
//! `ws_request` points it at `ws://127.0.0.1:<port>/<random secret>`, and
//! for each manager connection the relay:
//!
//! * opens the main stream at once and the options stream on the first
//!   option channel joined (web `_client_for`);
//! * speaks Engine.IO on both: reads the open packet's `pingInterval` and
//!   `pingTimeout`, sends `2` every interval, and drops a stream silent for
//!   longer than both together (web `_ping_loop`);
//! * sends the relay's `READY` once the main stream's namespace is
//!   connected (`40`), so the manager subscribes only then;
//! * routes each `join` / `leave` frame from the feed by its channel (an
//!   option's `{symbol}.ticker` and `{symbol}.orderbook.25` go to the
//!   options stream), and passes every event (`42[...]`) back down;
//! * keeps the options channels joined and, when the options stream drops,
//!   opens it again after a growing pause (1 s doubling to 60 s) and joins
//!   them again, as the web's options socket does. The main stream ending
//!   ends the session: the manager reconnects and subscribes again;
//! * answers the feed's seed requests ([`SEED_KEY`]) with the REST snapshot
//!   of the instrument (web `_seed`), so a subscriber sees a value before
//!   the first broadcast: a few at a time, the rest in line ([`Seeds`]).
//!
//! Resources: one loopback listener per relay, its accept loop a single
//! task owned by [`StreamRelay`] and aborted on drop; at most one live
//! session, in a `JoinSet` inside that task, replaced only by a connection
//! that completed the handshake on the secret path. A session holds at
//! most two broker sockets and [`MAX_SEEDS`] seed reads, all inside its
//! own task, and closes every socket (bounded) on every exit path.

use crate::brokers::common::relay::{
    self, alive_frame, send_within, UpstreamWs, OPEN_TIMEOUT, READY,
};
use crate::error::{AppError, Result};
use async_trait::async_trait;
use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::collections::{BTreeSet, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpStream;
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::Instant;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::WebSocketStream;

pub const MAIN_URL: &str = "wss://stream.coindcx.com/socket.io/?EIO=3&transport=websocket";
pub const OPTIONS_URL: &str =
    "wss://options-stream.coindcx.com/socket.io/?EIO=3&transport=websocket";
/// The options host refuses a handshake without it (web
/// `OPTIONS_STREAM_ORIGIN`).
pub const OPTIONS_ORIGIN: &str = "https://coindcx.com";
/// The key of a seed request from the feed and of its answer.
pub const SEED_KEY: &str = "openalgo_coindcx_seed";
/// Seed reads one session runs at once; the rest wait in line. Option
/// snapshots share CoinDCX's 10 calls a second with the orders, so a long
/// chain keeps only this many of them ahead of an order in the pacer's queue
/// (more at once would not finish sooner).
pub const MAX_SEEDS: usize = 4;
const MAX_PENDING_HANDSHAKES: usize = 8;
const CLOSE_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_BACKOFF: Duration = Duration::from_secs(60);
/// Engine.IO defaults until the open packet names its own.
const DEFAULT_PING_INTERVAL: Duration = Duration::from_secs(25);
const DEFAULT_PING_TIMEOUT: Duration = Duration::from_secs(20);

/// Where the two streams are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoints {
    pub main: String,
    pub options: String,
    pub origin: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            main: MAIN_URL.into(),
            options: OPTIONS_URL.into(),
            origin: OPTIONS_ORIGIN.into(),
        }
    }
}

/// What the stream of an instrument is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StreamKind {
    Spot,
    Futures,
    Options,
}

/// Reads the REST snapshot a new subscription is seeded with: the fields
/// the feed merges, as the stream would name them, or `None`.
#[async_trait]
pub trait Seeder: Send + Sync + 'static {
    async fn seed(&self, kind: StreamKind, brsymbol: &str) -> Option<Value>;
}

/// Whether a channel lives on the options stream.
pub fn is_option_channel(channel: &str) -> bool {
    channel.ends_with(".ticker") || channel.contains(".orderbook.")
}

/// `join` / `leave` and the channel of a Socket.IO event frame from the
/// feed.
pub fn channel_request(text: &str) -> Option<(String, String)> {
    let v: Value = serde_json::from_str(text.strip_prefix("42")?).ok()?;
    let event = v.get(0)?.as_str()?.to_string();
    let channel = v.get(1)?.get("channelName")?.as_str()?.to_string();
    Some((event, channel))
}

/// A Socket.IO event frame, as the web writes it (`"42" +
/// json.dumps([event, payload])`, Python's spaced separators).
pub fn event_frame(event: &str, channel: &str) -> String {
    format!(
        "42[{}, {{\"channelName\": {}}}]",
        Value::String(event.into()),
        Value::String(channel.into())
    )
}

/// Engine.IO timing of one stream.
#[derive(Debug, Clone, Copy)]
struct Eio {
    interval: Duration,
    timeout: Duration,
    last_recv: Instant,
    next_ping: Instant,
    ready: bool,
}

impl Eio {
    fn new(now: Instant) -> Self {
        Self {
            interval: DEFAULT_PING_INTERVAL,
            timeout: DEFAULT_PING_TIMEOUT,
            last_recv: now,
            next_ping: now + DEFAULT_PING_INTERVAL,
            ready: false,
        }
    }

    fn silent(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.last_recv) > self.interval + self.timeout
    }
}

/// What one stream frame is.
#[derive(Debug, PartialEq)]
pub enum Packet {
    /// `0{...}`: the open packet, with its ping interval and timeout.
    Open(Option<(Duration, Duration)>),
    /// `40`: the namespace is connected.
    Connected,
    /// `42[...]`: an event for the feed.
    Event,
    /// `3` (a pong) or anything else: a sign of life only.
    Other,
}

pub fn packet(text: &str) -> Packet {
    if let Some(rest) = text.strip_prefix('0') {
        let v: Option<Value> = serde_json::from_str(rest).ok();
        let ms = |k: &str| {
            v.as_ref()
                .and_then(|v| v.get(k))
                .and_then(Value::as_f64)
                .filter(|x| x.is_finite() && *x > 0.0)
                .map(|x| Duration::from_millis(x as u64))
        };
        return Packet::Open(ms("pingInterval").zip(ms("pingTimeout")));
    }
    if text == "40" {
        Packet::Connected
    } else if text.starts_with("42") {
        Packet::Event
    } else {
        Packet::Other
    }
}

/// A running relay. Dropping it stops the listener and any live session.
pub struct StreamRelay {
    url: String,
    task: JoinHandle<()>,
}

impl StreamRelay {
    /// Bind `127.0.0.1:0` and start accepting (needs a tokio runtime).
    pub fn start(ends: Endpoints, seeder: Arc<dyn Seeder>) -> Result<Self> {
        let setup = |e: std::io::Error| {
            AppError::Internal(format!("Feed relay could not open a local port: {}", e))
        };
        let std_listener = std::net::TcpListener::bind("127.0.0.1:0").map_err(setup)?;
        std_listener.set_nonblocking(true).map_err(setup)?;
        let port = std_listener.local_addr().map_err(setup)?.port();
        let handle = tokio::runtime::Handle::try_current()
            .map_err(|_| AppError::Internal("Feed relay needs the async runtime".into()))?;
        let listener = {
            let _guard = handle.enter();
            tokio::net::TcpListener::from_std(std_listener).map_err(setup)?
        };
        let path = format!("/{}", hex::encode(rand::random::<[u8; 16]>()));
        let task = handle.spawn(accept_loop(listener, path.clone(), ends, seeder));
        Ok(Self {
            url: format!("ws://127.0.0.1:{}{}", port, path),
            task,
        })
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn is_running(&self) -> bool {
        !self.task.is_finished()
    }
}

impl Drop for StreamRelay {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Start the relay on first use and hand back its URL.
pub fn ensure_started(
    slot: &parking_lot::Mutex<Option<StreamRelay>>,
    ends: &Endpoints,
    seeder: &Arc<dyn Seeder>,
) -> Result<String> {
    let mut guard = slot.lock();
    if let Some(r) = guard.as_ref().filter(|r| r.is_running()) {
        return Ok(r.url().to_string());
    }
    let r = StreamRelay::start(ends.clone(), seeder.clone())?;
    let url = r.url().to_string();
    *guard = Some(r);
    Ok(url)
}

async fn accept_loop(
    listener: tokio::net::TcpListener,
    path: String,
    ends: Endpoints,
    seeder: Arc<dyn Seeder>,
) {
    let mut sessions: JoinSet<()> = JoinSet::new();
    let mut pending: JoinSet<Option<WebSocketStream<TcpStream>>> = JoinSet::new();
    loop {
        tokio::select! {
            accepted = listener.accept() => match accepted {
                Ok((tcp, _)) => {
                    if pending.len() < MAX_PENDING_HANDSHAKES {
                        pending.spawn(relay::handshake(tcp, path.clone()));
                    }
                }
                Err(e) => {
                    tracing::warn!(broker = "coindcx", "Feed relay accept failed: {}", e);
                    tokio::time::sleep(Duration::from_millis(200)).await;
                }
            },
            Some(done) = pending.join_next(), if !pending.is_empty() => {
                if let Ok(Some(down)) = done {
                    sessions.abort_all();
                    while sessions.try_join_next().is_some() {}
                    sessions.spawn(serve(down, ends.clone(), seeder.clone()));
                }
            }
            Some(_) = sessions.join_next(), if !sessions.is_empty() => {}
        }
    }
}

/// Open one stream within the relay's open budget; `origin` for the
/// options host.
async fn open(url: &str, origin: Option<&str>) -> Option<UpstreamWs> {
    let mut req = url.into_client_request().ok()?;
    if let Some(o) = origin {
        req.headers_mut().insert("Origin", o.parse().ok()?);
    }
    match tokio::time::timeout(OPEN_TIMEOUT, tokio_tungstenite::connect_async(req)).await {
        Ok(Ok((ws, _))) => Some(ws),
        Ok(Err(e)) => {
            tracing::warn!(
                broker = "coindcx",
                "CoinDCX stream could not connect: {}",
                e
            );
            None
        }
        Err(_) => {
            tracing::warn!(broker = "coindcx", "CoinDCX stream connect timed out");
            None
        }
    }
}

type Writer = SplitSink<UpstreamWs, Message>;
type Reader = SplitStream<UpstreamWs>;
type Opening = Pin<Box<dyn Future<Output = Option<UpstreamWs>> + Send>>;

async fn next_of(r: &mut Option<Reader>) -> Option<std::result::Result<Message, ()>> {
    match r {
        Some(r) => r.next().await.map(|m| m.map_err(|_| ())),
        None => std::future::pending().await,
    }
}

async fn finish(f: &mut Option<Opening>) -> Option<UpstreamWs> {
    match f {
        Some(f) => f.await,
        None => std::future::pending().await,
    }
}

async fn close_writer(w: &mut Writer) {
    let _ = tokio::time::timeout(CLOSE_TIMEOUT, w.close()).await;
}

/// The options stream of one session.
struct Options {
    ends: Endpoints,
    channels: BTreeSet<String>,
    writer: Option<Writer>,
    reader: Option<Reader>,
    eio: Eio,
    opening: Option<Opening>,
    retry_at: Option<Instant>,
    backoff: Duration,
}

impl Options {
    fn new(ends: Endpoints) -> Self {
        Self {
            ends,
            channels: BTreeSet::new(),
            writer: None,
            reader: None,
            eio: Eio::new(Instant::now()),
            opening: None,
            retry_at: None,
            backoff: Duration::from_secs(1),
        }
    }

    fn start_opening(&mut self) {
        if self.writer.is_none() && self.opening.is_none() && self.retry_at.is_none() {
            let (url, origin) = (self.ends.options.clone(), self.ends.origin.clone());
            self.opening = Some(Box::pin(async move { open(&url, Some(&origin)).await }));
        }
    }

    /// A join or leave from the feed for an options channel.
    async fn request(&mut self, event: &str, channel: &str) {
        match event {
            "join" => {
                self.channels.insert(channel.to_string());
            }
            "leave" => {
                self.channels.remove(channel);
            }
            _ => return,
        }
        if let (Some(w), true) = (self.writer.as_mut(), self.eio.ready) {
            if !send_within(w, vec![Message::Text(event_frame(event, channel))]).await {
                self.dropped().await;
            }
        } else if event == "join" {
            self.start_opening();
        }
    }

    fn opened(&mut self, ws: Option<UpstreamWs>) {
        self.opening = None;
        match ws {
            Some(ws) => {
                let (w, r) = ws.split();
                self.writer = Some(w);
                self.reader = Some(r);
                self.eio = Eio::new(Instant::now());
            }
            None => self.wait_to_retry(),
        }
    }

    fn wait_to_retry(&mut self) {
        tracing::warn!(
            broker = "coindcx",
            "CoinDCX options stream closed; reconnecting in {}s",
            self.backoff.as_secs()
        );
        self.retry_at = Some(Instant::now() + self.backoff);
        self.backoff = (self.backoff * 2).min(MAX_BACKOFF);
    }

    async fn dropped(&mut self) {
        if let Some(mut w) = self.writer.take() {
            close_writer(&mut w).await;
        }
        self.reader = None;
        self.eio.ready = false;
        self.wait_to_retry();
    }

    /// The namespace is connected: join every channel again (web replays
    /// its registry after every reconnect).
    async fn connected(&mut self) -> bool {
        self.eio.ready = true;
        self.backoff = Duration::from_secs(1);
        let frames: Vec<Message> = self
            .channels
            .iter()
            .map(|c| Message::Text(event_frame("join", c)))
            .collect();
        match self.writer.as_mut() {
            Some(w) => send_within(w, frames).await,
            None => true,
        }
    }

    fn retry_due(&mut self, now: Instant) {
        if self.retry_at.is_some_and(|t| t <= now) {
            self.retry_at = None;
            if !self.channels.is_empty() {
                self.start_opening();
            }
        }
    }
}

/// One frame from a stream: what to pass to the feed. `Err` when the
/// stream must be dropped.
fn on_stream_frame(eio: &mut Eio, m: Message, now: Instant) -> (Vec<Message>, bool) {
    eio.last_recv = now;
    let Message::Text(t) = m else {
        return (vec![alive_frame()], false);
    };
    match packet(&t) {
        Packet::Open(timing) => {
            if let Some((i, to)) = timing {
                eio.interval = i;
                eio.timeout = to;
            }
            eio.next_ping = now + eio.interval;
            (vec![alive_frame()], false)
        }
        Packet::Connected => (Vec::new(), !eio.ready),
        Packet::Event => (vec![Message::Text(t)], false),
        Packet::Other => (vec![alive_frame()], false),
    }
}

/// What the feed asks of the seed line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SeedAsk {
    /// Read this instrument's snapshot.
    Read(StreamKind, String),
    /// Its last subscriber left: do not read it if it is still waiting.
    Drop(StreamKind, String),
}

/// A seed request from the feed.
pub fn seed_request(text: &str) -> Option<SeedAsk> {
    if !text.starts_with("{\"openalgo_coindcx_seed\"") {
        return None;
    }
    let v: Value = serde_json::from_str(text).ok()?;
    let req = v.get(SEED_KEY)?;
    let kind: StreamKind = serde_json::from_value(req.get("kind")?.clone()).ok()?;
    let brsymbol = req.get("brsymbol")?.as_str()?.to_string();
    Some(if req.get("drop").is_some() {
        SeedAsk::Drop(kind, brsymbol)
    } else {
        SeedAsk::Read(kind, brsymbol)
    })
}

/// The seed request frame the feed sends.
pub fn seed_request_frame(kind: StreamKind, brsymbol: &str) -> Message {
    Message::Text(json!({SEED_KEY: {"kind": kind, "brsymbol": brsymbol}}).to_string())
}

/// The frame that takes a seed request back.
pub fn seed_drop_frame(kind: StreamKind, brsymbol: &str) -> Message {
    Message::Text(json!({SEED_KEY: {"kind": kind, "brsymbol": brsymbol, "drop": true}}).to_string())
}

/// One session's seed reads: at most [`MAX_SEEDS`] running, the rest in line
/// in the order asked, each instrument once.
struct Seeds {
    seeder: Arc<dyn Seeder>,
    running: JoinSet<Option<Message>>,
    waiting: VecDeque<(StreamKind, String)>,
}

impl Seeds {
    fn new(seeder: Arc<dyn Seeder>) -> Self {
        Self {
            seeder,
            running: JoinSet::new(),
            waiting: VecDeque::new(),
        }
    }

    fn take(&mut self, ask: SeedAsk) {
        match ask {
            SeedAsk::Read(kind, brsymbol) => {
                let one = (kind, brsymbol);
                if !self.waiting.contains(&one) {
                    self.waiting.push_back(one);
                }
                self.fill();
            }
            SeedAsk::Drop(kind, brsymbol) => {
                self.waiting.retain(|(k, b)| *k != kind || *b != brsymbol);
            }
        }
    }

    fn fill(&mut self) {
        while self.running.len() < MAX_SEEDS {
            let Some((kind, brsymbol)) = self.waiting.pop_front() else {
                return;
            };
            let seeder = self.seeder.clone();
            self.running.spawn(async move {
                let fields = seeder.seed(kind, &brsymbol).await?;
                Some(Message::Text(
                    json!({SEED_KEY: {
                        "kind": kind, "brsymbol": brsymbol, "fields": fields,
                    }})
                    .to_string(),
                ))
            });
        }
    }

    /// The next read to finish, with its answer when it had one; the next in
    /// line then starts. Never resolves while none is running.
    async fn finished(&mut self) -> Option<Message> {
        match self.running.join_next().await {
            Some(done) => {
                self.fill();
                done.ok().flatten()
            }
            None => std::future::pending().await,
        }
    }
}

async fn serve(down: WebSocketStream<TcpStream>, ends: Endpoints, seeder: Arc<dyn Seeder>) {
    let (mut dw, mut dr) = down.split();
    let Some(main) = open(&ends.main, None).await else {
        let _ = tokio::time::timeout(CLOSE_TIMEOUT, dw.close()).await;
        return;
    };
    let (mut mw, mut mr) = main.split();
    let mut eio = Eio::new(Instant::now());
    let mut opts = Options::new(ends);
    let mut seeds = Seeds::new(seeder);
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    let mut ok = true;
    while ok {
        tokio::select! {
            m = dr.next() => match m {
                Some(Ok(Message::Text(t))) => {
                    if let Some(ask) = seed_request(&t) {
                        seeds.take(ask);
                    } else if let Some((event, channel)) = channel_request(&t) {
                        if is_option_channel(&channel) {
                            opts.request(&event, &channel).await;
                        } else {
                            ok = send_within(&mut mw, vec![Message::Text(event_frame(&event, &channel))]).await;
                        }
                    }
                }
                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                Some(Ok(_)) => {}
            },
            m = mr.next() => match m {
                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                Some(Ok(m)) => {
                    let (mut frames, connected) = on_stream_frame(&mut eio, m, Instant::now());
                    if connected {
                        eio.ready = true;
                        frames.insert(0, Message::Text(READY.into()));
                    }
                    ok = frames.is_empty() || send_within(&mut dw, frames).await;
                }
            },
            m = next_of(&mut opts.reader) => match m {
                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => opts.dropped().await,
                Some(Ok(m)) => {
                    let (frames, connected) = on_stream_frame(&mut opts.eio, m, Instant::now());
                    if connected && !opts.connected().await {
                        opts.dropped().await;
                    }
                    ok = frames.is_empty() || send_within(&mut dw, frames).await;
                }
            },
            ws = finish(&mut opts.opening) => opts.opened(ws),
            answer = seeds.finished() => {
                if let Some(frame) = answer {
                    ok = send_within(&mut dw, vec![frame]).await;
                }
            }
            _ = tick.tick() => {
                let now = Instant::now();
                if eio.silent(now) {
                    tracing::warn!(broker = "coindcx", "CoinDCX stream went silent; reconnecting");
                    break;
                }
                if now >= eio.next_ping {
                    eio.next_ping = now + eio.interval;
                    ok = send_within(&mut mw, vec![Message::Text("2".into())]).await;
                }
                if opts.writer.is_some() && opts.eio.silent(now) {
                    opts.dropped().await;
                } else if now >= opts.eio.next_ping {
                    opts.eio.next_ping = now + opts.eio.interval;
                    if let Some(w) = opts.writer.as_mut() {
                        if !send_within(w, vec![Message::Text("2".into())]).await {
                            opts.dropped().await;
                        }
                    }
                }
                opts.retry_due(now);
            }
        }
    }
    drop(seeds); // aborts the reads still running
    if let Some(mut w) = opts.writer.take() {
        close_writer(&mut w).await;
    }
    close_writer(&mut mw).await;
    let _ = tokio::time::timeout(CLOSE_TIMEOUT, dw.close()).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_are_written_as_the_web_writes_them() {
        assert_eq!(
            event_frame("join", "B-BTC_USDT@orderbook@10-futures"),
            r#"42["join", {"channelName": "B-BTC_USDT@orderbook@10-futures"}]"#
        );
        assert_eq!(
            channel_request(&event_frame("leave", "currentPrices@spot@1s")),
            Some(("leave".into(), "currentPrices@spot@1s".into()))
        );
        assert_eq!(channel_request("2"), None);
    }

    #[test]
    fn option_channels_go_to_the_options_stream() {
        assert!(is_option_channel("BTC-17DEC26-44250-C-USDT.ticker"));
        assert!(is_option_channel("BTC-17DEC26-44250-C-USDT.orderbook.25"));
        assert!(!is_option_channel("currentPrices@futures@rt"));
        assert!(!is_option_channel("B-BTC_USDT@orderbook@10-futures"));
        assert!(!is_option_channel("I-BTC_INR@orderbook@20"));
    }

    #[test]
    fn engine_io_packets() {
        assert_eq!(
            packet(r#"0{"sid":"x","pingInterval":25000,"pingTimeout":5000}"#),
            Packet::Open(Some((Duration::from_secs(25), Duration::from_secs(5))))
        );
        assert_eq!(packet("0{}"), Packet::Open(None));
        assert_eq!(packet("40"), Packet::Connected);
        assert_eq!(packet(r#"42["ticker",{}]"#), Packet::Event);
        assert_eq!(packet("3"), Packet::Other);
    }

    #[test]
    fn seed_requests_round_trip() {
        let Message::Text(t) = seed_request_frame(StreamKind::Options, "BTC-X-C-USDT") else {
            panic!("text frame");
        };
        assert_eq!(
            seed_request(&t),
            Some(SeedAsk::Read(StreamKind::Options, "BTC-X-C-USDT".into()))
        );
        let Message::Text(t) = seed_drop_frame(StreamKind::Spot, "BTCINR") else {
            panic!("text frame");
        };
        assert_eq!(
            seed_request(&t),
            Some(SeedAsk::Drop(StreamKind::Spot, "BTCINR".into()))
        );
        assert_eq!(seed_request(r#"42["join", {}]"#), None);
    }

    /// Reads that end only when the test says so, and which were started.
    struct Gate {
        started: parking_lot::Mutex<Vec<String>>,
        open: tokio::sync::Semaphore,
    }

    #[async_trait]
    impl Seeder for Gate {
        async fn seed(&self, _: StreamKind, brsymbol: &str) -> Option<Value> {
            self.started.lock().push(brsymbol.to_string());
            self.open.acquire().await.ok()?.forget();
            // One instrument CoinDCX does not answer for.
            (brsymbol != "OPT7").then(|| json!({"ltp": 1.0}))
        }
    }

    async fn next_text(ws: &mut (impl futures_util::Stream<Item = WsItem> + Unpin)) -> String {
        loop {
            match tokio::time::timeout(Duration::from_secs(10), ws.next()).await {
                Ok(Some(Ok(Message::Text(t)))) => return t,
                Ok(Some(Ok(_))) => {}
                other => panic!("the relay went quiet: {:?}", other),
            }
        }
    }

    type WsItem = std::result::Result<Message, tokio_tungstenite::tungstenite::Error>;

    /// Every snapshot asked for is read, a few at a time: an option chain
    /// asks for more than are read at once, and those past the limit had
    /// been dropped, so their quotes stayed empty until a trade. One taken
    /// back while it waits is not read.
    #[tokio::test]
    async fn every_snapshot_asked_for_is_read_in_turn() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let main = format!("ws://{}", listener.local_addr().unwrap());
        let coindcx = tokio::spawn(async move {
            let (tcp, _) = listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
            ws.send(Message::Text("40".into())).await.unwrap();
            while ws.next().await.is_some() {}
        });
        let gate = Arc::new(Gate {
            started: parking_lot::Mutex::new(Vec::new()),
            open: tokio::sync::Semaphore::new(0),
        });
        let ends = Endpoints {
            main,
            ..Endpoints::default()
        };
        let relay = StreamRelay::start(ends, gate.clone()).unwrap();
        let (mut feed, _) = tokio_tungstenite::connect_async(relay.url()).await.unwrap();
        assert_eq!(next_text(&mut feed).await, READY);

        let asked = 60;
        for i in 0..asked {
            let ask = seed_request_frame(StreamKind::Options, &format!("OPT{}", i));
            feed.send(ask.clone()).await.unwrap();
            feed.send(ask).await.unwrap(); // asked twice, read once
        }
        feed.send(seed_drop_frame(StreamKind::Options, "OPT59"))
            .await
            .unwrap();
        // The relay has taken every request once a marker's read has begun.
        let running = || gate.started.lock().len();
        for _ in 0..500 {
            if running() == MAX_SEEDS {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(running(), MAX_SEEDS, "only a few at once");

        gate.open.add_permits(asked * 2);
        let mut answered = BTreeSet::new();
        // Each once, but the one with no answer, the one taken back, and the
        // first ones asked again while they were already being read.
        while answered.len() < asked - 2 {
            let v: Value = serde_json::from_str(&next_text(&mut feed).await).unwrap();
            assert_eq!(v[SEED_KEY]["fields"]["ltp"], 1.0);
            answered.insert(v[SEED_KEY]["brsymbol"].as_str().unwrap().to_string());
        }
        assert!(!answered.contains("OPT7") && !answered.contains("OPT59"));
        let started = gate.started.lock().clone();
        assert!(!started.contains(&"OPT59".to_string()));
        assert!(started.contains(&"OPT7".to_string()));
        assert!(started.len() <= asked - 1 + MAX_SEEDS, "{}", started.len());
        coindcx.abort();
    }

    #[tokio::test(start_paused = true)]
    async fn a_stream_is_silent_after_interval_and_timeout() {
        let now = Instant::now();
        let e = Eio::new(now);
        assert!(!e.silent(now + Duration::from_secs(45)));
        assert!(e.silent(now + Duration::from_secs(46)));
    }
}
