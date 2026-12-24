//! Ports of the web's Nubra QA-audit tests (openalgo#2798, #2810):
//! `test_nubra_master_contract.py`, `test_nubra_history.py`,
//! `test_nubra_quotes_prev_close.py`, `test_nubra_websocket_subscriptions.py`
//! and `test_nubra_margin.py`, their inputs as JSON fixtures under
//! `tests/fixtures/brokers/nubra/qa_audit/`. Feed frames are built here with
//! nanosecond timestamps and broker names.

use super::data::{self, IndexSnapshot};
use super::master_contract::{missing_segments, newest_listing_wins, parse_indexes, parse_refdata};
use super::proto::{self, MarketFrame};
use super::streaming::{self, NubraFeed};
use super::{mapping, NubraBroker};
use crate::brokers::common::history::{keep_session_candles, session_exchange};
use crate::brokers::common::streaming::{
    BrokerFeed, FeedEvent, FeedMode, FeedSubscription, Message,
};
use crate::brokers::common::symbols::SymbolResolver;
use crate::brokers::types::{Candle, HistoryRequest, QuoteKey, SymbolData};
use crate::brokers::Broker;
use chrono::{NaiveDate, NaiveTime};
use prost::Message as _;
use serde_json::{json, Value};
use std::collections::BTreeMap;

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

#[test]
fn a_future_history_asks_for_and_carries_its_open_interest() {
    let v = j(fixture!("timeseries.json"));
    let fut = data::history_body("NSE", "FUT", "NIFTY26DECFUT", "a", "b", "1m");
    assert_eq!(
        fut["query"][0]["fields"],
        json!([
            "open",
            "high",
            "low",
            "close",
            "tick_volume",
            "cumulative_oi"
        ])
    );
    let opt = data::history_body("MCX", "OPT", "X", "a", "b", "1m");
    assert!(opt["query"][0]["fields"]
        .as_array()
        .unwrap()
        .contains(&json!("cumulative_oi")));
    for kind in ["STOCK", "INDEX"] {
        let body = data::history_body("NSE", kind, "X", "a", "b", "1m");
        assert!(
            !body["query"][0]["fields"]
                .as_array()
                .unwrap()
                .contains(&json!("cumulative_oi")),
            "{kind}"
        );
    }
    let mut c = BTreeMap::new();
    data::merge_chart(&v["future_with_oi"], "NIFTY26DECFUT", &mut c).unwrap();
    let out = data::finish_candles(c, "1m");
    let got: Vec<(i64, f64, i64, i64)> = out
        .iter()
        .map(|c| (c.timestamp, c.close, c.volume, c.oi))
        .collect();
    assert_eq!(got, [(1_796_960_700, 26050.0, 150, 11_561_160)]);
}

#[test]
fn a_window_before_the_contract_listed_is_empty_not_an_error() {
    let v = j(fixture!("timeseries.json"));
    let mut c = BTreeMap::new();
    assert_eq!(
        data::merge_chart(&v["no_candles"], "NIFTY26DECFUT", &mut c),
        Ok(())
    );
    assert!(c.is_empty());
    // An empty early window does not hide a later one's candles.
    data::merge_chart(&v["future_with_oi"], "NIFTY26DECFUT", &mut c).unwrap();
    assert_eq!(c.len(), 1);
    // Any other rejection is still reported.
    assert_eq!(
        data::merge_chart(&v["other_rejection"], "NIFTY26DECFUT", &mut BTreeMap::new()),
        Err("invalid field cumulative_oi".to_string())
    );
}

#[test]
fn a_negative_tick_volume_is_zero_with_its_prices() {
    let v = j(fixture!("timeseries.json"));
    let mut c = BTreeMap::new();
    data::merge_chart(&v["negative_volume"], "NIFTY26DECFUT", &mut c).unwrap();
    let out = data::finish_candles(c, "5m");
    let got: Vec<(i64, f64, i64)> = out
        .iter()
        .map(|c| (c.timestamp, c.close, c.volume))
        .collect();
    assert_eq!(got, [(1_797_005_700, 26050.0, 0)]);
}

#[test]
fn second_and_daily_history_are_fetched_in_nubras_largest_windows() {
    assert_eq!(data::chunk_days("1s"), 1);
    assert_eq!(data::chunk_days("D"), 3650);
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
// Index quote (test_nubra_quotes_prev_close.py)
// ---------------------------------------------------------------------------

fn index_entry(name: &str, value: i64, prev_close: i64, ts: i64) -> proto::WebSocketMsgIndex {
    proto::WebSocketMsgIndex {
        indexname: name.into(),
        timestamp: ts,
        index_value: value,
        high_index_value: value + 500,
        low_index_value: value - 500,
        prev_close,
        exchange: "NSE".into(),
        ..Default::default()
    }
}

fn index_frame(entries: Vec<proto::WebSocketMsgIndex>) -> Vec<u8> {
    let m = proto::BatchWebSocketIndexMessage {
        timestamp: 0,
        indexes: entries,
        instruments: Vec::new(),
    };
    proto::wrap("BatchWebSocketIndexMessage", m.encode_to_vec())
}

fn bucket_frame(name: &str, open: i64, close: i64) -> Vec<u8> {
    let m = proto::BatchWebSocketIndexBucketMessage {
        timestamp: 0,
        indexes: vec![proto::WebSocketMsgIndexBucket {
            indexname: name.into(),
            exchange: "NSE".into(),
            open,
            high: close + 100,
            low: open - 100,
            close,
            cumulative_volume: 5,
            ..Default::default()
        }],
        instruments: Vec::new(),
    };
    proto::wrap("BatchWebSocketIndexBucketMessage", m.encode_to_vec())
}

fn decoded(raw: &[u8]) -> MarketFrame {
    proto::decode_market(raw).unwrap()
}

#[test]
fn an_index_quote_carries_the_index_channels_previous_close() {
    let wanted = [data::feed_name("NIFTY")];
    let mut snap = IndexSnapshot::default();
    // The candle channel alone has the open but no previous close: the
    // quote was always 0 before (QA QT-05).
    snap.apply(
        &decoded(&bucket_frame("Nifty 50", 2_585_525, 2_595_230)),
        &wanted,
    );
    assert!(snap.complete(false));
    assert!(!snap.complete(true));
    assert_eq!(snap.quote().unwrap().close, 0.0);

    snap.apply(
        &decoded(&index_frame(vec![index_entry(
            "NIFTY", 2_595_230, 2_592_180, 0,
        )])),
        &wanted,
    );
    assert!(snap.complete(true));
    let q = snap.quote().unwrap();
    assert_eq!((q.ltp, q.open, q.close), (25952.3, 25855.25, 25921.8));
    assert_eq!((q.high, q.low), (25957.3, 25947.3));
    assert_eq!(q.change, 30.5);
    // Once the index channel has spoken the candle only moves the open.
    snap.apply(
        &decoded(&bucket_frame("NIFTY", 2_585_000, 2_600_000)),
        &wanted,
    );
    let q = snap.quote().unwrap();
    assert_eq!((q.ltp, q.open), (25952.3, 25850.0));
}

#[test]
fn an_index_snapshot_holds_both_channels_under_the_short_name() {
    let subs = data::index_snapshot_frames("batch_subscribe", "TOK", "NIFTY", "NSE");
    assert_eq!(
        subs,
        [
            r#"batch_subscribe TOK index_bucket {"instruments":[],"indexes":["NIFTY"]} 1m NSE"#,
            r#"batch_subscribe TOK index {"instruments":[],"indexes":["NIFTY"]} NSE"#,
        ]
    );
    let unsubs = data::index_snapshot_frames("batch_unsubscribe", "TOK", "SENSEX", "BSE");
    assert!(unsubs[0].starts_with("batch_unsubscribe TOK index_bucket "));
    assert!(unsubs[1].starts_with("batch_unsubscribe TOK index "));
}

#[test]
fn nothing_for_another_index_reaches_a_snapshot() {
    let mut snap = IndexSnapshot::default();
    snap.apply(
        &decoded(&index_frame(vec![index_entry(
            "SENSEX", 8_000_000, 7_990_000, 0,
        )])),
        &[data::feed_name("NIFTY")],
    );
    assert!(snap.quote().is_none());
}

// ---------------------------------------------------------------------------
// Feed (test_nubra_websocket_subscriptions.py)
// ---------------------------------------------------------------------------

fn listed() -> Vec<FeedSubscription> {
    let v = j(fixture!("feed.json"));
    v["listed"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| FeedSubscription {
            symbol: r["symbol"].as_str().unwrap().into(),
            exchange: r["exchange"].as_str().unwrap().into(),
            token: r["token"].as_str().unwrap().into(),
            brsymbol: r["brsymbol"].as_str().unwrap().into(),
            brexchange: String::new(),
            mode: FeedMode::Quote,
            depth: 5,
        })
        .collect()
}

fn listed_one(symbol: &str, exchange: &str) -> FeedSubscription {
    listed()
        .into_iter()
        .find(|s| s.symbol == symbol && s.exchange == exchange)
        .unwrap()
}

fn index_names(frames: &[Message]) -> Vec<String> {
    frames
        .iter()
        .filter_map(|m| match m {
            Message::Text(t) if t.contains(" index {") => {
                let start = t.find("\"indexes\":")? + "\"indexes\":".len();
                let end = t[start..].find(']')? + start + 1;
                Some(t[start..end].to_string())
            }
            _ => None,
        })
        .collect()
}

fn ticks(events: &[FeedEvent]) -> Vec<(String, String, i64)> {
    events
        .iter()
        .filter_map(|e| match e {
            FeedEvent::Tick(t) => Some((t.symbol.clone(), t.exchange.clone(), t.timestamp_ms)),
            _ => None,
        })
        .collect()
}

#[test]
fn every_symbol_is_subscribed_under_its_broker_symbol() {
    for s in listed() {
        let mut f = NubraFeed::new("wss://x", "TOK", SymbolResolver::new());
        let names = index_names(&f.subscribe_frames(std::slice::from_ref(&s)));
        assert_eq!(names, [format!("[\"{}\"]", s.brsymbol)], "{}", s.symbol);
        assert_eq!(streaming::subscription_name(&s), s.brsymbol);
    }
    // Indices by their short name, never the display name Nubra now
    // refuses with "invalid request body" (openalgo#2810).
    let mut f = NubraFeed::new("wss://x", "TOK", SymbolResolver::new());
    let frames = f.subscribe_frames(&[
        listed_one("NIFTY", "NSE_INDEX"),
        listed_one("SENSEX", "BSE_INDEX"),
    ]);
    let names = index_names(&frames);
    assert_eq!(names, [r#"["SENSEX"]"#, r#"["NIFTY"]"#]);
    assert!(frames
        .iter()
        .all(|m| !matches!(m, Message::Text(t) if t.contains("Nifty") || t.contains("Bse "))));
}

#[test]
fn an_instrument_streams_under_its_broker_symbol_in_milliseconds() {
    for (symbol, exchange) in [
        ("CRUDEOIL18DEC26FUT", "MCX"),
        ("NIFTY29DEC26FUT", "NFO"),
        ("RELIANCE", "NSE"),
    ] {
        let s = listed_one(symbol, exchange);
        let mut f = NubraFeed::new("wss://x", "TOK", SymbolResolver::new());
        f.subscribe_frames(std::slice::from_ref(&s));
        let raw = index_frame(vec![index_entry(
            &s.brsymbol,
            2_595_230,
            2_601_670,
            1_797_249_462_000_000_000,
        )]);
        let ev = f.parse(&Message::Binary(raw));
        assert_eq!(
            ticks(&ev),
            [(symbol.to_string(), exchange.to_string(), 1_797_249_462_000)],
            "{symbol}"
        );
    }
}

#[test]
fn an_index_tick_streams_under_the_name_nubra_sent_it_with() {
    let v = j(fixture!("feed.json"));
    for case in v["index_ticks"].as_array().unwrap() {
        let (symbol, exchange) = (
            case["symbol"].as_str().unwrap(),
            case["exchange"].as_str().unwrap(),
        );
        let mut f = NubraFeed::new("wss://x", "TOK", SymbolResolver::new());
        f.subscribe_frames(&[listed_one(symbol, exchange)]);
        let sent_as = case["sent_as"].as_str().unwrap();
        let ev = f.parse(&Message::Binary(index_frame(vec![index_entry(
            sent_as,
            2_595_230,
            2_601_670,
            1_797_000_000_000,
        )])));
        assert_eq!(
            ticks(&ev),
            [(symbol.to_string(), exchange.to_string(), 1_797_000_000_000)],
            "{sent_as}"
        );
    }
    // A tick for an index nobody holds is ignored.
    let mut f = NubraFeed::new("wss://x", "TOK", SymbolResolver::new());
    f.subscribe_frames(&[listed_one("NIFTY", "NSE_INDEX")]);
    let ev = f.parse(&Message::Binary(index_frame(vec![index_entry(
        "SENSEX", 8_000_000, 7_990_000, 0,
    )])));
    assert!(ticks(&ev).is_empty());
}

#[test]
fn a_feed_timestamp_is_published_as_epoch_milliseconds() {
    let v = j(fixture!("feed.json"));
    for pair in v["timestamps"].as_array().unwrap() {
        let (sent, want) = (pair[0].as_i64().unwrap(), pair[1].as_i64().unwrap());
        assert_eq!(streaming::message_time(sent), want, "{sent}");
    }
    // A missing stamp is the time of receipt.
    let before = chrono::Utc::now().timestamp_millis();
    let now = streaming::message_time(0);
    assert!(now >= before && now - before < 60_000);
}

#[test]
fn unsubscribing_drops_the_symbols_cached_ticks() {
    // web openalgo#2810: the tick caches grew with every symbol of the
    // day. Here the merged state lives with the subscription and goes
    // with it, and nothing for a dropped symbol is published again.
    let mut f = NubraFeed::new("wss://x", "TOK", SymbolResolver::new());
    let (tcs, rel) = (listed_one("TCS", "NSE"), listed_one("RELIANCE", "NSE"));
    f.subscribe_frames(&[tcs.clone(), rel.clone()]);
    let frame = index_frame(vec![
        index_entry("TCS", 400_000, 399_000, 0),
        index_entry("RELIANCE", 142_650, 142_000, 0),
    ]);
    assert_eq!(ticks(&f.parse(&Message::Binary(frame.clone()))).len(), 2);
    let un = f.unsubscribe_frames(std::slice::from_ref(&tcs));
    assert_eq!(index_names(&un), [r#"["TCS"]"#]);
    assert_eq!(f.tracked(), 1);
    let left: Vec<String> = ticks(&f.parse(&Message::Binary(frame)))
        .into_iter()
        .map(|t| t.0)
        .collect();
    assert_eq!(left, ["RELIANCE"]);
    // No greeks channel is ever subscribed, so none is left to revive.
    let all = f.subscribe_frames(&listed());
    assert!(all
        .iter()
        .all(|m| !matches!(m, Message::Text(t) if t.contains("greeks"))));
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

/// Every subscribe, unsubscribe and index snapshot frame carries the
/// session token; none of it is logged, at any level this crate logs at.
#[tokio::test]
async fn no_session_token_reaches_the_log() {
    use futures_util::StreamExt;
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
    let _guard = tracing::subscriber::set_default(subscriber);

    let mut f = NubraFeed::new("wss://x", TOKEN, SymbolResolver::new());
    let frames = f.subscribe_frames(&listed());
    assert!(
        frames
            .iter()
            .any(|m| matches!(m, Message::Text(t) if t.contains(TOKEN))),
        "the check must be real"
    );
    f.unsubscribe_frames(&listed());
    f.parse(&Message::Text("Invalid Token".into()));

    // An index quote over a market socket that answers nothing.
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}", l.local_addr().unwrap());
    let server = tokio::spawn(async move {
        while let Ok((tcp, _)) = l.accept().await {
            if let Ok(mut ws) = tokio_tungstenite::accept_async(tcp).await {
                while let Some(Ok(_)) = ws.next().await {}
            }
        }
    });
    let symbols = SymbolResolver::new();
    symbols.load(parse_indexes(
        "EXCHANGE,INDEX_SYMBOL,ZANSKAR_INDEX_SYMBOL,INDEX_NAME\nNSE,NIFTY,NIFTY,Nifty 50\n",
    ));
    let b = NubraBroker::with_urls(symbols, "http://127.0.0.1:1", url).with_fast_timings();
    let auth = crate::brokers::types::AuthToken::new(TOKEN);
    let q = b
        .get_quote(&auth, &QuoteKey::new("NSE_INDEX", "NIFTY"))
        .await
        .unwrap();
    assert_eq!(q.ltp, 0.0);
    server.abort();

    let out = String::from_utf8_lossy(&buf.0.lock()).to_string();
    assert!(
        out.contains("Nubra market feed refused the session"),
        "{out}"
    );
    assert!(
        !out.contains(TOKEN),
        "the session token reached the log:\n{out}"
    );
}
