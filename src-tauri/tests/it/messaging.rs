//! Telegram and WhatsApp: the bots, their routes, alerts and notify
//! endpoints, driven in-process against the full router.
//!
//! Telegram runs against a local fake Bot API server (axum); nothing talks
//! to Telegram. WhatsApp runs with its socket pointed at a closed local port
//! and its HTTP refused, so nothing talks to WhatsApp either; what needs a
//! real phone is in docs/port/messaging-manual-test.md.
//!
//! Self-contained so it can be folded into a consolidated integration crate.

use axum::body::{Body, Bytes};
use axum::extract::{ConnectInfo, Path, State};
use axum::http::{header, Method, Request, StatusCode};
use axum::routing::post;
use axum::{Json, Router};
use chrono::{DateTime, TimeZone, Utc};
use chrono_tz::Asia::Kolkata;
use http_body_util::BodyExt;
use openalgo_desktop_lib::brokers::common::symbols::SymbolResolver;
use openalgo_desktop_lib::brokers::mock::{MockBroker, MockCall};
use openalgo_desktop_lib::brokers::{Broker, BrokerRegistry};
use openalgo_desktop_lib::clock::ManualClock;
use openalgo_desktop_lib::events::subscribers::UiEmitter;
use openalgo_desktop_lib::events::{Event, Mode, OrderMeta};
use openalgo_desktop_lib::messaging::telegram::{db as tg_db, Timing};
use openalgo_desktop_lib::messaging::whatsapp::{self, ConnSettings, PAIR_TIMEOUT_MESSAGE};
use openalgo_desktop_lib::security::keystore::MemoryKeyStore;
use openalgo_desktop_lib::services::apikey_service::ApiKeyService;
use openalgo_desktop_lib::services::auth_service::AuthService;
use openalgo_desktop_lib::services::broker_auth_service::BrokerAuthService;
use openalgo_desktop_lib::state::{AppState, BrokerSession, OpenOptions};
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// The descriptor checks count the whole process, so tests run one at a time.
static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
use tower::ServiceExt;

const USER: &str = "trader";
const TOKEN: &str = "123456:TEST-TOKEN";

fn now() -> DateTime<Utc> {
    Kolkata
        .with_ymd_and_hms(2026, 10, 7, 10, 0, 0)
        .single()
        .unwrap()
        .with_timezone(&Utc)
}

// ------------------------------------------------------------ fake Bot API

/// A scripted failure of the fake Bot API: an error code, or Telegram's
/// flood control naming a wait in seconds.
#[derive(Clone, Copy)]
enum Ans {
    Code(u16),
    Flood(u64),
}

impl Ans {
    fn reply(self) -> (StatusCode, Json<Value>) {
        match self {
            Ans::Code(c) => (
                StatusCode::from_u16(c).unwrap(),
                Json(json!({"ok": false, "error_code": c, "description": "scripted"})),
            ),
            Ans::Flood(secs) => (
                StatusCode::TOO_MANY_REQUESTS,
                Json(json!({
                    "ok": false,
                    "error_code": 429,
                    "description": format!("Too Many Requests: retry after {}", secs),
                    "parameters": {"retry_after": secs},
                })),
            ),
        }
    }
}

#[derive(Default)]
struct Fake {
    updates: Mutex<VecDeque<Value>>,
    calls: Mutex<Vec<(String, Value)>>,
    fail_updates: AtomicUsize,
    /// Answers to the next `deleteWebhook` calls (the bot reaching
    /// Telegram) and `getMe` calls (the token check), in turn.
    connect_answers: Mutex<VecDeque<Ans>>,
    me_answers: Mutex<VecDeque<Ans>>,
    next_id: AtomicI64,
    wake: tokio::sync::Notify,
}

impl Fake {
    fn push(&self, u: Value) {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst) + 1;
        let mut u = u;
        u["update_id"] = json!(id);
        self.updates.lock().push_back(u);
        self.wake.notify_waiters();
    }

    fn sent(&self) -> Vec<Value> {
        self.calls
            .lock()
            .iter()
            .filter(|(m, _)| m == "sendMessage" || m == "editMessageText")
            .map(|(_, b)| b.clone())
            .collect()
    }

    fn texts(&self) -> Vec<String> {
        self.sent()
            .iter()
            .map(|b| b["text"].as_str().unwrap_or("").to_string())
            .collect()
    }

    fn count(&self, method: &str) -> usize {
        self.calls
            .lock()
            .iter()
            .filter(|(m, _)| m == method)
            .count()
    }
}

async fn fake_handler(
    State(f): State<Arc<Fake>>,
    Path((bot, method)): Path<(String, String)>,
    body: Bytes,
) -> (StatusCode, Json<Value>) {
    if bot != format!("bot{}", TOKEN) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"ok": false, "error_code": 401, "description": "Unauthorized"})),
        );
    }
    let parsed: Value = serde_json::from_slice(&body).unwrap_or(json!({"multipart": true}));
    if method != "getUpdates" {
        f.calls.lock().push((method.clone(), parsed.clone()));
    }
    let scripted = match method.as_str() {
        "deleteWebhook" => f.connect_answers.lock().pop_front(),
        "getMe" => f.me_answers.lock().pop_front(),
        _ => None,
    };
    if let Some(a) = scripted {
        return a.reply();
    }
    match method.as_str() {
        "getMe" => (
            StatusCode::OK,
            Json(json!({"ok": true, "result": {"id": 1, "is_bot": true, "username": "test_bot"}})),
        ),
        "getUpdates" => {
            if f.fail_updates.load(Ordering::SeqCst) > 0 {
                f.fail_updates.fetch_sub(1, Ordering::SeqCst);
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({"ok": false, "error_code": 500, "description": "boom"})),
                );
            }
            let offset = parsed["offset"].as_i64().unwrap_or(0);
            let deadline = tokio::time::Instant::now() + Duration::from_millis(500);
            loop {
                let ready: Vec<Value> = {
                    let mut q = f.updates.lock();
                    q.retain(|u| u["update_id"].as_i64().unwrap_or(0) >= offset);
                    q.iter().cloned().collect()
                };
                if !ready.is_empty() || tokio::time::Instant::now() >= deadline {
                    return (StatusCode::OK, Json(json!({"ok": true, "result": ready})));
                }
                let _ = tokio::time::timeout(Duration::from_millis(50), f.wake.notified()).await;
            }
        }
        "sendMessage" | "editMessageText" | "sendPhoto" | "sendMediaGroup" => {
            let mid = f.next_id.fetch_add(1, Ordering::SeqCst) + 1000;
            (
                StatusCode::OK,
                Json(
                    json!({"ok": true, "result": {"message_id": mid, "chat": {"id": parsed["chat_id"]}}}),
                ),
            )
        }
        _ => (StatusCode::OK, Json(json!({"ok": true, "result": true}))),
    }
}

async fn spawn_fake() -> (Arc<Fake>, String, tokio::task::JoinHandle<()>) {
    let f = Arc::new(Fake::default());
    let app = Router::new()
        .route("/{bot}/{method}", post(fake_handler))
        .with_state(f.clone());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    let j = tokio::spawn(async move {
        let _ = axum::serve(l, app).await;
    });
    (f, format!("http://{}", addr), j)
}

/// A TCP listener that only counts connections (outbound-request probe).
async fn spawn_probe() -> (Arc<AtomicUsize>, u16, tokio::task::JoinHandle<()>) {
    let n = Arc::new(AtomicUsize::new(0));
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    let c = n.clone();
    let j = tokio::spawn(async move {
        while let Ok((_s, _)) = l.accept().await {
            c.fetch_add(1, Ordering::SeqCst);
        }
    });
    (n, port, j)
}

async fn wait_for(mut f: impl FnMut() -> bool, ms: u64) -> bool {
    let deadline = tokio::time::Instant::now() + Duration::from_millis(ms);
    while tokio::time::Instant::now() < deadline {
        if f() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    f()
}

// ------------------------------------------------------------ harness

#[derive(Default)]
struct Recorder(Mutex<Vec<(String, Value)>>);

#[async_trait::async_trait]
impl UiEmitter for Recorder {
    async fn emit(&self, event: &str, payload: Value) {
        self.0.lock().push((event.to_string(), payload));
    }
}

impl Recorder {
    fn named(&self, n: &str) -> Vec<Value> {
        self.0
            .lock()
            .iter()
            .filter(|(e, _)| e == n)
            .map(|(_, p)| p.clone())
            .collect()
    }
}

struct H {
    ctx: Arc<AppState>,
    mock: Arc<MockBroker>,
    cookie: String,
    csrf: String,
    key: String,
    events: Arc<Recorder>,
    clock: Arc<ManualClock>,
    _dir: tempfile::TempDir,
}

impl H {
    fn new(broker: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let clock = ManualClock::new(now());
        let symbols = SymbolResolver::new();
        let mock = Arc::new(MockBroker::with_symbols("zerodha", symbols.clone()));
        let ctx = AppState::open(
            dir.path(),
            OpenOptions {
                keystore: Arc::new(MemoryKeyStore::new()),
                clock: clock.clone(),
                brokers: Arc::new(BrokerRegistry::with_symbols(
                    symbols,
                    vec![mock.clone() as Arc<dyn Broker>],
                )),
            },
        )
        .unwrap();
        AuthService::setup(&ctx, USER, "trader@example.com", "Secret@123").unwrap();
        let key = ApiKeyService::current(&ctx)
            .unwrap()
            .unwrap()
            .expose()
            .to_string();
        if broker {
            BrokerAuthService::persist(
                &ctx,
                &BrokerSession {
                    broker_id: "zerodha".into(),
                    auth_token: "mock-access-token".into(),
                    feed_token: None,
                    user_id: "AB1234".into(),
                    user_name: None,
                    authenticated_at: ctx.now(),
                },
            )
            .unwrap();
        }
        let s = ctx.sessions.create(ctx.now());
        ctx.sessions.update(&s.id, |x| x.user = Some(USER.into()));
        let events = Arc::new(Recorder::default());
        ctx.messaging
            .set_emitter(Some(events.clone() as Arc<dyn UiEmitter>));
        ctx.messaging.telegram.set_timing(Timing {
            poll_timeout_secs: 1,
            retry_first: Duration::from_millis(5),
            retry_max: Duration::from_millis(40),
            poll_backoff: Duration::from_millis(10),
            poll_backoff_max: Duration::from_millis(40),
            ..Timing::default()
        });
        ctx.messaging.whatsapp.set_settings(ConnSettings {
            ws_url: Some("ws://127.0.0.1:9/ws/chat".into()),
            http_blocked: true,
            version: Some((2, 3000, 1)),
            pair_timeout: Duration::from_millis(800),
            reconnect_base: Duration::from_millis(20),
            reconnect_max: Duration::from_millis(100),
            first_save: Duration::from_millis(200),
            save_interval: Duration::from_millis(200),
        });
        H {
            ctx,
            mock,
            cookie: format!("session={}", s.id),
            csrf: s.csrf_token,
            key,
            events,
            clock,
            _dir: dir,
        }
    }

    async fn raw(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
        session: bool,
        csrf: bool,
        accept_json: bool,
    ) -> (StatusCode, Vec<u8>) {
        let mut b = Request::builder().method(method).uri(path);
        if accept_json {
            b = b.header(header::ACCEPT, "application/json");
        }
        if session {
            b = b.header(header::COOKIE, &self.cookie);
        }
        if csrf {
            b = b.header("x-csrftoken", &self.csrf);
        }
        let body = match body {
            Some(v) => {
                b = b.header(header::CONTENT_TYPE, "application/json");
                Body::from(v.to_string())
            }
            None => Body::empty(),
        };
        let mut req = b.body(body).unwrap();
        req.extensions_mut()
            .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 40000))));
        crate::with_host(&mut req, &self.ctx);
        let resp = openalgo_desktop_lib::server::app(self.ctx.clone())
            .oneshot(req)
            .await
            .unwrap();
        let s = resp.status();
        (
            s,
            resp.into_body()
                .collect()
                .await
                .unwrap()
                .to_bytes()
                .to_vec(),
        )
    }

    async fn post(&self, path: &str, body: Value) -> (StatusCode, Value) {
        let (s, b) = self
            .raw(Method::POST, path, Some(body), true, true, true)
            .await;
        (s, serde_json::from_slice(&b).unwrap_or(Value::Null))
    }

    async fn get(&self, path: &str) -> (StatusCode, Value) {
        let (s, b) = self.raw(Method::GET, path, None, true, false, true).await;
        (s, serde_json::from_slice(&b).unwrap_or(Value::Null))
    }

    async fn api(&self, path: &str, body: Value) -> (StatusCode, Value) {
        let (s, b) = self
            .raw(Method::POST, path, Some(body), false, false, true)
            .await;
        (s, serde_json::from_slice(&b).unwrap_or(Value::Null))
    }

    async fn start_telegram(&self, base: &str) {
        self.ctx.messaging.telegram.set_api_base(base);
        let (s, v) = self.post("/telegram/config", json!({"token": TOKEN})).await;
        assert_eq!(s, StatusCode::OK, "{}", v);
        let (s, v) = self.post("/telegram/bot/start", json!({})).await;
        assert_eq!(s, StatusCode::OK, "{}", v);
        assert_eq!(
            v,
            json!({"status": "success", "message": "Bot started successfully"})
        );
    }

    fn link(&self, telegram_id: i64) {
        let c = self.ctx.sqlite.conn().unwrap();
        tg_db::create_or_update_user(
            &c,
            &self.ctx.security,
            &tg_db::Link {
                telegram_id,
                username: USER,
                api_key: Some(&self.key),
                host_url: Some("http://127.0.0.1:5000"),
                first_name: "Asha",
                last_name: "",
                telegram_username: "asha",
                broker: "zerodha",
            },
            self.ctx.now(),
        )
        .unwrap();
    }
}

fn msg(from: i64, chat: i64, text: &str) -> Value {
    json!({"message": {"message_id": 1, "text": text,
        "chat": {"id": chat, "type": if chat == from { "private" } else { "group" }},
        "from": {"id": from, "first_name": "Asha", "username": "asha"}}})
}

fn button(from: i64, chat: i64, data: &str) -> Value {
    button_of(77, from, chat, data)
}

/// A press of a button under the bot's message `mid`.
fn button_of(mid: i64, from: i64, chat: i64, data: &str) -> Value {
    json!({"callback_query": {"id": "cb1", "data": data,
        "from": {"id": from, "first_name": "Asha"},
        "message": {"message_id": mid, "chat": {"id": chat}}}})
}

#[cfg(unix)]
fn open_fds() -> usize {
    std::fs::read_dir("/dev/fd").map(|d| d.count()).unwrap_or(0)
}

/// What this process has open, by name where the system tells it (Linux), so
/// a count that fails says whether a socket or a database was left open.
#[cfg(unix)]
fn open_files() -> Vec<String> {
    let all = std::fs::read_dir("/proc/self/fd").into_iter().flatten();
    let mut names: Vec<String> = all
        .filter_map(|fd| std::fs::read_link(fd.ok()?.path()).ok())
        .map(|name| name.display().to_string())
        .collect();
    names.sort();
    names
}

/// The app's own tasks read the main database at their own times (the order
/// reconciler, the Agent's clock and watches). A read that overlaps the bot's
/// opens another pooled connection, three descriptors, in the middle of a
/// count: that is the pool, which has a bound, not the bot. So the pool is
/// full before the count starts.
#[cfg(unix)]
fn count_without_the_pool(h: &H) {
    h.ctx.reconciler.stop();
    drop(crate::quick_store::every_connection(&h.ctx.sqlite));
}

// ------------------------------------------------------------ Telegram

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn telegram_polls_answers_commands_links_and_stops_cleanly() {
    let _serial = SERIAL.lock().await;
    let h = H::new(true);
    let (fake, base, _j) = spawn_fake().await;
    h.start_telegram(&base).await;
    assert!(fake.count("deleteWebhook") >= 1);
    let (_, st) = h.get("/telegram/bot/status").await;
    assert_eq!(
        st["data"],
        json!({
            "is_running": true,
            "is_configured": true,
            "bot_username": "test_bot",
            "is_active": true,
            "connection": {"state": "running", "attempt": 0, "retry_in_seconds": null},
        })
    );

    fake.push(msg(42, 42, "/start"));
    assert!(
        wait_for(
            || fake
                .texts()
                .iter()
                .any(|t| t.starts_with("Welcome to OpenAlgo Bot, Asha!")),
            5000
        )
        .await
    );

    // Not linked: account commands are refused.
    fake.push(msg(42, 42, "/funds"));
    assert!(
        wait_for(
            || fake
                .texts()
                .iter()
                .any(|t| t == "Please link your account first using /link"),
            5000
        )
        .await
    );

    // Link in-process; the host given is stored, never contacted.
    let (probe, port, _p) = spawn_probe().await;
    fake.push(msg(
        42,
        42,
        &format!("/link {} http://127.0.0.1:{}", h.key, port),
    ));
    assert!(
        wait_for(
            || fake
                .texts()
                .iter()
                .any(|t| t.starts_with("Account linked successfully!")),
            5000
        )
        .await
    );
    let user = tg_db::get_user(&h.ctx.sqlite.conn().unwrap(), 42)
        .unwrap()
        .unwrap();
    assert_eq!(user.openalgo_username, USER);
    assert_eq!(user.broker.as_deref(), Some("zerodha"));

    fake.push(msg(42, 42, "/funds"));
    assert!(
        wait_for(
            || fake.texts().iter().any(|t| t.starts_with("*FUNDS*")),
            5000
        )
        .await
    );
    fake.push(msg(42, 42, "/menu"));
    assert!(
        wait_for(
            || fake
                .sent()
                .iter()
                .any(
                    |b| b["reply_markup"]["inline_keyboard"][0][0]["callback_data"] == "orderbook"
                ),
            5000
        )
        .await
    );
    fake.push(msg(42, 42, "/help"));
    assert!(
        wait_for(
            || fake
                .texts()
                .iter()
                .any(|t| t.contains("*Available Commands:*")),
            5000
        )
        .await
    );
    assert_eq!(
        probe.load(Ordering::SeqCst),
        0,
        "the linked host was contacted"
    );

    // Analytics see the commands: each is logged before its reply goes
    // out, so the /help seen above is already counted (read at once, not
    // waited for).
    let (s, a) = h.get("/telegram/api/analytics").await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(a["data"]["total_users"], 1);
    assert!(a["data"]["stats_7d"]
        .as_array()
        .unwrap()
        .iter()
        .any(|x| x["command"] == "help"));

    let (s, v) = h.post("/telegram/bot/stop", json!({})).await;
    assert_eq!(
        (s, v["message"].clone()),
        (StatusCode::OK, json!("Bot stopped successfully"))
    );
    assert!(!h.ctx.messaging.telegram.task_alive().await);
    assert!(!h.ctx.messaging.telegram.is_running());
    let (_, st) = h.get("/telegram/bot/status").await;
    assert_eq!(st["data"]["is_active"], false);
    let (s, v) = h.post("/telegram/bot/stop", json!({})).await;
    assert_eq!(
        (s, v["message"].clone()),
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            json!("Bot is not running")
        )
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn telegram_replies_are_capped_and_groups_get_none() {
    let _serial = SERIAL.lock().await;
    let h = H::new(true);
    let (fake, base, _j) = spawn_fake().await;
    h.start_telegram(&base).await;
    // 500 account commands from one stranger: exactly one reply.
    for _ in 0..500 {
        fake.push(msg(7, 7, "/funds"));
    }
    // Group messages, linked or not: none.
    h.link(42);
    for _ in 0..50 {
        fake.push(msg(42, -100, "/funds"));
        fake.push(msg(8, -100, "/start"));
    }
    assert!(wait_for(|| fake.updates.lock().is_empty(), 15000).await);
    tokio::time::sleep(Duration::from_millis(800)).await;
    let to = |chat: i64| fake.sent().iter().filter(|b| b["chat_id"] == chat).count();
    assert_eq!(to(7), 1);
    assert_eq!(to(-100), 0);
    // A linked user over the limit gets nothing more until the minute passes.
    for _ in 0..30 {
        fake.push(msg(42, 42, "/help"));
    }
    assert!(wait_for(|| fake.updates.lock().is_empty(), 15000).await);
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert_eq!(to(42), 20);
    h.clock.advance(chrono::Duration::seconds(61));
    fake.push(msg(42, 42, "/help"));
    assert!(wait_for(|| to(42) == 21, 5000).await);
    h.ctx.messaging.telegram.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn telegram_mode_buttons_need_the_linked_user_in_a_private_chat() {
    let _serial = SERIAL.lock().await;
    let h = H::new(true);
    let (fake, base, _j) = spawn_fake().await;
    h.start_telegram(&base).await;
    h.link(42);
    assert!(!h.ctx.sqlite.get_analyze_mode().unwrap());

    // An unlinked user pressing the button changes nothing.
    fake.push(button(7, 7, "mode_analyze"));
    assert!(
        wait_for(
            || fake
                .texts()
                .iter()
                .any(|t| t == "Please link your account first using /link"),
            5000
        )
        .await
    );
    // Another member of a group pressing the linked user's button: nothing.
    fake.push(button(99, -100, "mode_analyze"));
    // The linked user in a group: ignored too, and nothing is said there.
    fake.push(button(42, -100, "mode_analyze"));
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert!(!h.ctx.sqlite.get_analyze_mode().unwrap());
    assert!(!fake.sent().iter().any(|b| b["chat_id"] == -100));

    // The linked user in a private chat succeeds.
    fake.push(button(42, 42, "mode_analyze"));
    assert!(
        wait_for(
            || fake
                .texts()
                .iter()
                .any(|t| t.contains("Now in: Analyze Mode")),
            5000
        )
        .await
    );
    assert!(h.ctx.sqlite.get_analyze_mode().unwrap());
    assert!(!h.events.named("app_mode_changed").is_empty());
    fake.push(button(42, 42, "mode_live"));
    assert!(
        wait_for(
            || fake.texts().iter().any(|t| t.contains("Now in: Live Mode")),
            5000
        )
        .await
    );

    // Once the API key is regenerated, the old link no longer changes the mode.
    ApiKeyService::regenerate(&h.ctx, USER).unwrap();
    fake.push(button(42, 42, "mode_analyze"));
    assert!(
        wait_for(
            || fake
                .texts()
                .iter()
                .any(|t| t.contains("linked API key is no longer valid")),
            5000
        )
        .await
    );
    assert!(!h.ctx.sqlite.get_analyze_mode().unwrap());
    h.ctx.messaging.telegram.shutdown().await;
}

// ------------------------------------------------------------ /closeall

/// SBIN held long and INFY short at the broker, RELIANCE already flat.
fn hold_positions(h: &H) {
    use openalgo_desktop_lib::brokers::common::symbols::SymToken;
    use openalgo_desktop_lib::brokers::types::Position;
    let held = [("SBIN", 10), ("INFY", -5), ("RELIANCE", 0)];
    h.ctx.load_symbol_cache(
        held.iter()
            .map(|(symbol, _)| SymToken {
                symbol: symbol.to_string(),
                brsymbol: symbol.to_string(),
                name: symbol.to_string(),
                exchange: "NSE".into(),
                brexchange: "NSE".into(),
                token: symbol.to_string(),
                expiry: String::new(),
                strike: 0.0,
                lot_size: 1,
                instrument_type: "EQ".into(),
                tick_size: 0.05,
            })
            .collect(),
    );
    let row = |(symbol, quantity): &(&str, i32)| Position {
        symbol: symbol.to_string(),
        exchange: "NSE".into(),
        product: "MIS".into(),
        quantity: *quantity,
        overnight_quantity: 0,
        average_price: 100.0,
        ltp: 100.0,
        pnl: 0.0,
        realized_pnl: 0.0,
        unrealized_pnl: 0.0,
        buy_quantity: 0,
        buy_value: 0.0,
        sell_quantity: 0,
        sell_value: 0.0,
        average_price_basis: None,
    };
    *h.mock.positions.lock() = Some(Ok(held.iter().map(row).collect()));
}

/// What the live broker was sent: side, symbol, quantity, type, product.
fn sent_orders(h: &H) -> Vec<String> {
    h.mock
        .calls()
        .into_iter()
        .filter_map(|c| match c {
            MockCall::PlaceOrder(o) => Some(format!(
                "{} {} {} {} {}",
                o.action.as_str(),
                o.symbol,
                o.quantity,
                o.pricetype.as_str(),
                o.product.as_str()
            )),
            _ => None,
        })
        .collect()
}

/// The bot has answered every update pushed so far: a marker command pushed
/// after them has its reply (updates are handled in turn).
async fn answered(h: &H, fake: &Fake) {
    let modes = |f: &Fake| {
        f.texts()
            .iter()
            .filter(|t| t.starts_with("*Trading Mode*"))
            .count()
    };
    let before = modes(fake);
    fake.push(msg(42, 42, "/mode"));
    assert!(
        wait_for(|| modes(fake) > before, 5000).await,
        "the bot stopped answering"
    );
    assert!(h.ctx.messaging.telegram.is_running());
}

/// FR-MSG-10: `/closeall` closes nothing until the linked user confirms, in
/// a private chat, and then closes each open position once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn telegram_closeall_asks_first_and_closes_once_when_confirmed() {
    let _serial = SERIAL.lock().await;
    let h = H::new(true);
    hold_positions(&h);
    let (fake, base, _j) = spawn_fake().await;
    h.start_telegram(&base).await;
    h.link(42);

    // Asking closes nothing.
    fake.push(msg(42, 42, "/closeall"));
    let asked = |f: &Fake| {
        f.sent()
            .into_iter()
            .find(|b| b["text"].as_str().unwrap_or("").contains("Are you sure?"))
    };
    assert!(wait_for(|| asked(&fake).is_some(), 5000).await);
    let rows = asked(&fake).unwrap()["reply_markup"]["inline_keyboard"].clone();
    assert_eq!(
        rows,
        json!([
            [{"text": "Yes, close all", "callback_data": "confirm_closeall"}],
            [{"text": "Cancel", "callback_data": "cancel_action"}],
        ])
    );
    answered(&h, &fake).await;
    assert!(sent_orders(&h).is_empty(), "closed before the answer");

    // Nor does Cancel, a late Yes on the cancelled question (which is told
    // so: its buttons stay when Telegram could not take them away), a
    // stranger's press or the linked user's in a group.
    let told = |f: &Fake| {
        f.texts()
            .iter()
            .filter(|t| t.contains("already answered") && t.contains("/closeall"))
            .count()
    };
    fake.push(button_of(70, 42, 42, "cancel_action"));
    fake.push(button_of(70, 42, 42, "confirm_closeall"));
    fake.push(button_of(71, 7, 7, "confirm_closeall"));
    fake.push(button_of(72, 42, -100, "confirm_closeall"));
    fake.push(button_of(73, 99, 42, "confirm_closeall"));
    answered(&h, &fake).await;
    assert!(fake.texts().iter().any(|t| t == "Action cancelled."));
    assert!(sent_orders(&h).is_empty(), "{:?}", sent_orders(&h));
    assert_eq!(told(&fake), 1, "a press without an answer");

    // Yes closes each position on its other side; the second tap of an
    // impatient finger finds the question answered, though the broker's
    // book still shows the positions.
    fake.push(button_of(74, 42, 42, "confirm_closeall"));
    fake.push(button_of(74, 42, 42, "confirm_closeall"));
    answered(&h, &fake).await;
    assert_eq!(
        sent_orders(&h),
        vec!["SELL SBIN 10 MARKET MIS", "BUY INFY 5 MARKET MIS"]
    );
    assert_eq!(told(&fake), 2, "a press without an answer");
    assert!(fake
        .texts()
        .iter()
        .any(|t| t.contains("*Positions Closed*") && t.contains("All Open Positions Squared Off")));

    // A new question is a new decision.
    fake.push(button_of(75, 42, 42, "confirm_closeall"));
    answered(&h, &fake).await;
    assert_eq!(sent_orders(&h).len(), 4);
    h.ctx.messaging.telegram.shutdown().await;
}

/// In analyzer mode the confirmation closes the sandbox's positions, never
/// the broker's; a broker that refuses is told as it said it; and a link
/// whose API key was replaced closes nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn telegram_closeall_follows_the_mode_and_the_key_and_tells_a_failure() {
    let _serial = SERIAL.lock().await;
    let h = H::new(true);
    hold_positions(&h);
    let (fake, base, _j) = spawn_fake().await;
    h.start_telegram(&base).await;
    h.link(42);
    let failed = |f: &Fake| {
        f.texts()
            .into_iter()
            .filter(|t| t.starts_with("*Failed to close positions*"))
            .collect::<Vec<_>>()
    };

    h.ctx.sqlite.set_analyze_mode(true).unwrap();
    fake.push(button_of(80, 42, 42, "confirm_closeall"));
    answered(&h, &fake).await;
    assert!(
        sent_orders(&h).is_empty(),
        "a sandbox close reached the broker"
    );
    assert!(!h.mock.calls().contains(&MockCall::CloseAll));

    h.ctx.sqlite.set_analyze_mode(false).unwrap();
    *h.mock.positions.lock() = Some(Err("Session expired at the exchange".into()));
    fake.push(button_of(81, 42, 42, "confirm_closeall"));
    answered(&h, &fake).await;
    assert_eq!(failed(&fake).len(), 1, "{:?}", fake.texts());

    hold_positions(&h);
    // The key goes while the bot is on; the marker command of `answered`
    // needs a valid link, so wait for the refusal itself.
    ApiKeyService::regenerate(&h.ctx, USER).unwrap();
    fake.push(button_of(82, 42, 42, "confirm_closeall"));
    assert!(wait_for(|| failed(&fake).len() == 2, 5000).await);
    assert!(failed(&fake)[1].contains("Invalid openalgo apikey"));
    assert!(sent_orders(&h).is_empty());
    h.ctx.messaging.telegram.shutdown().await;
}

/// Web `test/test_telegram_link_ownership.py` (81fe8eb41),
/// `test_the_commands_refuse_a_link_that_is_not_the_owners` and
/// `test_a_regenerated_api_key_ends_what_the_old_link_could_do`: `/mode`
/// reads this desktop's own setting, not through the linked key, so it
/// answers a chat only while its key is the current API key. It needs no
/// broker session, as on the web.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn telegram_mode_answers_only_a_link_with_the_current_api_key() {
    let _serial = SERIAL.lock().await;
    let h = H::new(false);
    let (fake, base, _j) = spawn_fake().await;
    h.start_telegram(&base).await;
    h.link(42);
    let told_the_mode = |f: &Fake| {
        f.texts()
            .iter()
            .filter(|t| t.starts_with("*Trading Mode*"))
            .count()
    };

    fake.push(msg(42, 42, "/mode"));
    assert!(wait_for(|| told_the_mode(&fake) == 1, 5000).await);

    ApiKeyService::regenerate(&h.ctx, USER).unwrap();
    fake.push(msg(42, 42, "/mode"));
    assert!(
        wait_for(
            || fake
                .texts()
                .iter()
                .any(|t| t.contains("linked API key is no longer valid")),
            5000
        )
        .await
    );
    assert_eq!(told_the_mode(&fake), 1, "the old link was told the mode");
    h.ctx.messaging.telegram.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn telegram_link_never_calls_the_given_host_even_without_a_broker() {
    let _serial = SERIAL.lock().await;
    let h = H::new(false);
    let (fake, base, _j) = spawn_fake().await;
    h.start_telegram(&base).await;
    let (probe, port, _p) = spawn_probe().await;
    for host in [
        format!("http://127.0.0.1:{}", port),
        "http://169.254.169.254".into(),
        "http://10.0.0.1:5000".into(),
    ] {
        fake.push(msg(42, 42, &format!("/link {} {}", h.key, host)));
    }
    fake.push(msg(
        42,
        42,
        &format!("/link wrong-key http://127.0.0.1:{}", port),
    ));
    assert!(
        wait_for(
            || fake
                .texts()
                .iter()
                .filter(|t| t.starts_with("Failed to validate API key."))
                .count()
                == 4,
            8000
        )
        .await
    );
    assert_eq!(probe.load(Ordering::SeqCst), 0);
    assert!(tg_db::get_user(&h.ctx.sqlite.conn().unwrap(), 42)
        .unwrap()
        .is_none());
    h.ctx.messaging.telegram.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn telegram_link_guesses_are_throttled_per_sender() {
    let _serial = SERIAL.lock().await;
    let h = H::new(true);
    let (fake, base, _j) = spawn_fake().await;
    h.start_telegram(&base).await;
    let failed = |f: &Fake| {
        f.texts()
            .iter()
            .filter(|t| t.starts_with("Failed to validate API key."))
            .count()
    };
    for i in 0..10 {
        fake.push(msg(
            42,
            42,
            &format!("/link wrong-{} http://127.0.0.1:5000", i),
        ));
        assert!(wait_for(|| failed(&fake) == i + 1, 5000).await);
    }
    // The 11th within the minute is refused without trying the key, even
    // the right one, and says nothing about keys.
    fake.push(msg(
        42,
        42,
        &format!("/link {} http://127.0.0.1:5000", h.key),
    ));
    assert!(
        wait_for(
            || fake
                .texts()
                .iter()
                .any(|t| t.starts_with("Too many link attempts.")),
            5000
        )
        .await
    );
    assert_eq!(failed(&fake), 10);
    assert!(tg_db::get_user(&h.ctx.sqlite.conn().unwrap(), 42)
        .unwrap()
        .is_none());
    // Another sender is not affected.
    fake.push(msg(43, 43, "/link wrong http://127.0.0.1:5000"));
    assert!(wait_for(|| failed(&fake) == 11, 5000).await);
    // After the window the right key links.
    h.clock.advance(chrono::Duration::seconds(61));
    fake.push(msg(
        42,
        42,
        &format!("/link {} http://127.0.0.1:5000", h.key),
    ));
    assert!(
        wait_for(
            || fake
                .texts()
                .iter()
                .any(|t| t.starts_with("Account linked successfully!")),
            5000
        )
        .await
    );
    assert!(tg_db::get_user(&h.ctx.sqlite.conn().unwrap(), 42)
        .unwrap()
        .is_some());
    h.ctx.messaging.telegram.shutdown().await;
}

fn placed(mode: Mode) -> Event {
    Event::OrderPlaced {
        meta: OrderMeta {
            mode,
            api_type: "placeorder".into(),
            request_data: json!({"symbol": "SBIN", "action": "BUY", "quantity": "1",
                "pricetype": "MARKET", "exchange": "NSE", "product": "MIS"}),
            response_data: json!({"status": "success", "orderid": "OID1"}),
        },
        strategy: String::new(),
        symbol: "SBIN".into(),
        exchange: "NSE".into(),
        action: "BUY".into(),
        quantity: 1.into(),
        pricetype: "MARKET".into(),
        product: "MIS".into(),
        orderid: "OID1".into(),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn telegram_alerts_follow_bus_events_while_the_bot_is_started() {
    let _serial = SERIAL.lock().await;
    let h = H::new(true);
    let (fake, base, _j) = spawn_fake().await;
    h.start_telegram(&base).await;
    h.link(42);
    h.ctx.bus.publish(placed(Mode::Live));
    assert!(
        wait_for(
            || fake
                .texts()
                .iter()
                .any(|t| t.starts_with("*Order Placed*\n*LIVE MODE - Real Order*")),
            5000
        )
        .await
    );
    h.ctx.bus.publish(placed(Mode::Analyze));
    assert!(
        wait_for(
            || fake
                .texts()
                .iter()
                .any(|t| t.contains("*ANALYZE MODE - No Real Order*")
                    && t.contains("Order ID: `OID1`")),
            5000
        )
        .await
    );
    let alert = fake
        .sent()
        .into_iter()
        .find(|b| {
            b["text"]
                .as_str()
                .unwrap_or("")
                .starts_with("*Order Placed*")
        })
        .unwrap();
    assert_eq!(alert["chat_id"], 42);
    assert_eq!(alert["parse_mode"], "Markdown");

    // Stopped bot: no alerts.
    h.post("/telegram/bot/stop", json!({})).await;
    let before = fake.texts().len();
    h.ctx.bus.publish(placed(Mode::Live));
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(fake.texts().len(), before);
}

/// docs-46, a deliberate deviation: the Rate Limit setting ("messages per
/// minute per user") was stored and never applied, here as on the web.
/// Alerts over it wait their turn and arrive complete and in order.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn telegram_alerts_keep_to_the_rate_limit_and_arrive_in_order() {
    let _serial = SERIAL.lock().await;
    let h = H::new(true);
    let (fake, base, _j) = spawn_fake().await;
    h.start_telegram(&base).await;
    h.link(42);
    let (s, v) = h
        .post("/telegram/config", json!({"rate_limit_per_minute": 2}))
        .await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    // A 3-second "minute", so the test does not wait a real one.
    let window = Duration::from_secs(3);
    let t = h.ctx.messaging.telegram.timing();
    h.ctx.messaging.telegram.set_timing(Timing {
        alert_window: window,
        ..t
    });
    let alerts = || {
        fake.texts()
            .into_iter()
            .filter(|t| t.starts_with("*Order Placed*"))
            .collect::<Vec<_>>()
    };
    let started = tokio::time::Instant::now();
    for oid in ["OID1", "OID2", "OID3"] {
        let mut e = placed(Mode::Live);
        if let Event::OrderPlaced { meta, orderid, .. } = &mut e {
            meta.response_data = json!({"status": "success", "orderid": oid});
            *orderid = oid.into();
        }
        h.ctx.bus.publish(e);
    }
    assert!(wait_for(|| alerts().len() >= 2, 5000).await);
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(
        alerts().len(),
        2,
        "a third alert inside the window went out at once"
    );
    assert!(
        started.elapsed() < window,
        "the check ran inside the window"
    );
    assert!(wait_for(|| alerts().len() == 3, 10_000).await);
    let order: Vec<bool> = ["OID1", "OID2", "OID3"]
        .iter()
        .zip(alerts())
        .map(|(oid, text)| text.contains(&format!("Order ID: `{}`", oid)))
        .collect();
    assert_eq!(order, vec![true, true, true], "{:?}", alerts());
    h.ctx.messaging.telegram.shutdown().await;
}

fn connection(h: &H) -> Value {
    h.ctx.messaging.telegram.connection_status()
}

fn state_of(h: &H) -> String {
    connection(h)["state"].as_str().unwrap_or("").to_string()
}

/// Waits between attempts long enough that a test acts during one.
fn long_waits(h: &H) {
    h.ctx.messaging.telegram.set_timing(Timing {
        retry_first: Duration::from_secs(60),
        retry_max: Duration::from_secs(60),
        ..h.ctx.messaging.telegram.timing()
    });
}

/// The bot was left started before the app closed: token saved, `is_active`
/// on, nothing running.
fn left_started(h: &H, base: &str) {
    h.ctx.messaging.telegram.set_api_base(base);
    let c = h.ctx.sqlite.conn().unwrap();
    tg_db::update_bot_config(
        &c,
        &h.ctx.security,
        tg_db::ConfigUpdate {
            token: Some(Some(TOKEN.to_string())),
            is_active: Some(true),
            ..Default::default()
        },
        h.ctx.now(),
    )
    .unwrap();
}

/// Web test_unreachable_longer_than_five_attempts_then_reachable_resumes
/// (openalgo#2789), on its unreachable half: Telegram out of reach for more
/// than the five attempts the bot used to make. The start says Telegram has
/// not answered yet, and the task keeps trying, past five attempts, until
/// stopped; the stop ends the wait at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn telegram_keeps_trying_while_telegram_cannot_be_reached() {
    let _serial = SERIAL.lock().await;
    let h = H::new(false);
    let (_n, port, probe_join) = spawn_probe().await;
    probe_join.abort();
    let _ = probe_join.await;
    let tg = &h.ctx.messaging.telegram;
    tg.set_api_base(&format!("http://127.0.0.1:{}", port));
    h.post("/telegram/config", json!({"token": TOKEN})).await;
    let (ok, why) = tg.start(&h.ctx).await;
    assert_eq!(
        (ok, why.as_str()),
        (
            false,
            openalgo_desktop_lib::messaging::telegram::BOT_RECONNECTING_MESSAGE
        )
    );
    // On Windows a refused loopback connect takes about two seconds.
    assert!(
        wait_for(
            || connection(&h)["attempt"].as_u64().unwrap_or(0) >= 7,
            60_000
        )
        .await,
        "the attempts stopped: {}",
        connection(&h)
    );
    assert!(tg.task_alive().await, "the bot gave up");
    assert!(!tg.is_running());
    let started = tokio::time::Instant::now();
    assert!(tg.stop(&h.ctx).await.0);
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "the stop waited"
    );
    assert!(!tg.task_alive().await);
    assert_eq!(state_of(&h), "stopped");
}

/// Web test_a_bad_gateway_at_boot_resumes_later: 5xx, 400 and a 429 that
/// names no wait while connecting are tried again until Telegram answers;
/// failing polls are retried with backoff and the bot stays up.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn telegram_comes_back_after_server_errors_and_failing_polls() {
    let _serial = SERIAL.lock().await;
    let h = H::new(false);
    let (fake, base, _j) = spawn_fake().await;
    let tg = &h.ctx.messaging.telegram;
    tg.set_api_base(&base);
    h.post("/telegram/config", json!({"token": TOKEN})).await;
    fake.connect_answers.lock().extend([
        Ans::Code(502),
        Ans::Code(500),
        Ans::Code(400),
        Ans::Code(429),
    ]);
    tg.start(&h.ctx).await;
    assert!(
        wait_for(|| tg.is_running(), 10_000).await,
        "{}",
        connection(&h)
    );
    assert_eq!(fake.count("deleteWebhook"), 5);
    assert_eq!(state_of(&h), "running");

    fake.fail_updates.store(3, Ordering::SeqCst);
    assert!(wait_for(|| fake.fail_updates.load(Ordering::SeqCst) == 0, 5000).await);
    let polls = tg.poll_count();
    fake.push(msg(5, 5, "/help"));
    assert!(
        wait_for(
            || fake
                .texts()
                .iter()
                .any(|t| t.contains("*Available Commands:*")),
            5000
        )
        .await
    );
    assert!(tg.poll_count() > polls);
    assert!(tg.is_running());
    tg.stop(&h.ctx).await;
    assert!(!tg.task_alive().await);
}

/// Web test_flood_control_at_boot_waits_as_long_as_telegram_says,
/// test_start_bot_told_to_wait_by_telegram_says_how_long and
/// test_start_bot_during_flood_control_keeps_the_wait_and_says_how_long
/// (with #2830's bound): the bot waits as long as Telegram's flood control
/// names, Start Bot neither shortens the wait nor sends anything and says
/// how long is left, and Stop ends the wait at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn telegram_flood_control_is_waited_out_and_start_says_how_long() {
    let _serial = SERIAL.lock().await;
    let h = H::new(false);
    let (fake, base, _j) = spawn_fake().await;
    let tg = &h.ctx.messaging.telegram;
    tg.set_api_base(&base);
    h.post("/telegram/config", json!({"token": TOKEN})).await;
    fake.connect_answers.lock().push_back(Ans::Flood(300));
    let seconds_named = |why: &str| -> u64 {
        let rest = why
            .strip_prefix(
                "Telegram asked the bot to wait before connecting again. It tries again on its own in ",
            )
            .unwrap_or_else(|| panic!("{why}"));
        rest.strip_suffix(" s.").unwrap().parse().unwrap()
    };
    let (ok, why) = tg.start(&h.ctx).await;
    assert!(!ok);
    let named = seconds_named(&why);
    assert!((240..=300).contains(&named), "{why}");
    let c = connection(&h);
    assert_eq!(
        (c["state"].as_str(), c["attempt"].as_u64()),
        (Some("flood_control"), Some(1))
    );
    // The wait left when the status answered, rounded up as Start Bot's
    // answer rounds it, so never more than Start Bot named (#2837).
    let left = c["retry_in_seconds"].as_u64().unwrap();
    assert!(0 < left && left <= named, "{c} after {named} s named");

    let (ok, why) = tg.start(&h.ctx).await;
    assert!(!ok);
    assert!((240..=300).contains(&seconds_named(&why)), "{why}");
    assert_eq!(
        fake.count("deleteWebhook"),
        1,
        "Start cut Telegram's wait short"
    );
    assert_eq!(state_of(&h), "flood_control");

    let started = tokio::time::Instant::now();
    assert!(tg.stop(&h.ctx).await.0);
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "the stop waited"
    );
    assert_eq!(state_of(&h), "stopped");
    assert_eq!(fake.count("deleteWebhook"), 1);
}

/// Web test_flood_control_at_boot_waits_as_long_as_telegram_says and
/// test_the_status_route_says_when_the_next_attempt_is, with #2837's
/// bound: a bot resumed at sign-in under Telegram's flood control waits as
/// long as Telegram names, and the status route names the wait left at the
/// moment it answered, rounded up: never more than Telegram named, never
/// less than what was left by the time the answer came, never 0.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn telegram_flood_control_at_sign_in_waits_as_long_as_telegram_says() {
    let _serial = SERIAL.lock().await;
    let h = H::new(false);
    let (fake, base, _j) = spawn_fake().await;
    let tg = &h.ctx.messaging.telegram;
    left_started(&h, &base);
    fake.connect_answers.lock().push_back(Ans::Flood(300));
    let before = tokio::time::Instant::now();
    tg.resume(&h.ctx).await;
    assert!(
        wait_for(|| state_of(&h) == "flood_control", 5000).await,
        "{}",
        connection(&h)
    );
    let (s, v) = h.get("/telegram/bot/status").await;
    let after = before.elapsed();
    assert_eq!(s, StatusCode::OK);
    let c = &v["data"]["connection"];
    assert_eq!(
        (c["state"].as_str(), c["attempt"].as_u64()),
        (Some("flood_control"), Some(1))
    );
    let left = c["retry_in_seconds"].as_u64().unwrap();
    assert!(left > 0, "{c}");
    assert!(left <= 300, "longer than Telegram named: {c}");
    assert!(
        left as f64 >= 300.0 - after.as_secs_f64(),
        "shorter than the wait left: {c} after {after:?}"
    );
    assert_eq!(fake.count("deleteWebhook"), 1, "the wait was cut short");

    assert!(tg.stop(&h.ctx).await.0);
    assert_eq!(state_of(&h), "stopped");
    assert_eq!(fake.count("deleteWebhook"), 1);
}

/// Web test_a_rejected_token_ends_the_attempts_and_is_never_logged and
/// test_start_bot_refuses_a_token_telegram_refuses: a 401 or 404 ends the
/// attempts, the page says why, and the trader's saved choice is left; the
/// token check refuses the same codes, and only those.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn telegram_a_refused_token_ends_the_attempts() {
    use openalgo_desktop_lib::messaging::telegram::TOKEN_REJECTED_MESSAGE;
    let _serial = SERIAL.lock().await;
    let h = H::new(false);
    let (fake, base, _j) = spawn_fake().await;
    let tg = &h.ctx.messaging.telegram;
    left_started(&h, &base);
    fake.connect_answers.lock().push_back(Ans::Code(401));
    tg.resume(&h.ctx).await;
    assert!(
        wait_for(|| state_of(&h) == "token_rejected", 5000).await,
        "{}",
        connection(&h)
    );
    assert_eq!(fake.count("deleteWebhook"), 1);
    assert!(!tg.task_alive().await);
    let c = h.ctx.sqlite.conn().unwrap();
    assert!(
        tg_db::get_bot_config(&c, &h.ctx.security)
            .unwrap()
            .is_active
    );
    drop(c);

    for code in [401, 404] {
        fake.me_answers.lock().push_back(Ans::Code(code));
        let (s, v) = h.post("/telegram/bot/start", json!({})).await;
        assert_eq!(s, StatusCode::INTERNAL_SERVER_ERROR, "{code}");
        assert_eq!(v["message"], TOKEN_REJECTED_MESSAGE, "{code}");
    }
    assert_eq!(fake.count("deleteWebhook"), 1, "a refused token was tried");
    fake.connect_answers.lock().push_back(Ans::Code(404));
    let (s, v) = h.post("/telegram/bot/start", json!({})).await;
    assert_eq!(
        (s, v["message"].as_str()),
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Some(TOKEN_REJECTED_MESSAGE)
        )
    );
}

/// Web test_start_bot_starts_a_stopped_bot_when_the_token_check_gets_no_answer:
/// a 502, 500 or 429 to the token check is no refusal; the start goes on
/// and the bot comes up.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn telegram_starts_when_the_token_check_gets_no_answer() {
    let _serial = SERIAL.lock().await;
    let h = H::new(false);
    let (fake, base, _j) = spawn_fake().await;
    let tg = &h.ctx.messaging.telegram;
    tg.set_api_base(&base);
    h.post("/telegram/config", json!({"token": TOKEN})).await;
    for answer in [Ans::Code(502), Ans::Code(500), Ans::Flood(5)] {
        fake.me_answers.lock().push_back(answer);
        let (s, v) = h.post("/telegram/bot/start", json!({})).await;
        assert_eq!(s, StatusCode::OK, "{}", v);
        assert_eq!(v["message"], "Bot started successfully");
        assert!(tg.stop(&h.ctx).await.0);
    }
}

/// Web test_a_bot_the_trader_stopped_stays_stopped_after_a_restart and
/// test_stop_during_a_wait_ends_it_at_once_and_no_attempt_follows, at
/// sign-in: a bot left stopped is not started; one left started comes back
/// without waiting for Telegram, and a stop during its wait ends the wait
/// with no further attempt and saves it off.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn telegram_resumes_at_sign_in_without_waiting_and_stops_during_a_wait() {
    let _serial = SERIAL.lock().await;
    let h = H::new(false);
    let (fake, base, _j) = spawn_fake().await;
    let tg = &h.ctx.messaging.telegram;
    tg.set_api_base(&base);
    h.post("/telegram/config", json!({"token": TOKEN})).await;
    tg.resume(&h.ctx).await;
    assert!(!tg.task_alive().await, "a bot left stopped was started");
    assert_eq!(fake.count("deleteWebhook"), 0);
    assert_eq!(state_of(&h), "stopped");

    left_started(&h, &base);
    long_waits(&h);
    fake.connect_answers.lock().push_back(Ans::Code(502));
    tg.resume(&h.ctx).await;
    assert!(
        wait_for(|| state_of(&h) == "retrying", 5000).await,
        "{}",
        connection(&h)
    );
    let (s, v) = h.get("/telegram/bot/status").await;
    assert_eq!(s, StatusCode::OK);
    let c = &v["data"]["connection"];
    assert_eq!(
        (c["state"].as_str(), c["attempt"].as_u64()),
        (Some("retrying"), Some(1))
    );
    let left = c["retry_in_seconds"].as_u64().unwrap();
    assert!(0 < left && left <= 60, "{c}");
    assert_eq!(v["data"]["is_running"], json!(false));

    let started = tokio::time::Instant::now();
    assert!(tg.stop(&h.ctx).await.0);
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "the stop waited out the retry"
    );
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(fake.count("deleteWebhook"), 1);
    assert_eq!(state_of(&h), "stopped");
    let c = h.ctx.sqlite.conn().unwrap();
    assert!(
        !tg_db::get_bot_config(&c, &h.ctx.security)
            .unwrap()
            .is_active
    );
}

/// Web test_start_bot_during_a_wait_tries_at_once,
/// test_start_bot_during_a_wait_says_so_when_telegram_still_does_not_answer,
/// test_many_starts_during_a_wait_leave_one_poller and
/// test_start_bot_tries_a_waiting_bot_now_when_the_token_check_gets_no_answer:
/// Start Bot during a network wait tries at once on the same task, says so
/// when Telegram still does not answer, and never makes a second poller.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn telegram_start_during_a_wait_tries_now_on_the_same_task() {
    use openalgo_desktop_lib::messaging::telegram::{BOT_BUSY_MESSAGE, BOT_RECONNECTING_MESSAGE};
    let _serial = SERIAL.lock().await;
    let h = H::new(false);
    let (fake, base, _j) = spawn_fake().await;
    let tg = &h.ctx.messaging.telegram;
    left_started(&h, &base);
    long_waits(&h);
    fake.connect_answers
        .lock()
        .extend([Ans::Code(502), Ans::Code(502)]);
    tg.resume(&h.ctx).await;
    assert!(wait_for(|| state_of(&h) == "retrying", 5000).await);

    // Still no answer: the start says so and the bot waits again.
    let (ok, why) = tg.start(&h.ctx).await;
    assert_eq!((ok, why.as_str()), (false, BOT_RECONNECTING_MESSAGE));
    let c = connection(&h);
    assert_eq!(
        (c["state"].as_str(), c["attempt"].as_u64()),
        (Some("retrying"), Some(2))
    );
    assert_eq!(fake.count("deleteWebhook"), 2);

    // Six presses at once, the token check unanswered for one: one task
    // and one poller; each press is told it started, or that the bot runs
    // or is busy starting.
    fake.me_answers.lock().push_back(Ans::Code(502));
    let presses = (0..6).map(|_| h.post("/telegram/bot/start", json!({})));
    let answers = futures_util::future::join_all(presses).await;
    assert!(
        answers
            .iter()
            .any(|(s, v)| *s == StatusCode::OK && v["message"] == "Bot started successfully"),
        "{answers:?}"
    );
    for (s, v) in &answers {
        let m = v["message"].as_str().unwrap_or("");
        assert!(
            (*s == StatusCode::OK && m == "Bot started successfully")
                || m == "Bot is already running"
                || m == BOT_BUSY_MESSAGE,
            "{s} {v}"
        );
    }
    assert!(tg.is_running());
    assert_eq!(
        fake.count("deleteWebhook"),
        3,
        "a second poller was started"
    );
    assert_eq!(state_of(&h), "running");
    assert!(tg.stop(&h.ctx).await.0);
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn telegram_hundred_start_stop_cycles_leave_no_tasks_or_descriptors() {
    // Counts this process's descriptors: runs alone in a child process.
    crate::isolated!(telegram_hundred_start_stop_cycles_leave_no_tasks_or_descriptors);
    let _serial = SERIAL.lock().await;
    let h = H::new(false);
    count_without_the_pool(&h);
    let (_fake, base, _j) = spawn_fake().await;
    h.start_telegram(&base).await;
    h.ctx.messaging.telegram.stop(&h.ctx).await;
    let tasks_before = h.ctx.task_count();
    let fds_before = open_fds();
    for _ in 0..100 {
        let (ok, why) = h.ctx.messaging.telegram.start(&h.ctx).await;
        assert!(ok, "{}", why);
        let (ok, _) = h.ctx.messaging.telegram.stop(&h.ctx).await;
        assert!(ok);
        assert!(!h.ctx.messaging.telegram.task_alive().await);
    }
    tokio::time::sleep(Duration::from_millis(1200)).await;
    let fds_after = open_fds();
    assert!(
        fds_after <= fds_before + 4,
        "fds {} -> {}: {:?}",
        fds_before,
        fds_after,
        open_files()
    );
    assert_eq!(h.ctx.task_count(), tasks_before);
}

/// What the Telegram notify endpoint answers once the API key checked
/// out, for a request without a username: 409 while the bot is off, 400
/// (the request is looked at) while it is on.
async fn notify_sees_bot_on(h: &H) -> bool {
    let (s, v) = h
        .api(
            "/api/v1/telegram/notify",
            json!({"apikey": h.key, "message": "x"}),
        )
        .await;
    match s {
        StatusCode::BAD_REQUEST => true,
        StatusCode::CONFLICT => false,
        _ => panic!("notify answered {} {}", s, v),
    }
}

/// Another program holds `openalgo.db`'s write lock for `hold`.
fn hold_main_db(h: &H, hold: Duration) -> std::thread::JoinHandle<()> {
    let path = h.ctx.data_dir.join("openalgo.db");
    let (locked, wait) = std::sync::mpsc::channel();
    let holder = std::thread::spawn(move || {
        let c = rusqlite::Connection::open(path).unwrap();
        c.execute_batch("BEGIN IMMEDIATE").unwrap();
        locked.send(()).unwrap();
        std::thread::sleep(hold);
        c.execute_batch("COMMIT").unwrap();
    });
    wait.recv().unwrap();
    holder
}

/// A start answers "started" only once the flag the notify endpoint reads
/// is saved. It answered as soon as polling began, while saving the flag
/// could still be waiting for the database, so a notify sent right after
/// "started" was refused as "bot is stopped" (a Windows CI failure of
/// `telegram_notify_endpoint`).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_notify_right_after_started_finds_the_bot_on() {
    let _serial = SERIAL.lock().await;
    let h = H::new(false);
    let (_fake, base, _j) = spawn_fake().await;
    let tg = &h.ctx.messaging.telegram;
    tg.set_api_base(&base);
    let (s, v) = h.post("/telegram/config", json!({"token": TOKEN})).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    let token = openalgo_desktop_lib::security::Secret::new(TOKEN);
    assert!(tg.initialize(&h.ctx, &token).await.0);
    // The database is busy for a moment while the bot starts.
    let holder = hold_main_db(&h, Duration::from_millis(1500));
    let (ok, msg) = tg.start(&h.ctx).await;
    assert!(ok, "{}", msg);
    assert!(
        notify_sees_bot_on(&h).await,
        "refused as stopped after \"{}\"",
        msg
    );
    holder.join().unwrap();
    assert!(tg.stop(&h.ctx).await.0);
}

/// A start whose "on" cannot be saved does not run, and says why; a stop
/// whose "off" cannot be saved leaves the bot as it was, and says why. A
/// stop answered "stopped" is never followed by an accepted notify. Before,
/// both answered success over a failed save: a bot "started" that notify
/// refused, and a bot "stopped" that notify still accepted.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_start_or_stop_that_cannot_save_its_state_says_so() {
    let _serial = SERIAL.lock().await;
    let h = H::new(false);
    let (_fake, base, _j) = spawn_fake().await;
    let tg = &h.ctx.messaging.telegram;
    let refuse = |when_active: i32| {
        h.ctx
            .sqlite
            .conn()
            .unwrap()
            .execute_batch(&format!(
                "CREATE TRIGGER refuse_state BEFORE UPDATE OF is_active ON bot_config \
                 WHEN NEW.is_active = {} BEGIN SELECT RAISE(ABORT, 'refused'); END;",
                when_active
            ))
            .unwrap();
    };
    let allow = || {
        h.ctx
            .sqlite
            .conn()
            .unwrap()
            .execute_batch("DROP TRIGGER refuse_state")
            .unwrap();
    };

    // Start: "on" cannot be saved.
    tg.set_api_base(&base);
    let (s, v) = h.post("/telegram/config", json!({"token": TOKEN})).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    refuse(1);
    let (s, v) = h.post("/telegram/bot/start", json!({})).await;
    assert_eq!(s, StatusCode::INTERNAL_SERVER_ERROR, "{}", v);
    assert_eq!(
        v["message"],
        openalgo_desktop_lib::messaging::telegram::START_NOT_SAVED
    );
    assert!(!tg.is_running());
    assert!(
        tg.wait_task_end(Duration::from_secs(5)).await,
        "a task is left"
    );
    assert!(!notify_sees_bot_on(&h).await);
    allow();

    // Stop: "off" cannot be saved.
    h.start_telegram(&base).await;
    assert!(notify_sees_bot_on(&h).await);
    refuse(0);
    let (s, v) = h.post("/telegram/bot/stop", json!({})).await;
    assert_eq!(s, StatusCode::INTERNAL_SERVER_ERROR, "{}", v);
    assert_eq!(
        v["message"],
        openalgo_desktop_lib::messaging::telegram::STOP_NOT_SAVED
    );
    assert!(
        tg.is_running(),
        "a stop that could not save stopped the bot"
    );
    assert!(notify_sees_bot_on(&h).await);
    allow();
    let (s, v) = h.post("/telegram/bot/stop", json!({})).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert!(!notify_sees_bot_on(&h).await, "accepted after \"stopped\"");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn telegram_notify_endpoint() {
    let _serial = SERIAL.lock().await;
    let h = H::new(false);
    let (fake, base, _j) = spawn_fake().await;
    let (s, v) = h
        .api(
            "/api/v1/telegram/notify",
            json!({"apikey": "bad", "username": USER, "message": "x"}),
        )
        .await;
    assert_eq!(
        (s, v),
        (
            StatusCode::UNAUTHORIZED,
            json!({"status": "error", "message": "Invalid or missing API key"})
        )
    );
    let (s, v) = h
        .api(
            "/api/v1/telegram/notify",
            json!({"apikey": h.key, "username": USER, "message": "x"}),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(
        v["message"],
        "Telegram bot is stopped. Start the bot to send notifications."
    );
    h.start_telegram(&base).await;
    let (s, v) = h
        .api(
            "/api/v1/telegram/notify",
            json!({"apikey": h.key, "message": "x"}),
        )
        .await;
    assert_eq!(
        (s, v["message"].clone()),
        (
            StatusCode::BAD_REQUEST,
            json!("Username and message are required")
        )
    );
    let (s, v) = h
        .api(
            "/api/v1/telegram/notify",
            json!({"apikey": h.key, "username": USER, "message": "x"}),
        )
        .await;
    assert_eq!(
        (s, v["message"].clone()),
        (
            StatusCode::NOT_FOUND,
            json!("User not found or not linked to Telegram")
        )
    );
    h.link(42);
    let (s, v) = h.api("/api/v1/telegram/notify",
        json!({"apikey": h.key, "username": USER, "message": "Hello *there*", "wait_for_delivery": true})).await;
    assert_eq!(
        (s, v),
        (
            StatusCode::OK,
            json!({"status": "success", "message": "Notification sent successfully"})
        )
    );
    assert!(fake.texts().iter().any(|t| t == "Hello *there*"));
    let (s, v) = h
        .api(
            "/api/v1/telegram/notify",
            json!({"apikey": h.key, "username": USER, "message": "later"}),
        )
        .await;
    assert_eq!(
        (s, v["message"].clone()),
        (StatusCode::OK, json!("Notification queued for delivery"))
    );
    assert!(wait_for(|| fake.texts().iter().any(|t| t == "later"), 5000).await);
    h.ctx.messaging.telegram.shutdown().await;
}

// ------------------------------------------------------------ routes

const SESSION_ROUTES: &[(&str, &str)] = &[
    ("POST", "/telegram/config"),
    ("POST", "/telegram/bot/start"),
    ("POST", "/telegram/bot/stop"),
    ("GET", "/telegram/bot/status"),
    ("POST", "/telegram/broadcast"),
    ("POST", "/telegram/user/42/unlink"),
    ("POST", "/telegram/test-message"),
    ("POST", "/telegram/send-message"),
    ("GET", "/telegram/api/index"),
    ("GET", "/telegram/api/config"),
    ("GET", "/telegram/api/users"),
    ("GET", "/telegram/api/analytics"),
    ("GET", "/whatsapp/config"),
    ("POST", "/whatsapp/config"),
    ("POST", "/whatsapp/pair"),
    ("GET", "/whatsapp/pair/status"),
    ("POST", "/whatsapp/unlink"),
    ("POST", "/whatsapp/bot/start"),
    ("POST", "/whatsapp/bot/stop"),
    ("GET", "/whatsapp/bot/status"),
    ("GET", "/whatsapp/users"),
    ("POST", "/whatsapp/user/91%40s.whatsapp.net/unlink"),
    ("POST", "/whatsapp/broadcast"),
    ("POST", "/whatsapp/test-message"),
    ("POST", "/whatsapp/send"),
    ("GET", "/whatsapp/stats"),
];

#[tokio::test]
async fn every_route_needs_the_user_and_writes_need_csrf() {
    let _serial = SERIAL.lock().await;
    let h = H::new(false);
    for (m, p) in SESSION_ROUTES {
        let method = Method::from_bytes(m.as_bytes()).unwrap();
        let (s, _) = h
            .raw(method.clone(), p, Some(json!({})), false, false, true)
            .await;
        assert!(
            s == StatusCode::UNAUTHORIZED || s == StatusCode::BAD_REQUEST,
            "{} {} gave {}",
            m,
            p,
            s
        );
        if *m == "POST" {
            let (s, b) = h.raw(method, p, Some(json!({})), true, false, true).await;
            assert_eq!(s, StatusCode::BAD_REQUEST, "{} {} without CSRF", m, p);
            assert!(String::from_utf8_lossy(&b).contains("session has expired"));
        }
    }
    // The settings page itself is the app for a browser.
    let (s, b) = h
        .raw(Method::GET, "/telegram/config", None, false, false, false)
        .await;
    assert_eq!(s, StatusCode::OK);
    // Any HTML page: the built app, the not-built fallback or the CI stand-in.
    assert!(String::from_utf8_lossy(&b)
        .to_lowercase()
        .starts_with("<!doctype html"));
}

fn keys(v: &Value) -> Vec<String> {
    let mut k: Vec<String> = v.as_object().unwrap().keys().cloned().collect();
    k.sort();
    k
}

#[tokio::test]
async fn route_shapes_match_the_web() {
    let _serial = SERIAL.lock().await;
    let h = H::new(false);
    let (_, v) = h.get("/telegram/api/index").await;
    assert_eq!(
        keys(&v["data"]),
        [
            "active_users_7d",
            "bot_status",
            "config",
            "stats",
            "telegram_user",
            "total_commands",
            "users"
        ]
    );
    // Web openalgo#2789: both status routes carry `connection`.
    let status_keys = [
        "bot_username",
        "connection",
        "is_active",
        "is_configured",
        "is_running",
    ];
    assert_eq!(keys(&v["data"]["bot_status"]), status_keys);
    assert_eq!(
        v["data"]["bot_status"]["connection"],
        json!({"state": "stopped", "attempt": 0, "retry_in_seconds": null})
    );
    let (_, st) = h.get("/telegram/bot/status").await;
    assert_eq!(keys(&st["data"]), status_keys);
    assert_eq!(
        keys(&v["data"]["config"]),
        [
            "bot_username",
            "broadcast_enabled",
            "is_active",
            "rate_limit_per_minute"
        ]
    );
    let (_, v) = h.get("/telegram/api/config").await;
    assert_eq!(
        v["data"],
        json!({"has_token": false, "bot_username": null, "broadcast_enabled": true, "rate_limit_per_minute": 30, "is_active": false})
    );
    let (_, v) = h.get("/telegram/api/users").await;
    assert_eq!(keys(&v["data"]), ["stats", "total_commands", "users"]);
    h.link(42);
    let (_, v) = h.get("/telegram/api/users").await;
    let u = &v["data"]["users"][0];
    assert_eq!(
        keys(u),
        [
            "broker",
            "created_at",
            "first_name",
            "id",
            "last_command_at",
            "last_name",
            "notifications_enabled",
            "openalgo_username",
            "telegram_id",
            "telegram_username"
        ]
    );
    assert!(u["created_at"].as_str().unwrap().ends_with(" GMT"));
    // The token is never returned.
    h.post(
        "/telegram/config",
        json!({"token": TOKEN, "broadcast_enabled": false}),
    )
    .await;
    let (_, b) = h
        .raw(Method::GET, "/telegram/api/config", None, true, false, true)
        .await;
    assert!(!String::from_utf8_lossy(&b).contains("TEST-TOKEN"));
    let (s, v) = h
        .post("/telegram/broadcast", json!({"message": "hi"}))
        .await;
    assert_eq!(
        (s, v["message"].clone()),
        (StatusCode::FORBIDDEN, json!("Broadcast is disabled"))
    );
    let (s, v) = h.post("/telegram/user/42/unlink", json!({})).await;
    assert_eq!(
        (s, v),
        (
            StatusCode::OK,
            json!({"status": "success", "message": "User unlinked"})
        )
    );

    let (_, v) = h.get("/whatsapp/config").await;
    assert_eq!(keys(&v["data"]), ["config", "pair_state"]);
    assert_eq!(
        v["data"]["pair_state"],
        json!({"status": "idle", "qr_data_url": null, "pair_code": null, "error": null, "started_at": null, "paired_at": null})
    );
    for k in [
        "is_paired",
        "is_active",
        "own_jid",
        "owner_username",
        "broadcast_enabled",
        "is_running",
        "status_message",
        "rate_limit_per_minute",
    ] {
        assert!(v["data"]["config"].get(k).is_some(), "{}", k);
    }
    let (_, v) = h.get("/whatsapp/bot/status").await;
    assert_eq!(
        keys(&v["data"]),
        [
            "bot_username",
            "is_active",
            "is_paired",
            "is_running",
            "own_jid",
            "own_phone",
            "paired_at",
            "status_message"
        ]
    );
    let (_, v) = h.get("/whatsapp/stats?days=900").await;
    assert_eq!(
        v["data"],
        json!({"total_commands": 0, "by_command": {}, "days": 365})
    );
    let (_, v) = h.get("/whatsapp/users").await;
    assert_eq!(v, json!({"status": "success", "data": [], "count": 0}));
    let (s, v) = h
        .post("/whatsapp/config", json!({"rate_limit_per_minute": 7}))
        .await;
    assert_eq!(
        (s, v),
        (
            StatusCode::OK,
            json!({"status": "success", "message": "Configuration updated"})
        )
    );
}

// ------------------------------------------------------------ WhatsApp

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn whatsapp_unpaired_refuses_sends_and_starts() {
    let _serial = SERIAL.lock().await;
    let h = H::new(false);
    let (s, v) = h.post("/whatsapp/bot/start", json!({})).await;
    assert_eq!(
        (s, v),
        (
            StatusCode::BAD_REQUEST,
            json!({"status": "error", "message": "Device not paired. Pair from /whatsapp first."})
        )
    );
    for (p, b) in [
        (
            "/whatsapp/send",
            json!({"phone": "919876543210", "message": "x"}),
        ),
        ("/whatsapp/broadcast", json!({"message": "x"})),
        ("/whatsapp/test-message", json!({})),
    ] {
        let (s, v) = h.post(p, b).await;
        assert_eq!(
            (s, v["message"].clone()),
            (
                StatusCode::CONFLICT,
                json!("WhatsApp is not paired. Pair the device first to send messages.")
            ),
            "{}",
            p
        );
    }
    let (s, v) = h
        .api(
            "/api/v1/whatsapp/notify",
            json!({"apikey": h.key, "self": true, "message": "x"}),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert!(v["message"]
        .as_str()
        .unwrap()
        .starts_with("WhatsApp is not paired or not connected."));
    let (s, _) = h
        .api(
            "/api/v1/whatsapp/notify",
            json!({"apikey": "nope", "self": true, "message": "x"}),
        )
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, v) = h.post("/whatsapp/bot/stop", json!({})).await;
    assert_eq!(
        (s, v["message"].clone()),
        (StatusCode::OK, json!("Bot is not running"))
    );
    let (s, v) = h.post("/whatsapp/unlink", json!({})).await;
    assert_eq!(
        (s, v),
        (
            StatusCode::OK,
            json!({"status": "success", "message": "Device unlinked"})
        )
    );
    assert_eq!(
        h.events.named("whatsapp_status").last().unwrap(),
        &json!({"is_running": false, "is_paired": false, "status_message": null})
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn whatsapp_pairing_times_out_without_reaching_whatsapp() {
    let _serial = SERIAL.lock().await;
    let h = H::new(false);
    let (s, v) = h
        .post("/whatsapp/pair", json!({"phone": "+91 98765 43210"}))
        .await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert_eq!(v["message"], "Pairing started. Watch for QR or pair code.");
    assert_eq!(v["data"]["status"], "starting");
    let (s, v) = h.post("/whatsapp/pair", json!({})).await;
    assert_eq!(
        (s, v["message"].clone()),
        (
            StatusCode::BAD_REQUEST,
            json!("Pairing already in progress")
        )
    );
    assert!(
        wait_for(
            || h.ctx.messaging.whatsapp.pair_state().status == "failed",
            8000
        )
        .await
    );
    let (_, v) = h.get("/whatsapp/pair/status").await;
    assert_eq!(v["data"]["error"], PAIR_TIMEOUT_MESSAGE);
    let ev = h.events.named("whatsapp_pair_status");
    assert_eq!(ev.last().unwrap()["status"], "failed");
    assert!(wait_for(|| true, 0).await);
    let mut alive = (true, true);
    for _ in 0..200 {
        alive = h.ctx.messaging.whatsapp.tasks_alive().await;
        if !alive.0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(!alive.0 && !alive.1);
    assert!(!whatsapp::WhatsAppService::is_paired(&h.ctx));
}

/// Store a session as pairing would (a fresh device, not linked to a phone).
async fn fake_pairing(h: &H) {
    use openalgo_desktop_lib::messaging::whatsapp::store::SnapshotStore;
    use whatsapp_rust::wacore::store::traits::DeviceStore;
    let s = SnapshotStore::new();
    s.create().await.unwrap();
    let snap = s.export().unwrap();
    let c = h.ctx.sqlite.conn().unwrap();
    whatsapp::db::save_session(
        &c,
        &h.ctx.security,
        &snap,
        &whatsapp::db::Owner {
            own_jid: Some("919876543210@s.whatsapp.net"),
            own_phone: Some("919876543210"),
            owner_user_id: Some(1),
            owner_username: Some(USER),
        },
        h.ctx.now(),
    )
    .unwrap();
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn whatsapp_bot_start_stop_cycles_are_clean() {
    // Counts this process's descriptors: runs alone in a child process.
    crate::isolated!(whatsapp_bot_start_stop_cycles_are_clean);
    let _serial = SERIAL.lock().await;
    let h = H::new(false);
    fake_pairing(&h).await;
    let raw: String = h
        .ctx
        .sqlite
        .conn()
        .unwrap()
        .query_row(
            "SELECT CAST(session_blob AS TEXT) FROM whatsapp_config",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(raw.starts_with("v1:"));
    let (s, v) = h.post("/whatsapp/bot/start", json!({})).await;
    assert_eq!(
        (s, v["message"].clone()),
        (StatusCode::OK, json!("Bot started"))
    );
    let (s, v) = h.post("/whatsapp/bot/start", json!({})).await;
    assert_eq!(
        (s, v["message"].clone()),
        (StatusCode::OK, json!("Bot already running"))
    );
    assert!(h
        .events
        .named("whatsapp_status")
        .iter()
        .any(|p| p["is_running"] == true && p["is_paired"] == true));
    let (s, v) = h.post("/whatsapp/bot/stop", json!({})).await;
    assert_eq!(
        (s, v["message"].clone()),
        (StatusCode::OK, json!("Bot stopped"))
    );
    assert_eq!(h.ctx.messaging.whatsapp.tasks_alive().await, (false, false));

    count_without_the_pool(&h);
    let fds_before = open_fds();
    let tasks_before = h.ctx.task_count();
    for _ in 0..100 {
        let (ok, m) = h.ctx.messaging.whatsapp.start_bot(&h.ctx).await;
        assert!(ok, "{}", m);
        h.ctx.messaging.whatsapp.stop_bot(&h.ctx).await;
        assert_eq!(h.ctx.messaging.whatsapp.tasks_alive().await, (false, false));
    }
    // Give aborted client tasks a moment to release their sockets.
    tokio::time::sleep(Duration::from_millis(300)).await;
    let fds_after = open_fds();
    assert!(
        fds_after <= fds_before + 4,
        "fds {} -> {}: {:?}",
        fds_before,
        fds_after,
        open_files()
    );
    assert_eq!(h.ctx.task_count(), tasks_before);
    // Still paired, session intact.
    assert!(whatsapp::WhatsAppService::is_paired(&h.ctx));
    let (s, _) = h.post("/whatsapp/unlink", json!({})).await;
    assert_eq!(s, StatusCode::OK);
    assert!(!whatsapp::WhatsAppService::is_paired(&h.ctx));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn whatsapp_notify_validation_and_attachments_refused() {
    let _serial = SERIAL.lock().await;
    let h = H::new(false);
    fake_pairing(&h).await;
    let (ok, _) = h.ctx.messaging.whatsapp.start_bot(&h.ctx).await;
    assert!(ok);
    let k = h.key.clone();
    let cases = [
        (
            json!({"apikey": k, "message": "x"}),
            StatusCode::BAD_REQUEST,
            "Specify one of: 'self', 'username', 'phone', or 'phones'",
        ),
        (
            json!({"apikey": k, "phone": "12", "message": "x"}),
            StatusCode::BAD_REQUEST,
            "Invalid phone number",
        ),
        (
            json!({"apikey": k, "phones": "91", "message": "x"}),
            StatusCode::BAD_REQUEST,
            "'phones' must be a list",
        ),
        (
            json!({"apikey": k, "phones": ["1"], "message": "x"}),
            StatusCode::BAD_REQUEST,
            "No valid phones in list",
        ),
        (
            json!({"apikey": k, "self": true}),
            StatusCode::BAD_REQUEST,
            "Provide at least one of: message, image_path, document_path",
        ),
        (
            json!({"apikey": k, "self": true, "image_path": "/etc/passwd"}),
            StatusCode::BAD_REQUEST,
            "image_path is not allowed",
        ),
        (
            json!({"apikey": k, "username": "someone", "message": "x"}),
            StatusCode::NOT_FOUND,
            "Username not found or not linked to WhatsApp",
        ),
        (
            json!({"apikey": k, "self": true, "message": "x".repeat(4097)}),
            StatusCode::BAD_REQUEST,
            "Message must not exceed 4096 characters",
        ),
    ];
    for (body, code, message) in cases {
        let (s, v) = h.api("/api/v1/whatsapp/notify", body).await;
        assert_eq!((s, v["message"].clone()), (code, json!(message)));
    }
    let (s, v) = h
        .post(
            "/whatsapp/send",
            json!({"phone": "919876543210", "message": "x", "document_path": "/etc/hosts"}),
        )
        .await;
    assert_eq!(
        (s, v["message"].clone()),
        (
            StatusCode::BAD_REQUEST,
            json!("document_path is not allowed")
        )
    );
    // Fire-and-forget answers at once.
    let (s, v) = h
        .api(
            "/api/v1/whatsapp/notify",
            json!({"apikey": k, "username": USER, "message": "x", "wait_for_delivery": false}),
        )
        .await;
    assert_eq!(
        (s, v),
        (
            StatusCode::OK,
            json!({"status": "success", "message": "Queued for 1 recipient(s)", "queued": 1})
        )
    );
    h.ctx.messaging.whatsapp.stop_bot(&h.ctx).await;
    h.ctx.shutdown().await;
}
