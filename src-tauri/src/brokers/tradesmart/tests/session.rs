//! Intraday bars outside the market calendar's session fitted into it (web
//! tradesmart `_fit_to_session`), through the history service and the
//! shipped calendar's Muhurat session of 8 Nov 2026 (14:20 to 15:30, BFO to
//! 15:40). The bars are the shapes TradeSmart sent live: the /trading chart
//! refused 2m, 45m, 3h and 4h over each.

use super::{serve, tpseries, Fake};
use crate::brokers::common::symbols::tests::row;
use crate::brokers::common::symbols::SymbolResolver;
use crate::brokers::families::noren::{NorenBroker, NorenEndpoints};
use crate::brokers::tradesmart::config;
use crate::brokers::{Broker, BrokerRegistry};
use crate::services::market_data_service::history;
use crate::state::testing::TestCtx;
use crate::state::BrokerSession;
use chrono::{NaiveDate, TimeZone};
use chrono_tz::Asia::Kolkata;
use std::sync::Arc;

type Row = (String, f64, f64, f64, f64, i64);

/// The app signed in to TradeSmart, TPSeries answering `bars`.
async fn signed_in(bars: &[(&str, f64, f64, f64, f64, i64)]) -> TestCtx {
    let fake = Arc::new(Fake::default());
    *fake.tpseries.lock() = tpseries(bars);
    let host = serve(fake).await;
    let symbols = SymbolResolver::new();
    let endpoints = NorenEndpoints::rebased(config(), &host, "ws://127.0.0.1:1");
    let tradesmart = NorenBroker::with_endpoints(config(), symbols.clone(), endpoints);
    let t = crate::state::testing::build(
        BrokerRegistry::with_symbols(symbols, vec![Arc::new(tradesmart) as Arc<dyn Broker>]),
        chrono::Utc::now(),
    );
    t.ctx.load_symbol_cache(vec![
        row("RELIANCE", "RELIANCE-EQ", "NSE", "2885"),
        row("RELIANCE", "RELIANCE", "BSE", "500325"),
        row("USDINR29DEC26FUT", "USDINR29DEC26F", "CDS", "1001"),
        row("SENSEX31DEC26FUT", "SENSEX31DEC26F", "BFO", "1002"),
    ]);
    t.ctx.set_broker_session(Some(BrokerSession {
        broker_id: "tradesmart".into(),
        auth_token: crate::security::Secret::new("<USER_ID>:::token"),
        feed_token: None,
        user_id: "<USER_ID>".into(),
        user_name: None,
        authenticated_at: t.ctx.now(),
    }));
    t
}

/// `/api/v1/history` for `symbol` on 8 Nov 2026, read back as
/// `(DD HH:MM, open, high, low, close, volume)`.
async fn read(t: &TestCtx, symbol: &str, exchange: &str, interval: &str) -> Vec<Row> {
    let day = NaiveDate::from_ymd_opt(2026, 11, 8).unwrap();
    let r = history(&t.ctx, symbol, exchange, interval, day, day, "api").await;
    assert_eq!(r.status, 200, "{}", r.body);
    r.body["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            let ts = c["timestamp"].as_i64().unwrap();
            let t = Kolkata.timestamp_opt(ts, 0).unwrap();
            let n = |k: &str| c[k].as_f64().unwrap();
            let v = c["volume"].as_i64().unwrap();
            let t = t.format("%d %H:%M").to_string();
            (t, n("open"), n("high"), n("low"), n("close"), v)
        })
        .collect()
}

fn at(t: &str, o: f64, h: f64, l: f64, c: f64, v: i64) -> Row {
    (t.to_string(), o, h, l, c, v)
}

/// BSE's 15m series opened with a 14:15 bar on a 14:20 session, so 45m
/// had no bucket for it. The bar holds session trades: it moves to 14:20.
#[tokio::test]
async fn a_bse_bar_running_past_the_open_moves_to_it() {
    let t = signed_in(&[
        ("2026-11-08 14:15", 1500.0, 1510.0, 1495.0, 1505.0, 900),
        ("2026-11-08 14:30", 1505.0, 1508.0, 1501.0, 1503.0, 400),
    ])
    .await;
    assert_eq!(
        read(&t, "RELIANCE", "BSE", "15m").await,
        [
            at("08 14:20", 1500.0, 1510.0, 1495.0, 1505.0, 900),
            at("08 14:30", 1505.0, 1508.0, 1501.0, 1503.0, 400),
        ]
    );
}

/// NSE 1m sent the pre-open minutes before 14:20, so 2m failed: they are
/// left out and the session opens at the last of their closes.
#[tokio::test]
async fn nse_pre_open_minutes_set_the_session_open() {
    let t = signed_in(&[
        ("2026-11-08 14:05", 1490.0, 1490.0, 1490.0, 1490.0, 0),
        ("2026-11-08 14:19", 1498.0, 1498.0, 1498.0, 1498.0, 0),
        ("2026-11-08 14:20", 1500.0, 1502.0, 1499.0, 1501.0, 700),
    ])
    .await;
    assert_eq!(
        read(&t, "RELIANCE", "NSE", "1m").await,
        [at("08 14:20", 1498.0, 1502.0, 1498.0, 1501.0, 700)]
    );
}

/// CDS sent a bar stamped at the 15:30 close, so 45m, 3h and 4h failed:
/// it folds into the session's last bar.
#[tokio::test]
async fn a_cds_bar_at_the_close_folds_into_the_last_session_bar() {
    let t = signed_in(&[
        ("2026-11-08 15:15", 90.10, 90.15, 90.05, 90.12, 300),
        ("2026-11-08 15:30", 90.12, 90.20, 90.02, 90.18, 40),
    ])
    .await;
    assert_eq!(
        read(&t, "USDINR29DEC26FUT", "CDS", "15m").await,
        [at("08 15:15", 90.10, 90.20, 90.02, 90.18, 340)]
    );
}

/// BFO 1m sent a 15:41 bar after the 15:40 close, so 2m failed.
#[tokio::test]
async fn a_bfo_minute_after_the_close_folds_into_the_last_session_minute() {
    let t = signed_in(&[
        ("2026-11-08 15:39", 84400.0, 84410.0, 84390.0, 84405.0, 20),
        ("2026-11-08 15:41", 84405.0, 84420.0, 84400.0, 84415.0, 5),
    ])
    .await;
    assert_eq!(
        read(&t, "SENSEX31DEC26FUT", "BFO", "1m").await,
        [at("08 15:39", 84400.0, 84420.0, 84390.0, 84415.0, 25)]
    );
}

/// Other Noren members keep the bars after the close as TPSeries sent them.
#[test]
fn only_tradesmart_folds_bars_after_the_close() {
    use crate::brokers::types::{HistoryRequest, QuoteKey};
    let req = |interval: &str| HistoryRequest {
        key: QuoteKey::new("CDS", "USDINR29DEC26FUT"),
        interval: interval.into(),
        start: NaiveDate::from_ymd_opt(2026, 11, 8).unwrap(),
        end: NaiveDate::from_ymd_opt(2026, 11, 8).unwrap(),
    };
    let broker = |cfg| NorenBroker::new(cfg, SymbolResolver::new());
    assert!(broker(config()).history_folds_after_close(&req("15m")));
    assert!(!broker(config()).history_folds_after_close(&req("D")));
    for other in [
        crate::brokers::flattrade::config(),
        crate::brokers::shoonya::config(),
        crate::brokers::zebu::config(),
    ] {
        assert!(
            !broker(other).history_folds_after_close(&req("15m")),
            "{}",
            other.id
        );
    }
}
