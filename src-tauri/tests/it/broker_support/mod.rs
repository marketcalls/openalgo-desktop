//! A fake broker that answers every request with one scripted reply, for
//! the cross-adapter tables (`broker_order_outcomes`,
//! `broker_malformed_replies`, `broker_unread_routes`).

pub mod app;
pub mod held;

use axum::body::Bytes;
use axum::http::{StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::Router;
use openalgo_desktop_lib::brokers::angel::AngelBroker;
use openalgo_desktop_lib::brokers::common::symbols::{SymToken, SymbolResolver};
use openalgo_desktop_lib::brokers::{Broker, BrokerRegistry};
use openalgo_desktop_lib::clock::ManualClock;
use openalgo_desktop_lib::security::keystore::MemoryKeyStore;
use openalgo_desktop_lib::services::auth_service::AuthService;
use openalgo_desktop_lib::services::broker_auth_service::BrokerAuthService;
use openalgo_desktop_lib::state::{AppState, BrokerSession, OpenOptions};
use parking_lot::Mutex;
use serde_json::Value;
use std::sync::Arc;

/// What the fake answers.
#[derive(Clone)]
pub struct Answer {
    pub status: u16,
    pub body: String,
}

pub fn answer(status: u16, body: &str) -> Answer {
    Answer {
        status,
        body: body.to_string(),
    }
}

pub struct Fake {
    /// The answer to every request no route matches.
    pub answer: Arc<Mutex<Answer>>,
    /// Answers for the requests whose path and query contain a key,
    /// before `answer`.
    pub routes: Arc<Mutex<Vec<(&'static str, Answer)>>>,
    /// The path and query of every request, in order.
    pub calls: Arc<Mutex<Vec<String>>>,
    /// The JSON body of every request (`null` without one), in order: one
    /// for each of `calls`.
    pub bodies: Arc<Mutex<Vec<Value>>>,
    /// Every request's body as it came, one for each of `calls`.
    texts: Arc<Mutex<Vec<String>>>,
    pub base: String,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Fake {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Fake {
    /// Answer every request with `status` and `body` from now on.
    pub fn reply(&self, status: u16, body: &str) {
        *self.answer.lock() = answer(status, body);
    }

    /// Answer the requests whose path and query contain `key` with
    /// `status` and `body`, ahead of the default answer.
    pub fn route(&self, key: &'static str, status: u16, body: &str) {
        let mut routes = self.routes.lock();
        routes.retain(|(k, _)| *k != key);
        routes.push((key, answer(status, body)));
    }

    /// How many requests went to a path and query containing `key`.
    pub fn sent(&self, key: &str) -> usize {
        self.calls.lock().iter().filter(|c| c.contains(key)).count()
    }

    /// The JSON bodies sent to a path and query containing `key`, in order.
    pub fn bodies_to(&self, key: &str) -> Vec<Value> {
        let calls = self.calls.lock();
        calls
            .iter()
            .zip(self.bodies.lock().iter())
            .filter(|(c, b)| c.contains(key) && !b.is_null())
            .map(|(_, b)| b.clone())
            .collect()
    }

    /// The field `name` of the forms sent to a path and query containing
    /// `key`, in order.
    pub fn form_field_to(&self, key: &str, name: &str) -> Vec<String> {
        let calls = self.calls.lock();
        let texts = self.texts.lock();
        let forms = calls.iter().zip(texts.iter());
        let sent = forms.filter(|(c, _)| c.contains(key)).flat_map(|(_, t)| {
            let fields = url::form_urlencoded::parse(t.as_bytes()).into_owned();
            fields.collect::<Vec<_>>()
        });
        sent.filter(|(k, _)| k == name).map(|(_, v)| v).collect()
    }
}

pub async fn fake() -> Fake {
    let answer = Arc::new(Mutex::new(Answer {
        status: 200,
        body: "{}".into(),
    }));
    let routes: Arc<Mutex<Vec<(&'static str, Answer)>>> = Arc::default();
    let calls: Arc<Mutex<Vec<String>>> = Arc::default();
    let bodies: Arc<Mutex<Vec<Value>>> = Arc::default();
    let texts: Arc<Mutex<Vec<String>>> = Arc::default();
    let (a, r, c, b, t) = (
        answer.clone(),
        routes.clone(),
        calls.clone(),
        bodies.clone(),
        texts.clone(),
    );
    let app = Router::new().fallback(move |uri: Uri, body: Bytes| {
        let target = uri
            .path_and_query()
            .map_or_else(|| uri.path().to_string(), |p| p.to_string());
        {
            // Both under one lock, so a call and its body keep one place.
            let mut calls = c.lock();
            calls.push(target.clone());
            b.lock()
                .push(serde_json::from_slice(&body).unwrap_or(Value::Null));
            t.lock().push(String::from_utf8_lossy(&body).into_owned());
        }
        let a = r
            .lock()
            .iter()
            .find(|(p, _)| target.contains(p))
            .map(|(_, a)| a.clone())
            .unwrap_or_else(|| a.lock().clone());
        async move {
            let r: Response = (
                StatusCode::from_u16(a.status).unwrap(),
                [("content-type", "application/json")],
                a.body,
            )
                .into_response();
            r
        }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    Fake {
        answer,
        routes,
        calls,
        bodies,
        texts,
        base,
        task,
    }
}

/// A master with SBIN on NSE.
pub fn symbols() -> SymbolResolver {
    let r = SymbolResolver::new();
    r.load(vec![sbin()]);
    r
}

/// SBIN on NSE, as the brokers' masters list it.
pub fn sbin() -> SymToken {
    SymToken {
        symbol: "SBIN".into(),
        brsymbol: "SBIN-EQ".into(),
        name: "SBIN".into(),
        exchange: "NSE".into(),
        brexchange: "NSE".into(),
        token: "3045".into(),
        expiry: String::new(),
        strike: 0.0,
        lot_size: 1,
        instrument_type: "EQ".into(),
        tick_size: 0.05,
    }
}

/// The whole app, and what it needs to stay open.
pub struct App {
    pub ctx: Arc<AppState>,
    pub clock: Arc<ManualClock>,
    _dir: tempfile::TempDir,
}

/// The app in Live mode, signed in to `broker` with `auth_token`. The
/// adapter was built on `symbols`, which now holds `api_v1_support`'s
/// master.
pub fn app(symbols: SymbolResolver, broker: Arc<dyn Broker>, auth_token: &str) -> App {
    let dir = tempfile::tempdir().unwrap();
    let clock = ManualClock::new(crate::api_v1_support::session_time());
    let broker_id = broker.id().to_string();
    let ctx = AppState::open(
        dir.path(),
        OpenOptions {
            keystore: Arc::new(MemoryKeyStore::new()),
            clock: clock.clone(),
            brokers: Arc::new(BrokerRegistry::with_symbols(symbols, vec![broker])),
        },
    )
    .unwrap();
    ctx.load_symbol_cache(crate::api_v1_support::master());
    ctx.sqlite.set_analyze_mode(false).unwrap();
    AuthService::setup(&ctx, "trader", "trader@example.com", "Secret@123").unwrap();
    let session = BrokerSession {
        broker_id,
        auth_token: auth_token.into(),
        feed_token: None,
        user_id: "AB1234".into(),
        user_name: None,
        authenticated_at: ctx.now(),
    };
    BrokerAuthService::persist(&ctx, &session).unwrap();
    App {
        ctx,
        clock,
        _dir: dir,
    }
}

/// [`app`] at Angel One, which answers from `f`, with nothing in its order
/// and trade books.
pub fn app_at_angel(f: &Fake) -> App {
    let empty = r#"{"status":true,"message":"SUCCESS","errorcode":"","data":null}"#;
    f.route("getOrderBook", 200, empty);
    f.route("getTradeBook", 200, empty);
    let symbols = SymbolResolver::new();
    let angel = AngelBroker::with_base_url(symbols.clone(), &f.base);
    app(symbols, Arc::new(angel), "myapikey:jwt.token.sig")
}
