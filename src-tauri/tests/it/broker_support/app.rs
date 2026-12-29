//! The real app with one real adapter signed in against a local fake
//! broker, for tests that go through `/api/v1`.

use super::{sbin, Fake};
use crate::api_v1_support::{post_json, session_time};
use axum::extract::ConnectInfo;
use axum::http::StatusCode;
use http_body_util::BodyExt;
use openalgo_desktop_lib::brokers::common::symbols::SymbolResolver;
use openalgo_desktop_lib::brokers::{Broker, BrokerRegistry};
use openalgo_desktop_lib::clock::ManualClock;
use openalgo_desktop_lib::security::keystore::MemoryKeyStore;
use openalgo_desktop_lib::services::apikey_service::ApiKeyService;
use openalgo_desktop_lib::services::auth_service::AuthService;
use openalgo_desktop_lib::services::broker_auth_service::BrokerAuthService;
use openalgo_desktop_lib::state::{AppState, BrokerSession, OpenOptions};
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;
use tower::ServiceExt;

/// The app with one real adapter signed in, and its fake broker.
pub struct App {
    pub ctx: Arc<AppState>,
    pub clock: Arc<ManualClock>,
    key: String,
    pub fake: Fake,
    /// Where the adapter sends an order.
    pub place: &'static str,
    /// A fresh client address per request, so the per-IP limits never
    /// interfere.
    ip: AtomicU8,
    _dir: tempfile::TempDir,
}

impl App {
    pub async fn open(
        fake: Fake,
        broker: impl FnOnce(SymbolResolver, &str) -> Arc<dyn Broker>,
        token: String,
        place: &'static str,
    ) -> App {
        let dir = tempfile::tempdir().unwrap();
        crate::quick_store::prepare(dir.path());
        let symbols = SymbolResolver::new();
        let adapter = broker(symbols.clone(), &fake.base);
        let id = adapter.id().to_string();
        let clock = ManualClock::new(session_time());
        let ctx = AppState::open(
            dir.path(),
            OpenOptions {
                keystore: Arc::new(MemoryKeyStore::new()),
                clock: clock.clone(),
                brokers: Arc::new(BrokerRegistry::with_symbols(symbols, vec![adapter])),
            },
        )
        .unwrap();
        ctx.load_symbol_cache(vec![sbin()]);
        AuthService::setup(&ctx, "trader", "trader@example.com", "Secret@123").unwrap();
        let key = ApiKeyService::current(&ctx)
            .unwrap()
            .unwrap()
            .expose()
            .to_string();
        BrokerAuthService::persist(
            &ctx,
            &BrokerSession {
                broker_id: id,
                auth_token: token.into(),
                feed_token: None,
                user_id: "<USER_ID>".into(),
                user_name: None,
                authenticated_at: ctx.now(),
            },
        )
        .unwrap();
        App {
            ctx,
            clock,
            key,
            fake,
            place,
            ip: AtomicU8::new(1),
            _dir: dir,
        }
    }

    pub async fn post(&self, path: &str, mut body: Value) -> (StatusCode, Value) {
        body["apikey"] = json!(self.key);
        let mut req = post_json(path, body);
        let ip = self.ip.fetch_add(1, Ordering::Relaxed);
        req.extensions_mut()
            .insert(ConnectInfo(SocketAddr::from(([10, 0, 0, ip], 40000))));
        crate::with_host(&mut req, &self.ctx);
        let resp = openalgo_desktop_lib::server::app(self.ctx.clone())
            .oneshot(req)
            .await
            .unwrap();
        let status = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    pub async fn shutdown(self) {
        self.ctx.shutdown().await;
    }
}
