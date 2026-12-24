//! Nubra quotes after the close: the feed is silent, and the option chain
//! endpoints still have the last values (web openalgo#2902,
//! `test/test_nubra_after_close_quotes.py`, whose answers are
//! `after_close.json`). The desktop never reads an option's open interest
//! from the feed, so the web's case for one the feed sent has no
//! counterpart here; what a leg without a reading becomes has.

use super::nubra::{frame, ws_server};
use axum::http::{StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::Router;
use chrono::NaiveDate;
use openalgo_desktop_lib::brokers::common::symbols::{SymToken, SymbolResolver};
use openalgo_desktop_lib::brokers::nubra::NubraBroker;
use openalgo_desktop_lib::brokers::types::*;
use openalgo_desktop_lib::brokers::Broker;
use openalgo_desktop_lib::error::AppError;
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::sync::Arc;
use tokio::net::TcpListener;

const CHAIN: &str = "/optionchains/NIFTY?exchange=NSE&expiry=20261229";
const CALL: &str = "NIFTY29DEC2625500CE";
const PUT: &str = "NIFTY29DEC2625500PE";
const FUTURE: &str = "NIFTY29DEC26FUT";
/// Listed with an open interest of 0: nobody holds it.
const UNHELD: &str = "NIFTY29DEC2626000CE";
/// Listed without the `oi` field.
const NO_OI: &str = "NIFTY29DEC2626100CE";
/// In the master and not in Nubra's chain.
const UNLISTED: &str = "NIFTY29DEC2626200CE";
/// An address nothing listens on: the feed cannot be reached.
const NO_FEED: &str = "ws://127.0.0.1:1";

struct Nubra {
    broker: NubraBroker,
    calls: Arc<Mutex<Vec<String>>>,
}

impl Nubra {
    async fn quote(&self, exchange: &str, symbol: &str) -> Quote {
        self.broker
            .get_quote(&auth(), &QuoteKey::new(exchange, symbol))
            .await
            .unwrap()
    }

    async fn quotes(&self, keys: &[(&str, &str)]) -> Vec<Quote> {
        self.broker
            .get_multiquotes(&auth(), &nfo_keys(keys))
            .await
            .unwrap()
            .into_iter()
            .map(|r| r.data.unwrap())
            .collect()
    }

    fn times_asked(&self, path: &str) -> usize {
        self.calls.lock().iter().filter(|c| *c == path).count()
    }
}

fn auth() -> AuthToken {
    AuthToken::new("SESS1")
}

fn nfo_keys(keys: &[(&str, &str)]) -> Vec<QuoteKey> {
    keys.iter().map(|(e, s)| QuoteKey::new(*e, *s)).collect()
}

fn answers() -> Value {
    serde_json::from_str(include_str!(
        "../../fixtures/brokers/nubra/after_close.json"
    ))
    .unwrap()
}

fn master() -> SymbolResolver {
    let row = |symbol: &str, brsymbol: &str, exchange: &str, token: &str| SymToken {
        symbol: symbol.into(),
        brsymbol: brsymbol.into(),
        name: "NIFTY".into(),
        exchange: exchange.into(),
        brexchange: exchange[..3].replace("NFO", "NSE"),
        token: token.into(),
        expiry: if exchange == "NFO" { "29-DEC-26" } else { "" }.into(),
        strike: 0.0,
        lot_size: 75,
        instrument_type: match &symbol[symbol.len() - 2..] {
            "CE" => "CE",
            "PE" => "PE",
            "UT" => "FUT",
            _ => "EQ",
        }
        .into(),
        tick_size: 0.05,
    };
    let r = SymbolResolver::new();
    r.load(vec![
        row("NIFTY", "NIFTY", "NSE_INDEX", "NIFTY"),
        row("SENSEX", "SENSEX", "BSE_INDEX", "SENSEX"),
        // Its feed name is not its option underlying.
        row(
            "MIDCPNIFTY",
            "NIFTY MID SELECT",
            "NSE_INDEX",
            "NIFTY MID SELECT",
        ),
        row(CALL, "NIFTY26DEC25500CE", "NFO", "101"),
        row(PUT, "NIFTY26DEC25500PE", "NFO", "102"),
        row(FUTURE, "NIFTY26DECFUT", "NFO", "103"),
        row(UNHELD, "NIFTY26DEC26000CE", "NFO", "104"),
        row(NO_OI, "NIFTY26DEC26100CE", "NFO", "105"),
        row(UNLISTED, "NIFTY26DEC26200CE", "NFO", "106"),
    ]);
    r
}

/// The adapter over a fake that answers `answers` by path and query (a number
/// is a bare HTTP status), and refuses the rest as Nubra does.
async fn nubra(answers: Value, feed: &str) -> Nubra {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let seen = calls.clone();
    let app = Router::new().fallback(move |uri: Uri| {
        seen.lock().push(uri.to_string());
        let answer = answers.get(uri.to_string()).cloned();
        async move {
            match answer {
                Some(Value::Number(status)) => {
                    let status = status.as_u64().and_then(|s| u16::try_from(s).ok());
                    StatusCode::from_u16(status.unwrap())
                        .unwrap()
                        .into_response()
                }
                Some(v) => v.to_string().into_response(),
                None => {
                    let refusal = json!({"error": "Invalid asset name"}).to_string();
                    let answer: Response = (StatusCode::BAD_REQUEST, refusal).into_response();
                    answer
                }
            }
        }
    });
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    Nubra {
        broker: NubraBroker::with_urls(master(), base, feed).with_fast_timings(),
        calls,
    }
}

/// Web test_an_index_keeps_its_last_value_when_the_feed_is_silent.
#[tokio::test]
async fn an_index_keeps_its_last_value_when_the_feed_is_silent() {
    let silent = ws_server(Vec::new(), Arc::default()).await;
    let n = nubra(answers(), &silent).await;
    for (symbol, exchange, ltp, close, change) in [
        ("NIFTY", "NSE_INDEX", 25465.20, 25562.55, -97.35),
        ("SENSEX", "BSE_INDEX", 82831.56, 83277.82, -446.26),
        // Refused under its feed name, answered under its option underlying.
        ("MIDCPNIFTY", "NSE_INDEX", 14295.55, 14424.40, -128.85),
    ] {
        let q = n.quote(exchange, symbol).await;
        assert_eq!((q.ltp, q.close, q.change), (ltp, close, change), "{symbol}");
        assert_eq!((q.symbol.as_str(), q.exchange.as_str()), (symbol, exchange));
        assert_eq!((q.open, q.high, q.low), (0.0, 0.0, 0.0), "{symbol}");
    }
}

/// Web test_an_index_without_a_prev_close_gets_it_from_rest
/// (`test/test_nubra_quotes_prev_close.py`): the candle channel alone
/// answered, and it carries no previous close.
#[tokio::test]
async fn an_index_without_a_previous_close_gets_it_from_its_price() {
    let candles_only = ws_server(vec![frame("bucket")], Arc::default()).await;
    let n = nubra(answers(), &candles_only).await;

    let q = n.quote("NSE_INDEX", "NIFTY").await;

    assert!(q.open > 0.0, "the feed's own figures are kept: {q:?}");
    assert_ne!(q.ltp, 25465.20, "the feed's value is kept");
    assert_eq!(q.close, 25562.55);
}

/// Web test_nubra_index_quote_without_feed_or_rest_price_is_zeros
/// (openalgo#2905): asked once, not once per name it goes by.
#[tokio::test]
async fn an_index_nubra_prices_nowhere_is_zeros() {
    let n = nubra(json!({}), NO_FEED).await;

    let q = n.quote("NSE_INDEX", "NIFTY").await;

    assert_eq!((q.ltp, q.close), (0.0, 0.0));
    assert_eq!(
        n.calls.lock().as_slice(),
        ["/optionchains/NIFTY/price?exchange=NSE"]
    );
}

/// Web test_a_batch_keeps_the_index_value_and_reads_one_chain_for_its_options
/// and test_the_chain_fills_a_zero_price_and_keeps_one_already_read.
#[tokio::test]
async fn a_batch_reads_one_chain_for_its_options() {
    let n = nubra(answers(), NO_FEED).await;

    let q = n
        .quotes(&[
            ("NSE_INDEX", "NIFTY"),
            ("NFO", CALL),
            ("NFO", PUT),
            ("NFO", FUTURE),
        ])
        .await;

    assert_eq!(q[0].ltp, 25465.20);
    assert_eq!((q[1].oi, q[2].oi), (8_662_095, 10_254_985));
    assert_eq!((q[1].ltp, q[1].volume), (146.05, 900), "already read, kept");
    assert_eq!(
        (q[2].ltp, q[2].volume, q[2].change),
        (158.70, 700, 25.45),
        "filled from the chain"
    );
    assert_eq!((q[3].ltp, q[3].oi), (25484.70, 0));
    assert_eq!(n.times_asked(CHAIN), 1);
}

/// Web test_a_single_option_quote_and_its_depth_carry_open_interest.
#[tokio::test]
async fn a_single_option_quote_and_its_depth_carry_open_interest() {
    let n = nubra(answers(), NO_FEED).await;

    assert_eq!(n.quote("NFO", CALL).await.oi, 8_662_095);
    let d = n
        .broker
        .get_market_depth(&auth(), &QuoteKey::new("NFO", CALL))
        .await
        .unwrap();
    assert_eq!((d.oi, d.ltp, d.volume), (8_662_095, 146.05, 950));
}

/// CLAUDE.md, "A missing open interest is not a zero": the chain tools are
/// told which legs have no reading, and a contract nobody holds is not one
/// of them.
#[tokio::test]
async fn a_leg_without_a_reading_is_missing_and_never_a_zero() {
    let n = nubra(answers(), NO_FEED).await;
    let legs = [CALL, PUT, UNHELD, NO_OI, UNLISTED].map(|s| ("NFO", s));
    let req = ChainQuoteRequest {
        underlying: QuoteKey::new("NSE_INDEX", "NIFTY"),
        expiry: NaiveDate::from_ymd_opt(2026, 12, 29).unwrap(),
        keys: nfo_keys(&legs),
        strikes_each_side: None,
    };

    let got = n.broker.get_chain_quotes(&auth(), &req).await.unwrap();

    let mut missing: Vec<&str> = got.oi_missing.iter().map(String::as_str).collect();
    missing.sort_unstable();
    assert_eq!(missing, [NO_OI, UNLISTED]);
    assert_eq!(got.quotes.len(), legs.len());
    assert!(got.quotes.iter().all(|r| r.data.is_some()));

    // No chain at all: every leg is missing, and its price is kept (web
    // test_a_failed_chain_keeps_the_quotes_already_read).
    let mut without_chain = answers();
    without_chain.as_object_mut().unwrap().remove(CHAIN);
    let n = nubra(without_chain, NO_FEED).await;
    let got = n.broker.get_chain_quotes(&auth(), &req).await.unwrap();
    assert_eq!(got.oi_missing.len(), legs.len());
    let call = got.quotes[0].data.as_ref().unwrap();
    assert_eq!((call.ltp, call.oi), (146.05, 0));
    assert_eq!(n.times_asked(CHAIN), 1, "a failed chain is not asked again");
}

/// Web test_an_expired_session_is_raised_and_not_answered_as_zero.
#[tokio::test]
async fn an_expired_session_is_raised_and_not_answered_as_zero() {
    let mut expired = answers();
    for answer in expired.as_object_mut().unwrap().values_mut() {
        *answer = json!(440);
    }
    let n = nubra(expired, NO_FEED).await;
    let nifty = QuoteKey::new("NSE_INDEX", "NIFTY");

    let one = n.broker.get_quote(&auth(), &nifty).await;
    assert!(matches!(one, Err(AppError::Auth(_))), "{one:?}");
    let many = n.broker.get_multiquotes(&auth(), &[nifty]).await;
    assert!(matches!(many, Err(AppError::Auth(_))), "{many:?}");

    // The chain alone refusing the session is raised too.
    let mut only_chain = answers();
    only_chain[CHAIN] = json!(440);
    let n = nubra(only_chain, NO_FEED).await;
    let option = n
        .broker
        .get_quote(&auth(), &QuoteKey::new("NFO", CALL))
        .await;
    assert!(matches!(option, Err(AppError::Auth(_))), "{option:?}");
}

/// A chain refused to a session that has just read the order book leaves the
/// quote and the depth as they are, and says the open interest is missing (web:
/// only 440 ends a quote). It is asked once for a whole expiry.
#[tokio::test]
async fn a_refused_chain_keeps_the_price_and_leaves_the_open_interest_missing() {
    for status in [401, 403] {
        let mut refused = answers();
        refused[CHAIN] = json!(status);
        let n = nubra(refused, NO_FEED).await;

        let q = n.quote("NFO", CALL).await;
        assert_eq!((q.ltp, q.volume, q.oi), (146.05, 900, 0), "{status}");
        let depth = n
            .broker
            .get_market_depth(&auth(), &QuoteKey::new("NFO", CALL))
            .await
            .unwrap();
        assert_eq!(depth.ltp, 146.05, "{status}");

        let asked = n.times_asked(CHAIN);
        let req = ChainQuoteRequest {
            underlying: QuoteKey::new("NSE_INDEX", "NIFTY"),
            expiry: NaiveDate::from_ymd_opt(2026, 12, 29).unwrap(),
            keys: nfo_keys(&[("NFO", CALL), ("NFO", PUT)]),
            strikes_each_side: None,
        };
        let got = n.broker.get_chain_quotes(&auth(), &req).await.unwrap();
        assert_eq!(got.quotes[0].data.as_ref().unwrap().ltp, 146.05);
        assert_eq!(got.oi_missing.len(), 2, "{:?}", got.oi_missing);
        assert_eq!(n.times_asked(CHAIN), asked + 1, "not once for each leg");
    }
}

/// The same for an index: the feed's own value stays when its previous close
/// is refused; with no value from either, a refusal is raised, never zeros.
#[tokio::test]
async fn a_refused_index_price_keeps_the_feeds_value() {
    let mut refused = answers();
    refused["/optionchains/NIFTY/price?exchange=NSE"] = json!(403);
    let candles_only = ws_server(vec![frame("bucket")], Arc::default()).await;
    let n = nubra(refused.clone(), &candles_only).await;
    let q = n.quote("NSE_INDEX", "NIFTY").await;
    assert!(q.ltp > 0.0, "{q:?}");
    assert_eq!(q.close, 0.0);

    let n = nubra(refused, NO_FEED).await;
    let nifty = QuoteKey::new("NSE_INDEX", "NIFTY");
    let none = n.broker.get_quote(&auth(), &nifty).await;
    assert!(matches!(none, Err(AppError::Auth(_))), "{none:?}");
}
