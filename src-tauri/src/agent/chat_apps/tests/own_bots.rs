//! Slack and Discord as one fake on this computer: both HTTP APIs, and the
//! socket each app has OpenAlgo open. What OpenAlgo asked is kept, and the
//! test plays what the app sends.

use super::telegram_kit::settled;
use crate::agent::chat::tests::{harness, within, Harness};
use crate::agent::chat_apps::connect::{self, Outside};
use crate::agent::chat_apps::store::{self, Account};
use crate::agent::testing::Reply;
use crate::messaging::channels::ChannelName;
use crate::websocket::handshake;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, State};
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router};
use futures_util::{SinkExt, StreamExt};
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, watch, Notify};
use tokio::task::{JoinHandle, JoinSet};
use tokio_tungstenite::tungstenite::handshake::server as handshaking;
use tokio_tungstenite::tungstenite::protocol::{frame::coding::CloseCode, CloseFrame};
use tokio_tungstenite::tungstenite::Message;

/// The app-level token and the bot token of the trader's Slack app, and the
/// bot token of another one.
pub(crate) const APP_TOKEN: &str = "xapp-TEST-TOKEN-ONE";
pub(crate) const BOT_TOKEN: &str = "xoxb-TEST-TOKEN-ONE";
pub(crate) const ANOTHER_BOT_TOKEN: &str = "xoxb-TEST-TOKEN-TWO";

/// Discord's ids: the trader's bot and its application, the trader, somebody
/// else, and a server with two channels.
pub(crate) const BOT: &str = "100000000000000001";
pub(crate) const APPLICATION: &str = "200000000000000001";
pub(crate) const TRADER: &str = "300000000000000001";
pub(crate) const STRANGER: &str = "300000000000000002";
pub(crate) const SERVER: &str = "400000000000000001";
pub(crate) const PICKED: &str = "500000000000000001";
pub(crate) const ANOTHER_CHANNEL: &str = "500000000000000002";
pub(crate) const DIRECT: &str = "600000000000000001";

/// A Discord bot token, put together here so that no scan takes it for one.
pub(crate) fn discord_token(of: &str) -> String {
    ["TEST".repeat(6), "TEST01".into(), of.repeat(6)].join(".")
}

/// Something OpenAlgo asked over HTTP.
#[derive(Debug, Clone)]
pub(crate) struct Asked {
    /// `POST /slack/chat.postMessage`.
    pub what: String,
    /// The `Authorization` header.
    pub with: String,
    pub body: Value,
}

#[derive(Default)]
pub(crate) struct Fake {
    asked: Mutex<Vec<Asked>>,
    /// Other answers than the usual one, for what is asked next.
    answers: Mutex<HashMap<String, VecDeque<(u16, Value)>>>,
    /// How long the app asks for a pause in its next answer, in seconds.
    pauses: Mutex<HashMap<String, String>>,
    /// An answer that waits until the test lets it go.
    waits: Mutex<HashMap<String, Arc<Notify>>>,
    /// What OpenAlgo sent over its sockets.
    frames: Mutex<Vec<Value>>,
    newest: Mutex<Option<mpsc::UnboundedSender<Message>>>,
    socket: Mutex<String>,
    /// Where it takes what is asked and the files.
    base: Mutex<String>,
    /// A heartbeat of Discord's is not taken.
    pub deaf: AtomicBool,
    /// How often Discord wants one, in milliseconds; 0 is its usual time.
    pub beats_every: Mutex<u64>,
    changed: watch::Sender<u64>,
    opened: watch::Sender<usize>,
    closed: watch::Sender<usize>,
}

impl Fake {
    fn note(&self) {
        self.changed.send_modify(|n| *n += 1);
    }

    /// Answer `what` with this, the next time it is asked.
    pub fn next(&self, what: &str, status: u16, answer: Value) {
        let mut answers = self.answers.lock();
        let those = answers.entry(what.into()).or_default();
        those.push_back((status, answer));
    }

    /// Refuse `what` the next time, and ask for a pause of so many seconds.
    pub fn pauses(&self, what: &str, seconds: &str) {
        self.pauses.lock().insert(what.into(), seconds.into());
    }

    /// The answers to `what` wait from now on, until this is notified.
    pub fn holds(&self, what: &str) -> Arc<Notify> {
        let held = Arc::new(Notify::new());
        self.waits.lock().insert(what.into(), held.clone());
        held
    }

    /// Everything that was asked, in order.
    pub fn all(&self) -> Vec<Asked> {
        self.asked.lock().clone()
    }

    /// What was asked of `what`, in order.
    pub fn of(&self, what: &str) -> Vec<Asked> {
        let asked = self.asked.lock();
        asked.iter().filter(|a| a.what == what).cloned().collect()
    }

    /// The bodies of the first `n` times `what` was asked, once it was.
    pub async fn asked(&self, what: &str, n: usize) -> Vec<Value> {
        let mut changed = self.changed.subscribe();
        let enough = changed.wait_for(|_| self.of(what).len() >= n);
        within(&format!("{} {}", what, n), enough).await.unwrap();
        self.of(what).into_iter().map(|a| a.body).collect()
    }

    pub fn frames(&self) -> Vec<Value> {
        self.frames.lock().clone()
    }

    /// The frames OpenAlgo sent that are `right`, once there are `n`.
    pub async fn heard(&self, n: usize, right: impl Fn(&Value) -> bool) -> Vec<Value> {
        let mut changed = self.changed.subscribe();
        let those = || {
            let frames = self.frames.lock();
            let those: Vec<Value> = frames.iter().filter(|f| right(f)).cloned().collect();
            those
        };
        let enough = changed.wait_for(|_| those().len() >= n);
        within("a frame from OpenAlgo", enough).await.unwrap();
        those()
    }

    fn put(&self, message: Message) {
        let newest = self.newest.lock();
        let _ = newest.as_ref().expect("a socket is open").send(message);
    }

    /// The app sends this over the newest socket.
    pub fn sends(&self, frame: &Value) {
        self.put(Message::Text(frame.to_string()));
    }

    /// The app closes the newest socket with `code`.
    pub fn hangs_up(&self, code: u16) {
        self.put(Message::Close(Some(CloseFrame {
            code: CloseCode::from(code),
            reason: "".into(),
        })));
    }

    pub async fn opened(&self, n: usize) {
        let mut opened = self.opened.subscribe();
        let enough = opened.wait_for(|opened| *opened >= n);
        within(&format!("socket {}", n), enough).await.unwrap();
    }

    /// How many sockets were opened, and how many of them are over.
    pub fn sockets(&self) -> (usize, usize) {
        (*self.opened.borrow(), *self.closed.borrow())
    }

    /// Every socket but `left` is over.
    pub async fn sockets_left(&self, left: usize) {
        let mut closed = self.closed.subscribe();
        let enough = closed.wait_for(|closed| *self.opened.borrow() - *closed == left);
        within("the sockets to close", enough).await.unwrap();
    }

    /// Where Slack takes the bytes of a file.
    pub fn file_place(&self) -> String {
        format!("{}{}", self.base.lock(), SLACK_PLACE)
    }

    /// What each app answers when nothing else was said.
    fn usual(&self, what: &str, with: &str) -> (u16, Value) {
        match what {
            "POST /slack/auth.test" => {
                let another = with.ends_with(ANOTHER_BOT_TOKEN);
                let bot = if another { "UOTHER" } else { "UBOT" };
                let whose = json!({
                    "ok": true, "user_id": bot, "user": "openalgo", "team": "Desk", "team_id": "T1",
                });
                (200, whose)
            }
            "POST /slack/apps.connections.open" => {
                let url = self.socket.lock().clone();
                (200, json!({"ok": true, "url": format!("{}/slack", url)}))
            }
            "POST /slack/users.info" => {
                let profile = json!({"display_name": "", "real_name": "asha"});
                (200, json!({"ok": true, "user": {"profile": profile}}))
            }
            "GET /discord/users/@me" => {
                let another = with.ends_with(&discord_token("OTHER"));
                let id = if another { "100000000000000002" } else { BOT };
                (200, json!({"id": id, "username": "openalgo"}))
            }
            "GET /discord/applications/@me" => (200, json!({"id": APPLICATION})),
            "POST /slack/files.getUploadURLExternal" => {
                let place = self.file_place();
                (
                    200,
                    json!({"ok": true, "upload_url": place, "file_id": "F1"}),
                )
            }
            slack if slack.starts_with("POST /slack/") => (200, json!({"ok": true, "ts": "1.5"})),
            _ => (200, json!({"id": "700000000000000001"})),
        }
    }
}

async fn answer(
    State(fake): State<Arc<Fake>>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let what = format!("{} {}", method, uri.path());
    let with = headers.get("authorization").map(|v| v.to_str().unwrap());
    let with = with.unwrap_or_default().to_string();
    let text = String::from_utf8_lossy(&body).to_string();
    let body = serde_json::from_str(&text).unwrap_or(Value::String(text));
    let asked = Asked {
        what: what.clone(),
        with: with.clone(),
        body,
    };
    fake.asked.lock().push(asked);
    fake.note();
    let held = fake.waits.lock().get(&what).cloned();
    if let Some(held) = held {
        held.notified().await;
    }
    if let Some(pause) = fake.pauses.lock().remove(&what) {
        let too_many = StatusCode::TOO_MANY_REQUESTS;
        return (too_many, [("retry-after", pause)], Json(json!({}))).into_response();
    }
    let other = fake
        .answers
        .lock()
        .get_mut(&what)
        .and_then(VecDeque::pop_front);
    let (status, answer) = other.unwrap_or_else(|| fake.usual(&what, &with));
    (StatusCode::from_u16(status).unwrap(), Json(answer)).into_response()
}

/// One socket, from its first frame to its end.
async fn serve(fake: Arc<Fake>, tcp: TcpStream) {
    let mut path = String::new();
    let read_path = handshake::check(|req: &handshaking::Request, res: handshaking::Response| {
        path = req.uri().path().to_string();
        Ok(res)
    });
    let Ok(ws) = tokio_tungstenite::accept_hdr_async(tcp, read_path).await else {
        return;
    };
    let (mut out, mut read) = ws.split();
    let (to_send, mut waiting) = mpsc::unbounded_channel();
    let first = match path.as_str() {
        "/slack" => json!({"type": "hello"}),
        _ => {
            let every = match *fake.beats_every.lock() {
                0 => 41_250,
                every => every,
            };
            json!({"op": 10, "d": {"heartbeat_interval": every}})
        }
    };
    let _ = to_send.send(Message::Text(first.to_string()));
    // A newer socket takes its place as the one the app sends over, and this
    // one stays open.
    let _stays_open = to_send.clone();
    *fake.newest.lock() = Some(to_send);
    fake.opened.send_modify(|n| *n += 1);
    loop {
        tokio::select! {
            message = waiting.recv() => {
                let Some(message) = message else { break };
                if out.send(message).await.is_err() { break }
            }
            message = read.next() => match message {
                Some(Ok(Message::Text(text))) => {
                    let frame: Value = serde_json::from_str(&text).unwrap();
                    let reply = match frame["op"].as_u64() {
                        Some(2) => Some(json!({"op": 0, "t": "READY", "s": 1, "d": {}})),
                        Some(1) if !fake.deaf.load(Ordering::SeqCst) => Some(json!({"op": 11})),
                        _ => None,
                    };
                    fake.frames.lock().push(frame);
                    fake.note();
                    if let Some(reply) = reply {
                        let _ = out.send(Message::Text(reply.to_string())).await;
                    }
                }
                Some(Ok(Message::Close(_)) | Err(_)) | None => break,
                Some(Ok(_)) => {}
            }
        }
    }
    fake.closed.send_modify(|n| *n += 1);
}

/// A signed-in trader, and both apps.
pub(crate) struct OwnBots {
    pub h: Harness,
    pub fake: Arc<Fake>,
    ids: AtomicU64,
    servers: [JoinHandle<()>; 2],
}

impl Drop for OwnBots {
    fn drop(&mut self) {
        self.servers.iter().for_each(JoinHandle::abort);
    }
}

impl OwnBots {
    /// Nothing is connected yet; the trader's model answers `script`.
    pub async fn new(script: Vec<Reply>) -> OwnBots {
        let h = harness(script).await;
        let fake = Arc::new(Fake::default());
        let apps = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let sockets = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", apps.local_addr().unwrap());
        let socket = format!("ws://{}", sockets.local_addr().unwrap());
        *fake.socket.lock() = socket.clone();
        *fake.base.lock() = base.clone();
        let routes = Router::new()
            .fallback(answer)
            .layer(DefaultBodyLimit::disable())
            .with_state(fake.clone());
        let http = tokio::spawn(async move {
            let _ = axum::serve(apps, routes).await;
        });
        let me = fake.clone();
        let accepting = tokio::spawn(async move {
            let mut open = JoinSet::new();
            while let Ok((tcp, _)) = sockets.accept().await {
                open.spawn(serve(me.clone(), tcp));
            }
        });
        h.ctx()
            .agent
            .chat_apps()
            .connections()
            .set_outside(Outside {
                slack_api: format!("{}/slack", base),
                slack_replies: format!("{}/replies/", base),
                slack_socket: ("ws", &["127.0.0.1"]),
                slack_files: ("http", &["127.0.0.1"]),
                discord_api: format!("{}/discord", base),
                discord_gateway: format!("{}/discord", socket),
                first_wait: Duration::from_millis(50),
            });
        OwnBots {
            h,
            fake,
            ids: AtomicU64::new(1),
            servers: [http, accepting],
        }
    }

    pub async fn put(&self, app: &str, body: Value) -> (StatusCode, Value) {
        self.h.json("PUT", &one(app), Some(body)).await
    }

    /// The trader connects `app` on the settings page.
    pub async fn connect(&self, app: &str) {
        let (s, v) = self.put(app, tokens(app)).await;
        assert_eq!(s, StatusCode::OK, "{}", v);
        self.connected(app).await;
    }

    /// How `app` stands, as the settings page shows it.
    pub async fn standing(&self, app: &str) -> Value {
        let app = ChannelName::parse(app).unwrap();
        let read = self.h.ctx().blocking(move |ctx| {
            let conn = ctx.sqlite.conn()?;
            connect::standing(ctx, &conn, app)
        });
        read.await.unwrap()
    }

    pub async fn connected(&self, app: &str) {
        let connected = async {
            while self.standing(app).await["connected"] != true {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        within("the app to be connected", connected).await;
    }

    /// What the settings page reads.
    pub async fn listed(&self) -> Value {
        let (s, v) = self.h.json("GET", "/agent/api/channels", None).await;
        assert_eq!(s, StatusCode::OK, "{}", v);
        v["data"].clone()
    }

    pub async fn pairings(&self) -> Vec<Value> {
        self.listed().await["channels"].as_array().unwrap().clone()
    }

    pub async fn code(&self, app: &str) -> String {
        let path = format!("/agent/api/channels/{}/code", app);
        let (s, made) = self.h.json("POST", &path, None).await;
        assert_eq!(s, StatusCode::OK, "{}", made);
        made["data"]["code"].as_str().unwrap().to_string()
    }

    pub async fn switch(&self, app: &str, to: Value) {
        let path = format!("/agent/api/channels/{}", app);
        let (s, v) = self.h.json("PATCH", &path, Some(to)).await;
        assert_eq!(s, StatusCode::OK, "{}", v);
    }

    /// The trader sends Slack's bot a code in their direct message.
    pub async fn pair_slack(&self) {
        let code = self.code("slack").await;
        let told = self.fake.of(SLACK_SAYS).len();
        self.says_in_slack(&format!("pair {}", code)).await;
        let told = self.fake.asked(SLACK_SAYS, told + 1).await.pop().unwrap();
        let text = told["text"].as_str().unwrap();
        assert!(
            text.starts_with("Paired with OpenAlgo as trader."),
            "{}",
            text
        );
    }

    /// The trader sends Discord's bot a code in their direct message.
    pub async fn pair_discord(&self) {
        let code = self.code("discord").await;
        let told = self.fake.of(&discord_says(DIRECT)).len();
        self.fake
            .sends(&typed(TRADER, DIRECT, &format!("pair {}", code)));
        let told = self.fake.asked(&discord_says(DIRECT), told + 1).await.pop();
        let text = told.unwrap()["content"].as_str().unwrap().to_string();
        assert!(
            text.starts_with("Paired with OpenAlgo as trader."),
            "{}",
            text
        );
    }

    /// The trader writes in their direct message with Slack's bot.
    pub async fn says_in_slack(&self, text: &str) {
        self.slack_event(json!({
            "type": "message", "channel_type": "im", "user": "U1", "channel": "D1", "text": text,
        }))
        .await;
    }

    /// Slack hands over an event of its own, and hears that it arrived.
    pub async fn slack_event(&self, event: Value) {
        let id = self.next_id();
        self.slack_sends(
            "events_api",
            json!({"event_id": format!("Ev{}", id), "event": event}),
        )
        .await;
    }

    pub async fn slack_sends(&self, kind: &str, payload: Value) {
        let id = format!("envelope-{}", self.next_id());
        self.fake
            .sends(&json!({"type": kind, "envelope_id": id, "payload": payload}));
        self.fake
            .heard(1, |f| f["envelope_id"] == id.as_str())
            .await;
    }

    fn next_id(&self) -> u64 {
        self.ids.fetch_add(1, Ordering::SeqCst)
    }

    /// The account the trader paired in `app`.
    pub fn account(&self, app: ChannelName) -> Account {
        let conn = self.h.ctx().sqlite.conn().unwrap();
        let paired = store::in_app(&conn, "trader", app).unwrap();
        paired.expect("it is paired").account
    }

    /// Nobody is signed in any more: as a sign-out does it, for the apps.
    pub async fn signs_out(&self) {
        let ctx = self.h.ctx();
        ctx.security.lock_with(|| ctx.sessions.clear());
        ctx.agent.close_chat_apps().await;
    }

    pub async fn starts_saved(&self) {
        connect::start_saved(self.h.ctx()).await;
    }

    pub async fn settled(&self, app: ChannelName) {
        settled(&self.h, app).await;
    }

    /// Long enough for something that should not come to arrive.
    pub async fn a_moment(&self) {
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

pub(crate) fn one(app: &str) -> String {
    format!("/agent/api/chat-apps/{}", app)
}

pub(crate) fn tokens(app: &str) -> Value {
    match app {
        "slack" => json!({"tokens": {"app_token": APP_TOKEN, "bot_token": BOT_TOKEN}}),
        _ => json!({"tokens": {"bot_token": discord_token("TOKEN")}}),
    }
}

pub(crate) const SLACK_SAYS: &str = "POST /slack/chat.postMessage";
/// Where Slack takes the bytes of a file.
pub(crate) const SLACK_PLACE: &str = "/files/upload/1";

/// What OpenAlgo asks Discord to write in `channel`.
pub(crate) fn discord_says(channel: &str) -> String {
    format!("POST /discord/channels/{}/messages", channel)
}

/// An event of Discord's, with an id of its own where it has none.
pub(crate) fn event(name: &str, mut what: Value) -> Value {
    static NEXT: AtomicU64 = AtomicU64::new(800_000_000_000_000_001);
    if what["id"].is_null() {
        what["id"] = json!(NEXT.fetch_add(1, Ordering::SeqCst).to_string());
    }
    json!({"op": 0, "t": name, "s": 2, "d": what})
}

/// A message `who` typed in a direct message with Discord's bot.
pub(crate) fn typed(who: &str, channel: &str, text: &str) -> Value {
    event(
        "MESSAGE_CREATE",
        json!({
            "type": 0,
            "channel_id": channel,
            "content": text,
            "author": {"id": who, "username": "asha"},
        }),
    )
}
