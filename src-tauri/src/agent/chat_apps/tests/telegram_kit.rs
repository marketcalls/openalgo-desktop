//! A trader with OpenAlgo's Telegram bot, against a fake Bot API on this
//! computer: what they send reaches the bot's own handler, and what it sends
//! is kept.

use crate::agent::chat::tests::{harness, within, Harness};
use crate::agent::testing::Reply;
use crate::messaging::channels::ChannelName;
use crate::messaging::telegram::bot::Bot;
use crate::messaging::telegram::{db, page};
use crate::security::Secret;
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::StatusCode;
use axum::routing::post;
use axum::{Json, Router};
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{watch, Notify};
use tokio::task::JoinHandle;

/// The trader's own Telegram account, and another one.
pub(crate) const TRADER: i64 = 5_550_001;
pub(crate) const STRANGER: i64 = 5_550_002;
pub(crate) const GROUP: i64 = -100_200;
const TOKEN: &str = "123456:TEST-TOKEN";
/// A new token of the same bot, and the token of another one.
pub(crate) const TOKEN_AGAIN: &str = "123456:NEXT-TOKEN";
pub(crate) const ANOTHER_BOT: &str = "654321:TEST-TOKEN";

/// What the bot asked of Telegram.
#[derive(Default)]
pub(crate) struct Fake {
    calls: Mutex<Vec<(String, Value)>>,
    /// The token the newest call came with.
    token: Mutex<String>,
    /// The next message is refused, until a second has passed.
    asks_for_a_pause: AtomicBool,
    /// The methods it refuses, each once what it waits for is let go.
    refuses: Mutex<HashMap<String, Arc<Notify>>>,
    arrived: watch::Sender<usize>,
}

async fn answer(
    State(fake): State<Arc<Fake>>,
    Path((bot, method)): Path<(String, String)>,
    body: axum::body::Bytes,
) -> (StatusCode, Json<Value>) {
    *fake.token.lock() = bot.trim_start_matches("bot").to_string();
    let asked = serde_json::from_slice(&body)
        .unwrap_or_else(|_| json!({"file": String::from_utf8_lossy(&body)}));
    let pause = method == "sendMessage" && fake.asks_for_a_pause.swap(false, Ordering::SeqCst);
    let n = {
        let mut calls = fake.calls.lock();
        calls.push((method.clone(), asked));
        calls.len()
    };
    fake.arrived.send_replace(n);
    if pause {
        let refused = json!({
            "ok": false,
            "error_code": 429,
            "description": "Too Many Requests: retry after 1",
            "parameters": {"retry_after": 1},
        });
        return (StatusCode::TOO_MANY_REQUESTS, Json(refused));
    }
    let refused = fake.refuses.lock().get(&method).cloned();
    if let Some(let_go) = refused {
        let_go.notified().await;
        let refused = json!({"ok": false, "error_code": 400, "description": "Bad Request"});
        return (StatusCode::BAD_REQUEST, Json(refused));
    }
    let result = json!({"message_id": n});
    (StatusCode::OK, Json(json!({"ok": true, "result": result})))
}

impl Fake {
    /// The token the newest call came with.
    pub fn last_token(&self) -> String {
        self.token.lock().clone()
    }

    /// Refuse the next message, and ask for a pause of a second.
    pub fn asks_for_a_pause(&self) {
        self.asks_for_a_pause.store(true, Ordering::SeqCst);
    }

    /// Refuse `method` from now on, each time once the test lets it.
    pub fn refuses(&self, method: &str) -> Arc<Notify> {
        let let_go = Arc::new(Notify::new());
        self.refuses.lock().insert(method.into(), let_go.clone());
        let_go
    }

    /// The methods that sent something, in order.
    pub fn sent(&self) -> Vec<String> {
        let calls = self.calls.lock();
        let methods = calls.iter().map(|(method, _)| method.clone());
        let sends = |method: &String| method.starts_with("send") && method != "sendChatAction";
        methods.filter(sends).collect()
    }

    /// What was asked with `method`, in order.
    pub fn of(&self, method: &str) -> Vec<Value> {
        let calls = self.calls.lock();
        let of = calls.iter().filter(|(asked, _)| asked == method);
        of.map(|(_, body)| body.clone()).collect()
    }

    /// What was asked with `method`, once that was `n` times.
    pub async fn asked(&self, method: &str, n: usize) -> Vec<Value> {
        let mut arrived = self.arrived.subscribe();
        let asked = arrived.wait_for(|_| self.of(method).len() >= n);
        within(&format!("{} {}", method, n), asked).await.unwrap();
        self.of(method)
    }

    /// The words of the first `n` messages sent, once they are.
    pub async fn told(&self, n: usize) -> Vec<String> {
        self.asked("sendMessage", n).await;
        self.texts()
    }

    /// The words of every message sent.
    pub fn texts(&self) -> Vec<String> {
        let sent = self.of("sendMessage");
        sent.iter()
            .map(|m| m["text"].as_str().unwrap().to_string())
            .collect()
    }
}

/// A message, as Telegram hands it to the bot.
pub(crate) fn message(from: i64, chat: i64, text: &str) -> Value {
    let kind = if chat == from { "private" } else { "group" };
    json!({"message": {
        "message_id": 1,
        "text": text,
        "chat": {"id": chat, "type": kind},
        "from": {"id": from, "first_name": "Asha", "username": "trader"},
    }})
}

/// What the button `label` of a sent message carries; none when it has none.
pub(crate) fn button(message: &Value, label: &str) -> Option<String> {
    let rows = message["reply_markup"]["inline_keyboard"].as_array()?;
    let mut buttons = rows.iter().flat_map(|row| row.as_array().unwrap());
    let named = buttons.find(|b| b["text"] == label)?;
    Some(named["callback_data"].as_str().unwrap().to_string())
}

/// A pressed button, as Telegram hands it to the bot.
pub(crate) fn press(from: i64, chat: i64, id: i64, data: &str) -> Value {
    json!({"callback_query": {
        "id": "q1",
        "data": data,
        "from": {"id": from, "first_name": "Asha", "username": "trader"},
        "message": {"message_id": id, "chat": {"id": chat}},
    }})
}

/// Nothing from `kind` waits to be read and no answer is being written or
/// followed.
pub(crate) async fn settled(h: &Harness, kind: ChannelName) {
    let app = h.ctx();
    let lane = app.agent.chat_apps().arrived().of(app, kind);
    let quiet = async {
        loop {
            app.agent.runs().wait_idle().await;
            tokio::time::sleep(Duration::from_millis(30)).await;
            if lane.pending() == 0 && app.agent.runs().running_ids().is_empty() {
                return;
            }
        }
    };
    within("the chats to be quiet", quiet).await;
    tokio::time::sleep(Duration::from_millis(60)).await;
}

pub(crate) struct Telegram {
    pub h: Harness,
    pub fake: Arc<Fake>,
    bot: tokio::sync::Mutex<Bot>,
    server: JoinHandle<()>,
}

impl Drop for Telegram {
    fn drop(&mut self) {
        self.server.abort();
    }
}

impl Telegram {
    /// A signed-in trader whose bot runs, and whose model answers `script`.
    pub async fn new(script: Vec<Reply>) -> Telegram {
        Telegram::over(harness(script).await).await
    }

    /// [`Telegram::new`] in an OpenAlgo that is set up already.
    pub async fn over(h: Harness) -> Telegram {
        let fake = Arc::new(Fake::default());
        let routes = Router::new()
            .route("/{bot}/{method}", post(answer))
            .layer(DefaultBodyLimit::disable())
            .with_state(fake.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, routes).await;
        });
        let telegram = &h.ctx().messaging.telegram;
        telegram.set_api_base(&base);
        let bot = Bot::new(telegram.api(h.ctx(), Secret::new(TOKEN)));
        let t = Telegram {
            h,
            fake,
            bot: tokio::sync::Mutex::new(bot),
            server,
        };
        t.bot_runs(true);
        t
    }

    /// The trader starts or stops the bot on the Telegram page.
    pub fn bot_runs(&self, on: bool) {
        self.configure(TOKEN, on);
    }

    /// The trader saves another token there. The bot of the one before reads
    /// on, as it does until it is stopped.
    pub fn token_is(&self, token: &str) {
        self.configure(token, true);
    }

    fn configure(&self, token: &str, on: bool) {
        let to = db::ConfigUpdate {
            token: Some(Some(token.into())),
            is_active: Some(on),
            bot_username: Some("openalgo_test_bot".into()),
            ..Default::default()
        };
        page::update_config(self.h.ctx(), to).unwrap();
    }

    /// Telegram hands the bot `update`.
    pub async fn gets(&self, update: Value) {
        let mut bot = self.bot.lock().await;
        bot.handle_update(self.h.ctx(), &update).await;
    }

    /// The trader writes in their private chat with the bot.
    pub async fn says(&self, text: &str) {
        self.gets(message(TRADER, TRADER, text)).await;
    }

    /// The trader presses a button of the message `id`.
    pub async fn presses(&self, id: i64, data: &str) {
        self.gets(press(TRADER, TRADER, id, data)).await;
    }

    /// What the bot answers the trader with, in one message.
    pub async fn told(&self, text: &str) -> String {
        let before = self.fake.texts().len();
        self.says(text).await;
        let after = self.fake.texts();
        assert_eq!(after.len(), before + 1, "{}: {:?}", text, after);
        after[before].clone()
    }

    /// A code made on the settings page.
    pub async fn code(&self) -> String {
        let (s, made) = self.h.json("POST", CODE, None).await;
        assert_eq!(s, StatusCode::OK, "{}", made);
        made["data"]["code"].as_str().unwrap().to_string()
    }

    /// The pairings as the settings page reads them.
    pub async fn listed(&self) -> Vec<Value> {
        let (s, v) = self.h.json("GET", "/agent/api/channels", None).await;
        assert_eq!(s, StatusCode::OK, "{}", v);
        v["data"]["channels"].as_array().unwrap().clone()
    }

    /// The trader switches the pairing on the settings page.
    pub async fn switch(&self, to: Value) {
        let (s, v) = self.h.json("PATCH", ONE, Some(to)).await;
        assert_eq!(s, StatusCode::OK, "{}", v);
    }

    pub async fn settled(&self) {
        settled(&self.h, ChannelName::Telegram).await;
    }

    /// The trader pairs their account.
    pub async fn pair(&self) {
        let code = self.code().await;
        let told = self.told(&format!("/pair {}", code)).await;
        assert!(
            told.starts_with("Paired with OpenAlgo as trader."),
            "{}",
            told
        );
    }
}

pub(crate) const ONE: &str = "/agent/api/channels/telegram";
pub(crate) const CODE: &str = "/agent/api/channels/telegram/code";
