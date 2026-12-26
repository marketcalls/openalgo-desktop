//! Web `test/test_tradesmart_history_candles.py`'s cases from openalgo#2570
//! (`acc859d1e`) that need the adapter: today's daily bar from a quote
//! without a full price, and the session fit of bars TradeSmart sends
//! without a price, end to end through the adapter, the history service and
//! the app's own market calendar (9 Nov 2026, NSE 09:15 to 15:30). The
//! fit's own cases, on the web test's calendar windows, are in
//! `services/pre_open/session_fit_tests.rs`.

use super::*;
use crate::brokers::families::noren::data::today_candle;
use crate::brokers::types::Candle;
use crate::brokers::BrokerRegistry;
use crate::state::testing::{build, TestCtx};
use crate::state::BrokerSession;

/// A quote with every price (web `quote`), as `GetQuotes` answers it.
fn full_quote() -> Value {
    json!({"stat": "Ok", "o": "100.00", "h": "101.00", "l": "99.00", "lp": "100.50", "v": "1200"})
}

/// Web `test_today_candle_left_out_when_the_quote_lacks_a_price`, for every
/// Noren member: the web leaves the bar out for TradeSmart alone.
#[test]
fn today_candle_left_out_when_the_quote_lacks_a_price() {
    assert_eq!(
        today_candle(config(), &full_quote(), 7),
        Some(Candle {
            timestamp: 7,
            open: 100.0,
            high: 101.0,
            low: 99.0,
            close: 100.5,
            volume: 1200,
            oi: 0,
        })
    );
    for missing in ["o", "h", "l", "lp"] {
        for value in [json!("0.00"), Value::Null] {
            let mut q = full_quote();
            q[missing] = value.clone();
            assert_eq!(today_candle(config(), &q, 7), None, "{missing} {value}");
        }
    }
    let mut q = full_quote();
    q["l"] = json!("inf");
    assert_eq!(today_candle(config(), &q, 7), None);
    let mut before_the_open = full_quote();
    for price in ["o", "h", "l"] {
        before_the_open[price] = json!("0.00");
    }
    for cfg in [shoonya::config(), flattrade::config(), zebu::config()] {
        assert!(today_candle(cfg, &full_quote(), 7).is_some(), "{}", cfg.id);
        assert_eq!(today_candle(cfg, &before_the_open, 7), None, "{}", cfg.id);
    }
}

/// The app signed in to TradeSmart on its master, TPSeries answering
/// `rows`.
async fn signed_in(rows: Vec<Value>) -> TestCtx {
    let fake = Arc::new(Fake::default());
    *fake.tpseries.lock() = rows;
    let host = serve(fake).await;
    let symbols = SymbolResolver::new();
    let endpoints = NorenEndpoints::rebased(config(), &host, "ws://127.0.0.1:1");
    let tradesmart = NorenBroker::with_endpoints(config(), symbols.clone(), endpoints);
    let t = build(
        BrokerRegistry::with_symbols(symbols, vec![Arc::new(tradesmart) as Arc<dyn Broker>]),
        chrono::Utc::now(),
    );
    t.ctx.load_symbol_cache(tradesmart_master());
    t.ctx.set_broker_session(Some(BrokerSession {
        broker_id: "tradesmart".into(),
        auth_token: crate::security::Secret::new("<USER_ID>:::sess-tok"),
        feed_token: None,
        user_id: "<USER_ID>".into(),
        user_name: None,
        authenticated_at: t.ctx.now(),
    }));
    t
}

type Row = (String, f64, f64, f64, f64, i64);

/// `/api/v1/history` for RELIANCE on 9 Nov 2026, read back as `(HH:MM, o,
/// h, l, c, volume)`.
async fn history_of(rows: Vec<Value>, interval: &str) -> Vec<Row> {
    let t = signed_in(rows).await;
    let day = NaiveDate::from_ymd_opt(2026, 11, 9).unwrap();
    let r = crate::services::market_data_service::history(
        &t.ctx, "RELIANCE", "NSE", interval, day, day, "api",
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.body);
    r.body["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            let ts = c["timestamp"].as_i64().unwrap();
            let t = Kolkata
                .timestamp_opt(ts, 0)
                .unwrap()
                .format("%H:%M")
                .to_string();
            let n = |k: &str| c[k].as_f64().unwrap();
            (
                t,
                n("open"),
                n("high"),
                n("low"),
                n("close"),
                c["volume"].as_i64().unwrap(),
            )
        })
        .collect()
}

/// A TPSeries row on 9 Nov 2026 at `time` IST with `fields`.
fn bar(time: &str, fields: Value) -> Value {
    let mut row = json!({"stat": "Ok", "ssboe": ist(&format!("2026-11-09 {time}")).to_string()});
    for (k, v) in fields.as_object().unwrap() {
        row[k] = v.clone();
    }
    row
}

fn at(t: &str, o: f64, h: f64, l: f64, c: f64, v: i64) -> Row {
    (t.to_string(), o, h, l, c, v)
}

/// The fit through the history service and the shipped calendar: a 09:14
/// bar with trades (not the flat pre-open bar) is before the open, so it is
/// left out and its close opens the session; the 15:30 bar is at the close,
/// so it folds into 15:29.
#[tokio::test]
async fn bars_outside_the_session_are_fitted_into_it() {
    let rows = tpseries(&[
        ("2026-11-09 09:14", 1370.0, 1371.0, 1369.0, 1370.5, 500),
        ("2026-11-09 09:15", 1371.0, 1372.0, 1370.8, 1371.5, 1000),
        ("2026-11-09 15:29", 1380.0, 1381.0, 1379.0, 1380.5, 200),
        ("2026-11-09 15:30", 1380.5, 1382.0, 1380.0, 1381.0, 50),
    ]);
    assert_eq!(
        history_of(rows, "1m").await,
        [
            at("09:15", 1370.5, 1372.0, 1370.5, 1371.5, 1000),
            at("15:29", 1380.0, 1382.0, 1379.0, 1381.0, 250),
        ]
    );
}

/// Web `test_a_bar_without_a_price_outside_the_session_leaves_the_session_bar_intact`:
/// a bar at the close sent without a price is left out by the adapter, so
/// it never takes the session bar's close.
#[tokio::test]
async fn a_bar_without_a_price_outside_the_session_leaves_the_session_bar_intact() {
    let rows = vec![
        bar(
            "15:15",
            json!({"into": "88.10", "inth": "88.20", "intl": "88.05", "intc": "88.15",
                   "intv": "100", "oi": "7"}),
        ),
        bar(
            "15:30",
            json!({"into": "88.15", "inth": "88.30", "intl": "88.00", "intv": "40", "oi": "8"}),
        ),
    ];
    assert_eq!(
        history_of(rows, "15m").await,
        [at("15:15", 88.10, 88.20, 88.05, 88.15, 100)]
    );
}

/// Web `test_a_pre_open_bar_without_a_price_does_not_set_the_open`.
#[tokio::test]
async fn a_pre_open_bar_without_a_price_does_not_set_the_open() {
    let rows = vec![
        bar(
            "09:00",
            json!({"into": "1300", "inth": "1300", "intl": "1300", "intv": "0"}),
        ),
        bar(
            "09:15",
            json!({"into": "1302", "inth": "1305", "intl": "1301", "intc": "1304", "intv": "500"}),
        ),
    ];
    assert_eq!(
        history_of(rows, "15m").await,
        [at("09:15", 1302.0, 1305.0, 1301.0, 1304.0, 500)]
    );
}
