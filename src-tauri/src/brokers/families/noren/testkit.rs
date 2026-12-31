//! A Noren member's history end to end, for its tests: the member signed in
//! against a local fake broker, read through the history service and the
//! app's own market calendar (Muhurat on 8 Nov 2026, 14:20 to 15:30).

use super::{NorenBroker, NorenConfig, NorenEndpoints};
use crate::brokers::common::symbols::{SymToken, SymbolResolver};
use crate::brokers::{Broker, BrokerRegistry};
use crate::services::market_data_service::history;
use crate::state::testing::{build, TestCtx};
use crate::state::BrokerSession;
use axum::{Json, Router};
use chrono::{NaiveDate, TimeZone};
use chrono_tz::Asia::Kolkata;
use serde_json::Value;
use std::sync::Arc;
use tokio_util::task::AbortOnDropHandle;

/// A bar as read back: `DD HH:MM:SS` IST, open, high, low, close, volume.
pub(crate) type Row = (String, f64, f64, f64, f64, i64);

pub(crate) fn at(t: &str, o: f64, h: f64, l: f64, c: f64, v: i64) -> Row {
    (t.to_string(), o, h, l, c, v)
}

/// The app signed in to one member; the fake broker stops with it.
pub(crate) struct HistoryKit {
    pub(crate) app: TestCtx,
    _broker: AbortOnDropHandle<()>,
}

impl HistoryKit {
    /// `cfg`'s broker with `master`, answering every request with `rows`, as
    /// the web's tests patch the chart call.
    pub(crate) async fn new(
        cfg: &'static NorenConfig,
        master: Vec<SymToken>,
        rows: Vec<Value>,
    ) -> Self {
        let answer = Router::new().fallback(move || {
            let rows = rows.clone();
            async move { Json(Value::Array(rows)) }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let host = format!("http://{}", listener.local_addr().unwrap());
        let broker = AbortOnDropHandle::new(tokio::spawn(async move {
            let _ = axum::serve(listener, answer).await;
        }));
        let symbols = SymbolResolver::new();
        let endpoints = NorenEndpoints::rebased(cfg, &host, "ws://127.0.0.1:9");
        let member = NorenBroker::with_endpoints(cfg, symbols.clone(), endpoints);
        let app = build(
            BrokerRegistry::with_symbols(symbols, vec![Arc::new(member) as Arc<dyn Broker>]),
            chrono::Utc::now(),
        );
        app.ctx.load_symbol_cache(master);
        app.ctx.set_broker_session(Some(BrokerSession {
            broker_id: cfg.id.into(),
            auth_token: crate::security::Secret::new("<USER_ID>:::token"),
            feed_token: None,
            user_id: "<USER_ID>".into(),
            user_name: None,
            authenticated_at: app.ctx.now(),
        }));
        Self {
            app,
            _broker: broker,
        }
    }

    /// `/api/v1/history` for `symbol` on `exchange`, `from` to `to`.
    pub(crate) async fn read(
        &self,
        (exchange, symbol): (&str, &str),
        interval: &str,
        (from, to): (NaiveDate, NaiveDate),
    ) -> Vec<Row> {
        let r = history(&self.app.ctx, symbol, exchange, interval, from, to, "api").await;
        assert_eq!(r.status, 200, "{}", r.body);
        r.body["data"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| {
                let ts = c["timestamp"].as_i64().unwrap();
                let t = Kolkata.timestamp_opt(ts, 0).unwrap();
                let n = |k: &str| c[k].as_f64().unwrap();
                at(
                    &t.format("%d %H:%M:%S").to_string(),
                    n("open"),
                    n("high"),
                    n("low"),
                    n("close"),
                    c["volume"].as_i64().unwrap(),
                )
            })
            .collect()
    }
}
