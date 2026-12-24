//! Ports of the web's Nubra QA-audit tests (openalgo#2798, #2810):
//! `test_nubra_master_contract.py`, the session cases of
//! `test_nubra_history.py` and `test_nubra_margin.py`, their inputs as JSON
//! fixtures under `tests/fixtures/brokers/nubra/qa_audit/`; and what reaches
//! the log.

use super::master_contract::{missing_segments, newest_listing_wins, parse_indexes, parse_refdata};
use super::{mapping, NubraBroker};
use crate::brokers::common::history::{keep_session_candles, session_exchange};
use crate::brokers::common::streaming::{
    FeedMode, FeedSubscription, Message, OrderFeed, PrepareError,
};
use crate::brokers::common::symbols::SymbolResolver;
use crate::brokers::types::{Candle, HistoryRequest, QuoteKey, SymbolData};
use crate::brokers::Broker;
use chrono::{NaiveDate, NaiveTime};
use serde_json::Value;

macro_rules! fixture {
    ($name:literal) => {
        include_str!(concat!(
            "../../../tests/fixtures/brokers/nubra/qa_audit/",
            $name
        ))
    };
}

fn j(s: &str) -> Value {
    serde_json::from_str(s).unwrap()
}

// ---------------------------------------------------------------------------
// Master contract (test_nubra_master_contract.py)
// ---------------------------------------------------------------------------

fn sym(symbol: &str, exchange: &str, token: &str) -> SymbolData {
    SymbolData {
        symbol: symbol.into(),
        brsymbol: symbol.into(),
        name: symbol.into(),
        exchange: exchange.into(),
        brexchange: "NSE".into(),
        token: token.into(),
        expiry: String::new(),
        strike: 0.0,
        lot_size: 1,
        instrument_type: "EQ".into(),
        tick_size: 0.05,
    }
}

#[test]
fn only_the_eq_suffix_is_stripped_and_never_into_a_duplicate() {
    let v = j(fixture!("refdata.json"));
    let rows = parse_refdata(v["refdata"].as_array().unwrap());
    let by_token = |t: &str| rows.iter().find(|r| r.token == t).unwrap();
    assert_eq!(
        (
            by_token("1").symbol.as_str(),
            by_token("1").brsymbol.as_str()
        ),
        ("RELIANCE", "RELIANCE-EQ")
    );
    // ABC is already a stock on NSE: ABC-EQ keeps its suffix.
    assert_eq!(by_token("2").symbol, "ABC-EQ");
    assert_eq!(by_token("3").symbol, "ABC");
    assert_eq!(by_token("4").symbol, "HFCL-BE");
    assert!(rows.iter().all(|r| r.instrument_type == "EQ"));
    // A blank name falls back to the symbol.
    assert_eq!(
        (by_token("5").symbol.as_str(), by_token("5").name.as_str()),
        ("XYZ", "XYZ")
    );
}

#[test]
fn indices_are_typed_eq() {
    let rows = parse_indexes(
        "EXCHANGE,INDEX_SYMBOL,ZANSKAR_INDEX_SYMBOL,INDEX_NAME\nNSE,NIFTY,NIFTY,Nifty 50\n",
    );
    let got: Vec<(&str, &str)> = rows
        .iter()
        .map(|r| (r.instrument_type.as_str(), r.exchange.as_str()))
        .collect();
    assert_eq!(got, [("EQ", "NSE_INDEX")]);
}

#[test]
fn the_newest_listing_wins_a_duplicate_symbol_in_the_files_order() {
    // Highest token compared as text, as the web's string sort: "9" > "10".
    let kept = newest_listing_wins(vec![sym("DUP", "NSE", "9"), sym("DUP", "NSE", "10")]);
    let got: Vec<(&str, &str)> = kept
        .iter()
        .map(|r| (r.symbol.as_str(), r.token.as_str()))
        .collect();
    assert_eq!(got, [("DUP", "9")]);

    let kept = newest_listing_wins(vec![
        sym("ZED", "NSE", "5"),
        sym("NIFTY", "NSE_INDEX", "NIFTY"),
        sym("ABC", "NSE", "7"),
        sym("ZED", "NSE", "6"),
        sym("ZED", "BSE", "1"),
    ]);
    let got: Vec<(&str, &str, &str)> = kept
        .iter()
        .map(|r| (r.symbol.as_str(), r.exchange.as_str(), r.token.as_str()))
        .collect();
    assert_eq!(
        got,
        [
            ("NIFTY", "NSE_INDEX", "NIFTY"),
            ("ABC", "NSE", "7"),
            ("ZED", "NSE", "6"),
            ("ZED", "BSE", "1"),
        ]
    );
}

#[test]
fn a_segment_that_parses_to_no_rows_is_named() {
    let all: Vec<SymbolData> = ["NSE", "NFO", "BSE", "MCX", "NSE_INDEX", "BSE_INDEX"]
        .iter()
        .map(|ex| sym("X", ex, "1"))
        .collect();
    assert!(missing_segments(&all).is_empty());
    // BFO is not required: Nubra may list no BSE derivatives on a day.
    let no_index: Vec<SymbolData> = all
        .iter()
        .filter(|r| !r.exchange.ends_with("_INDEX") && r.exchange != "MCX")
        .cloned()
        .collect();
    assert_eq!(
        missing_segments(&no_index),
        ["MCX", "NSE_INDEX", "BSE_INDEX"]
    );
}

// ---------------------------------------------------------------------------
// History (test_nubra_history.py)
// ---------------------------------------------------------------------------

fn ist_epoch(day: NaiveDate, hhmm: &str) -> i64 {
    let t = NaiveTime::parse_from_str(hhmm, "%H:%M").unwrap();
    day.and_time(t).and_utc().timestamp() - 19_800
}

fn hhmm(ts: i64) -> String {
    chrono::DateTime::from_timestamp(ts + 19_800, 0)
        .unwrap()
        .format("%H:%M")
        .to_string()
}

fn flat(ts: i64) -> Candle {
    Candle {
        timestamp: ts,
        open: 1.0,
        high: 1.0,
        low: 1.0,
        close: 1.0,
        ..Default::default()
    }
}

#[test]
fn history_keeps_only_the_session_candles_of_the_web_cases() {
    let v = j(fixture!("session.json"));
    let day = NaiveDate::parse_from_str(v["day"].as_str().unwrap(), "%Y-%m-%d").unwrap();
    let nubra = NubraBroker::new(SymbolResolver::new());
    for case in v["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let exchange = case["exchange"].as_str().unwrap();
        let interval = case["interval"].as_str().unwrap();
        let calendar = case.get("calendar").unwrap_or(&v["calendar"]);
        let sent: Vec<Candle> = case["sent"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| flat(ist_epoch(day, t.as_str().unwrap())))
            .collect();
        let req = HistoryRequest {
            key: QuoteKey::new(exchange, "X"),
            interval: interval.into(),
            start: day,
            end: day,
        };
        // What the history service does with the adapter's answer.
        let out = match nubra.history_session_bar_seconds(&req) {
            None => sent,
            Some(secs) => keep_session_candles(sent, secs, |d| {
                let w = calendar.get(session_exchange(exchange))?;
                Some((ist_epoch(d, w[0].as_str()?), ist_epoch(d, w[1].as_str()?)))
            }),
        };
        let kept: Vec<String> = out.iter().map(|c| hhmm(c.timestamp)).collect();
        let want: Vec<&str> = case["kept"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t.as_str().unwrap())
            .collect();
        assert_eq!(kept, want, "{name}");
    }
}

#[test]
fn a_candle_moved_to_the_open_merges_with_one_already_there() {
    let day = NaiveDate::from_ymd_opt(2026, 12, 11).unwrap();
    let bar = |hm: &str, o: f64, h: f64, l: f64, c: f64, v: i64, oi: i64| Candle {
        timestamp: ist_epoch(day, hm),
        open: o,
        high: h,
        low: l,
        close: c,
        volume: v,
        oi,
    };
    let out = keep_session_candles(
        vec![
            bar("09:00", 10.0, 12.0, 9.0, 11.0, 5, 1),
            bar("09:15", 11.0, 13.0, 10.0, 12.0, 7, 2),
        ],
        1800,
        |d| Some((ist_epoch(d, "09:15"), ist_epoch(d, "15:30"))),
    );
    assert_eq!(out, [bar("09:15", 10.0, 13.0, 9.0, 12.0, 12, 2)]);
}

// ---------------------------------------------------------------------------
// Margin (test_nubra_margin.py)
// ---------------------------------------------------------------------------

#[test]
fn margin_amounts_are_converted_from_paise_to_rupees() {
    let v = j(fixture!("margin.json"));
    for case in v["cases"].as_array().unwrap() {
        let m = mapping::margin(&case["reply"]).unwrap();
        let name = case["name"].as_str().unwrap();
        assert_eq!(
            (m.total_margin_required, m.span_margin, m.exposure_margin),
            (
                case["total_margin_required"].as_f64().unwrap(),
                case["span_margin"].as_f64().unwrap(),
                case["exposure_margin"].as_f64().unwrap()
            ),
            "{name}"
        );
        assert_eq!(m.total_charges, case["total_charges"].as_f64(), "{name}");
    }
    assert_eq!(
        mapping::margin(&v["refused"]["reply"]).unwrap_err(),
        v["refused"]["message"].as_str().unwrap()
    );
}

// ---------------------------------------------------------------------------
// Logs (web openalgo#2810: the session token in subscribe and login lines)
// ---------------------------------------------------------------------------

/// Everything the crate logs while a test runs.
#[derive(Clone, Default)]
struct LogBuf(std::sync::Arc<parking_lot::Mutex<Vec<u8>>>);

impl std::io::Write for LogBuf {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().extend_from_slice(b);
        Ok(b.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Both sockets have the session token in their address, the order socket in its
/// first frame too, and every request in its header; none of it is logged, at
/// any level this crate logs at.
#[tokio::test]
async fn no_session_token_reaches_the_log() {
    const TOKEN: &str = "SENTINELSESSION9f3a";
    let buf = LogBuf::default();
    let writer = buf.clone();
    let filter = format!(
        "{},openalgo_desktop_lib=trace",
        crate::startup::log_filter(true)
    );
    let subscriber = tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::new(filter))
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    // Thread-local: the test runtime is single-threaded.
    crate::test_log::keep_every_log_line_reachable();
    let _guard = tracing::subscriber::set_default(subscriber);

    // Nothing Nubra is asked for here can be reached.
    let symbols = SymbolResolver::new();
    symbols.load(parse_indexes(
        "EXCHANGE,INDEX_SYMBOL,ZANSKAR_INDEX_SYMBOL,INDEX_NAME\nNSE,NIFTY,NIFTY,Nifty 50\n",
    ));
    let b = NubraBroker::with_base_url(symbols, "http://127.0.0.1:1").with_fast_timings();
    let auth = crate::brokers::types::AuthToken::new(TOKEN);
    let key = QuoteKey::new("NSE_INDEX", "NIFTY");
    assert!(b.get_quote(&auth, &key).await.is_err());
    let day = NaiveDate::from_ymd_opt(2026, 12, 11).unwrap();
    let req = HistoryRequest {
        key,
        interval: "1m".into(),
        start: day,
        end: day,
    };
    assert!(b.get_history(&auth, &req).await.is_err());

    // Both sockets, sent back the token they were opened with, and the price
    // feed's read of a previous close.
    let mut prices = b.create_feed(&auth).unwrap();
    let OrderFeed::Socket(mut orders) = b.create_order_feed(&auth).unwrap() else {
        panic!("Nubra has an order socket")
    };
    for feed in [&mut prices, &mut orders] {
        assert_eq!(feed.prepare().await, Err(PrepareError::Unavailable));
        feed.parse(&Message::Text(format!("invalid token {TOKEN}")));
        feed.parse(&Message::Binary(vec![0x1a, 0x05, 0x01]));
    }
    prices.subscribe_frames(&[FeedSubscription {
        symbol: "NIFTY".into(),
        exchange: "NSE_INDEX".into(),
        token: "NIFTY".into(),
        brsymbol: "NIFTY".into(),
        brexchange: "NSE".into(),
        mode: FeedMode::Quote,
        depth: 5,
    }]);
    let read = std::future::poll_fn(|cx| prices.poll_aside(cx)).await;
    assert!(read.is_empty(), "the close could not be read");

    let out = String::from_utf8_lossy(&buf.0.lock()).to_string();
    for line in [
        "Nubra's socket addresses could not be read",
        "Nubra market data: \"invalid token <redacted>\"",
        "Nubra order updates: \"invalid token <redacted>\"",
        "Nubra's previous closes could not be read",
    ] {
        assert!(out.contains(line), "{line}:\n{out}");
    }
    assert!(
        !out.contains(TOKEN),
        "the session token reached the log:\n{out}"
    );
}
