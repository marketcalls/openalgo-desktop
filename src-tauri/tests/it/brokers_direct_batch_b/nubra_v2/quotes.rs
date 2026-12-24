//! Quotes, multiquotes, depth and open interest.

use super::{
    auth, key, listed, nubra, Nubra, Reply, CALL, CHAIN, FUTURE, PUT, QUOTES, TIMESERIES, UNLISTED,
};
use chrono::NaiveDate;
use openalgo_desktop_lib::brokers::common::mapping::{Action, PriceType, Product, Validity};
use openalgo_desktop_lib::brokers::types::*;
use openalgo_desktop_lib::brokers::Broker;
use openalgo_desktop_lib::error::AppError;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::Duration;

fn fixture() -> Value {
    serde_json::from_str(include_str!(
        "../../../fixtures/brokers/nubra/market_data_v2.json"
    ))
    .unwrap()
}

/// What Nubra answers on the fixture's market.
fn market(path: &str, body: &Value) -> Reply {
    let f = fixture();
    if path.starts_with(QUOTES) {
        let ref_ids = body["refIds"].as_array().unwrap().iter();
        let tickers = body["tickers"].as_array().unwrap().iter();
        let asked: Vec<String> = ref_ids
            .map(Value::to_string)
            .chain(tickers.map(|t| t["ticker"].as_str().unwrap().to_string()))
            .collect();
        let known = |name: &String| f["quotes"].get(name).unwrap_or(&f["unknown"]).clone();
        // Reversed, because Nubra promises no order.
        let quotes: Vec<Value> = asked.iter().rev().map(known).collect();
        return Some((200, json!({"quotes": quotes})));
    }
    if path == TIMESERIES {
        let ref_ids = body["refIds"].as_array().unwrap();
        assert!(ref_ids.len() <= 10);
        let series: Vec<Value> = ref_ids
            .iter()
            .map(|id| json!({"refId": id, "values": f["future_candles"]}))
            .collect();
        return Some((200, json!({"series": series})));
    }
    Some((200, f["chain"].clone()))
}

/// The market with every request under `path` answered `status` and `body`.
async fn except(path: &'static str, status: u16, body: Value) -> Nubra {
    nubra(move |p, b| match p.starts_with(path) {
        true => Some((status, body.clone())),
        false => market(p, b),
    })
    .await
}

async fn quote(n: &Nubra, exchange: &str, symbol: &str) -> Quote {
    n.broker
        .get_quote(&auth(), &key(exchange, symbol))
        .await
        .unwrap()
}

async fn depth(n: &Nubra, exchange: &str, symbol: &str) -> MarketDepth {
    n.broker
        .get_market_depth(&auth(), &key(exchange, symbol))
        .await
        .unwrap()
}

async fn chain_quotes(n: &Nubra, symbols: &[&str]) -> ChainQuotes {
    let req = ChainQuoteRequest {
        underlying: key("NSE_INDEX", "NIFTY"),
        expiry: NaiveDate::from_ymd_opt(2026, 12, 29).unwrap(),
        keys: symbols.iter().map(|s| key("NFO", s)).collect(),
        strikes_each_side: None,
    };
    n.broker.get_chain_quotes(&auth(), &req).await.unwrap()
}

fn missing(quotes: &ChainQuotes) -> Vec<&str> {
    let mut names: Vec<&str> = quotes.oi_missing.iter().map(String::as_str).collect();
    names.sort_unstable();
    names
}

/// Web test_a_stock_quote_is_in_rupees.
#[tokio::test]
async fn a_stock_quote_is_in_rupees() {
    let n = nubra(market).await;

    let q = quote(&n, "NSE", "RELIANCE").await;

    assert_eq!(
        (q.bid, q.ask, q.ltp, q.close),
        (1223.8, 1223.9, 1223.8, 1235.0)
    );
    assert_eq!((q.open, q.high, q.low), (1235.0, 1235.8, 1223.4));
    assert_eq!((q.volume, q.oi), (1_482_226, 0));
    assert_eq!((q.bid_qty, q.ask_qty), (997, 1));
    assert_eq!((q.change, q.change_percent), (-11.2, -0.91));
    let requests = n.requests();
    assert_eq!(requests.len(), 1, "no open interest for a stock");
    assert_eq!(requests[0].0, format!("{QUOTES}?levels=1&dayCandle=true"));
    assert_eq!(requests[0].1, json!({"refIds": [71878], "tickers": []}));
}

/// Web test_depth_has_five_levels_a_side and
/// test_an_index_has_its_day_prices_and_an_empty_book.
#[tokio::test]
async fn depth_has_five_levels_a_side_and_an_index_an_empty_book() {
    let n = nubra(market).await;

    let d = depth(&n, "NSE", "RELIANCE").await;
    let level = |price: f64, quantity: i64, orders: i64| DepthLevel {
        price,
        quantity,
        orders,
    };
    let empty = DepthLevel::default();
    assert_eq!(
        d.bids,
        [
            level(1223.8, 997, 9),
            level(1223.7, 5, 0),
            empty,
            empty,
            empty
        ]
    );
    assert_eq!(d.asks, [level(1223.9, 1, 1), empty, empty, empty, empty]);
    // Nubra's own totals, not the sum of the five levels.
    assert_eq!(
        (d.total_buy_qty, d.total_sell_qty, d.ltq),
        (473_714, 558_755, 30)
    );
    assert!(n.requests()[0].0.contains("levels=5"));

    let d = depth(&n, "NSE_INDEX", "NIFTY").await;
    assert_eq!((d.open, d.high, d.low), (25409.6, 25471.95, 25312.5));
    assert_eq!((d.ltp, d.prev_close), (25332.6, 25465.2));
    assert_eq!((d.bids, d.asks), (vec![empty; 5], vec![empty; 5]));
}

/// Web test_an_index_is_found_with_a_symbol_table_from_an_earlier_version. The
/// web leaves an index that OpenAlgo renamed without a quote until the next
/// download; here its listed name is worked out from the symbol.
#[tokio::test]
async fn an_index_is_found_with_a_symbol_table_from_before() {
    let n = nubra(market).await;

    assert_eq!(quote(&n, "NSE_INDEX", "NIFTYMFG").await.ltp, 15000.0);
    assert_eq!(quote(&n, "NSE_INDEX", "NIFTYSMLCAP100").await.ltp, 17000.0);

    let names = |i: usize| -> Vec<String> {
        n.requests()[i].1["tickers"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["ticker"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(names(0), ["NIFTY INDIA MFG", "NIFTYMFG"]);
    assert_eq!(names(1), ["NIFTYSMALL", "NIFTYSMLCAP100"]);
}

/// Earlier versions, as the web, stored Nubra's Nifty Low Volatility 50 as
/// NIFTY100LOWVOL30. Its price is not shown under that symbol any more, also
/// before the next download.
#[tokio::test]
async fn a_stored_row_of_another_index_does_not_lend_its_price() {
    let n = nubra(|_, body| {
        let price = |name: &str| match name {
            "NT100LOW30" => 2_100_000,
            _ => 1_350_000,
        };
        let known = ["NT100LOW30", "NIFTYLOWVOL", "Nifty Low Vol 50"];
        let asked = body["tickers"].as_array().unwrap().iter();
        let quotes: Vec<Value> = asked
            .map(|t| t["ticker"].as_str().unwrap())
            .filter(|name| known.contains(name))
            .map(|name| json!({"ticker": name, "exchange": "NSE", "lastTradedPrice": price(name)}))
            .collect();
        Some((200, json!({"quotes": quotes})))
    })
    .await;
    for stored in ["Nifty Low Vol 50", "NIFTYLOWVOL"] {
        let row = listed("NIFTY100LOWVOL30", "NSE_INDEX", stored);
        n.symbols.load(vec![row]);
        assert_eq!(
            quote(&n, "NSE_INDEX", "NIFTY100LOWVOL30").await.ltp,
            21000.0
        );
    }
}

/// Web test_an_mcx_index_is_asked_for_as_a_commodity_index.
#[tokio::test]
async fn an_mcx_index_is_asked_for_as_a_commodity_index() {
    let n = nubra(market).await;

    assert_eq!(quote(&n, "MCX_INDEX", "MCXBULLDEX").await.ltp, 25332.6);

    assert_eq!(
        n.requests()[0].1["tickers"],
        json!([{"ticker": "MCXBULLDEX", "exchange": "MCX", "assetType": "COM_INDEX"}])
    );
}

/// Web test_a_batch_keeps_its_order_and_reads_one_chain.
#[tokio::test]
async fn a_batch_keeps_its_order_and_reads_one_chain() {
    let n = nubra(market).await;
    let keys = [
        key("NSE_INDEX", "NIFTY"),
        key("NFO", CALL),
        key("NFO", PUT),
        key("NFO", FUTURE),
        // Asked for twice, answered twice, sent once.
        key("NFO", CALL),
    ];

    let rows = n.broker.get_multiquotes(&auth(), &keys).await.unwrap();

    let got: Vec<(&str, f64, i64)> = rows
        .iter()
        .map(|r| {
            let q = r.data.as_ref().unwrap();
            (r.symbol.as_str(), q.ltp, q.oi)
        })
        .collect();
    // The future's last candle has no value yet, so the one before it counts.
    assert_eq!(
        got,
        [
            ("NIFTY", 25332.6, 0),
            (CALL, 101.0, 15_563_080),
            (PUT, 102.0, 0),
            (FUTURE, 103.0, 11_697_595),
            (CALL, 101.0, 15_563_080),
        ]
    );
    let requests = n.requests();
    let paths: Vec<&str> = requests.iter().map(|(p, _)| p.as_str()).collect();
    assert_eq!(
        paths,
        [
            format!("{QUOTES}?levels=1&dayCandle=true").as_str(),
            format!("{CHAIN}/NIFTY?exchange=NSE&assetType=INDEX_FO&expiry=20261229").as_str(),
            TIMESERIES,
        ]
    );
    assert_eq!(requests[0].1["refIds"], json!([101, 102, 103]));
    assert_eq!(requests[1].1, json!({"strikeFields": ["openInterest"]}));
    let candles = &requests[2].1;
    assert_eq!(
        (
            &candles["refIds"],
            &candles["resolution"],
            &candles["fields"]
        ),
        (&json!([103]), &json!("1d"), &json!(["openInterest"]))
    );
    let time =
        |k: &str| chrono::DateTime::parse_from_rfc3339(candles[k].as_str().unwrap()).unwrap();
    assert_eq!((time("endTime") - time("startTime")).num_days(), 11);
}

/// Web test_open_interest_is_not_read_again_while_it_is_fresh.
#[tokio::test]
async fn open_interest_is_not_read_again_while_it_is_fresh() {
    let n = nubra(market).await;

    assert_eq!(quote(&n, "NFO", FUTURE).await.oi, 11_697_595);
    assert_eq!(depth(&n, "NFO", FUTURE).await.oi, 11_697_595);
    quote(&n, "NFO", PUT).await;
    quote(&n, "NFO", PUT).await;

    assert_eq!(n.times_asked(TIMESERIES), 1);
    // A zero is an answer too, and is held like any other.
    assert_eq!(n.times_asked(CHAIN), 1);
    // A logout forgets them.
    n.broker.on_logout().await;
    quote(&n, "NFO", PUT).await;
    assert_eq!(n.times_asked(CHAIN), 2);
}

/// A future that has no open interest, or whose read failed, is not asked for
/// again with every quote either: the charts need the requests.
#[tokio::test]
async fn a_future_without_open_interest_is_not_asked_for_with_every_quote() {
    let empty = json!({"series": [{"refId": 103, "values": []}]});
    let refused = json!({"error": "invalid refId"});
    for (status, body) in [(200, empty), (400, refused), (500, Value::Null)] {
        let n = except(TIMESERIES, status, body).await;
        for _ in 0..3 {
            let got = chain_quotes(&n, &[FUTURE]).await;
            assert_eq!(got.quotes[0].data.as_ref().unwrap().ltp, 103.0);
            assert_eq!(missing(&got), [FUTURE], "{status}: missing, never a zero");
        }
        assert_eq!(n.times_asked(TIMESERIES), 1, "{status}");
    }
}

/// Web test_an_asset_name_is_escaped_in_the_address.
#[tokio::test]
async fn an_asset_name_is_escaped_in_the_address() {
    let n = nubra(market).await;

    quote(&n, "NFO", "M&M29DEC263000CE").await;

    assert_eq!(
        n.requests()[1].0,
        format!("{CHAIN}/M%26M?exchange=NSE&assetType=STOCK_FO&expiry=20261229")
    );
}

/// Web test_a_failed_open_interest_read_keeps_the_price. A refusal of the
/// chain (401, 403) is no different: the quotes call has just answered with the
/// same session (desktop finding B6). What was not read is missing, and the
/// chain is asked once for a whole expiry.
#[tokio::test]
async fn a_failed_open_interest_read_keeps_the_price_and_is_missing() {
    let f = fixture();
    for (status, body) in [
        (200, f["unavailable"].clone()),
        (500, Value::Null),
        (400, f["unavailable"].clone()),
        (401, Value::Null),
        (403, Value::Null),
        (200, json!("not a chain")),
    ] {
        let n = except(CHAIN, status, body).await;

        let got = chain_quotes(&n, &[CALL, PUT, FUTURE]).await;

        let prices: Vec<(f64, i64)> = got
            .quotes
            .iter()
            .map(|r| r.data.as_ref().map(|q| (q.ltp, q.oi)).unwrap())
            .collect();
        assert_eq!(
            prices,
            [(101.0, 0), (102.0, 0), (103.0, 11_697_595)],
            "{status}"
        );
        assert_eq!(missing(&got), [CALL, PUT], "{status}");
        assert_eq!(n.times_asked(CHAIN), 1, "{status}: not once for each leg");
        assert_eq!(depth(&n, "NFO", CALL).await.ltp, 101.0, "{status}");
    }
}

/// CLAUDE.md, "A missing open interest is not a zero": a contract nobody holds
/// (the put, whose zero Nubra leaves out) is known, one the chain does not list
/// is not.
#[tokio::test]
async fn a_leg_without_a_reading_is_missing_and_never_a_zero() {
    let n = nubra(market).await;

    let got = chain_quotes(&n, &[CALL, PUT, UNLISTED]).await;

    assert_eq!(missing(&got), [UNLISTED]);
    assert_eq!(got.quotes[2].data.as_ref().unwrap().ltp, 105.0);
}

/// Web test_an_unknown_symbol_is_an_error_and_not_a_zero_price and
/// test_a_symbol_nubra_refuses_on_its_own_is_named_in_the_error.
#[tokio::test]
async fn an_unknown_symbol_is_an_error_and_not_a_zero_price() {
    let n = nubra(market).await;
    let keys = [
        key("NSE", "GONE"),
        key("NSE", "NOTLISTED"),
        key("NSE", "RELIANCE"),
    ];
    let rows = n.broker.get_multiquotes(&auth(), &keys).await.unwrap();
    let error = |i: usize| rows[i].error.clone().unwrap();
    assert!(error(0).contains("no market data for GONE on NSE"));
    assert!(error(1).contains("NOTLISTED on NSE is not in the symbol list"));
    assert_eq!((&rows[0].data, &rows[1].data), (&None, &None));
    assert_eq!(rows[2].data.as_ref().unwrap().ltp, 1223.8);

    // Asked for alone, Nubra refuses the request (HTTP 400).
    let refused = except(QUOTES, 400, fixture()["none_known"].clone()).await;
    for n in [n, refused] {
        let e = n.broker.get_quote(&auth(), &key("NSE", "GONE")).await;
        let e = e.unwrap_err().client_message();
        assert!(e.contains("no market data for GONE on NSE"), "{e}");
        let unlisted = key("NSE", "NOTLISTED");
        let e = n.broker.get_market_depth(&auth(), &unlisted).await;
        let e = e.unwrap_err().client_message();
        assert!(e.contains("not in the symbol list"), "{e}");
    }
}

/// Web test_a_refused_request_is_an_error. An answer that is not quotes is one
/// too, never a list of unknown symbols.
#[tokio::test]
async fn a_request_nubra_does_not_answer_is_an_error() {
    for (status, body, says) in [
        (200, fixture()["unavailable"].clone(), "service unavailable"),
        (503, Value::Null, "not responding normally"),
        (200, json!({}), "could not be read"),
    ] {
        let n = except(QUOTES, status, body).await;
        let e = n
            .broker
            .get_multiquotes(&auth(), &[key("NSE", "RELIANCE")])
            .await
            .unwrap_err()
            .client_message();
        assert!(e.contains(says), "{e}");
    }
}

/// Web test_a_request_holds_at_most_500_entries. An index known by two names
/// takes two of them.
#[tokio::test]
async fn a_request_holds_at_most_500_entries() {
    let every_stock = |path: &str, body: &Value| {
        assert!(path.starts_with(QUOTES));
        let ref_ids = body["refIds"].as_array().unwrap();
        let entries = ref_ids.len() + body["tickers"].as_array().unwrap().len();
        assert!(entries <= 500, "{entries}");
        let quotes: Vec<Value> = ref_ids
            .iter()
            .map(|id| json!({"refId": id, "assetType": "STOCKS", "lastTradedPrice": 100}))
            .collect();
        Some((200, json!({"quotes": quotes})))
    };
    for (stocks, index, requests) in [
        (0, false, 0),
        (500, false, 1),
        (501, false, 2),
        (499, true, 2),
    ] {
        let n = nubra(every_stock).await;
        let mut rows: Vec<_> = (1..=stocks)
            .map(|i| listed(&format!("S{i}"), "NSE", &i.to_string()))
            .collect();
        let mut keys: Vec<QuoteKey> = rows.iter().map(|r| key("NSE", &r.symbol)).collect();
        if index {
            rows.push(listed("NIFTYMIDCAP100", "NSE_INDEX", "NIFTYMIDCAP"));
            keys.push(key("NSE_INDEX", "NIFTYMIDCAP100"));
        }
        n.broker.symbols().unwrap().load(rows);

        let got = n.broker.get_multiquotes(&auth(), &keys).await.unwrap();

        assert_eq!(got.iter().filter(|r| r.data.is_some()).count(), stocks);
        assert_eq!(n.requests().len(), requests, "{stocks} stocks");
    }
}

/// Web test_an_ended_session_asks_for_a_new_login, and 403, which the web
/// calls a failed authentication. On the option chain only 440 ends the quote.
#[tokio::test]
async fn an_ended_session_asks_for_a_new_login() {
    for (path, status) in [(QUOTES, 401), (QUOTES, 403), (QUOTES, 440), (CHAIN, 440)] {
        let n = except(path, status, json!({"error": "x"})).await;
        let one = n.broker.get_quote(&auth(), &key("NFO", CALL)).await;
        assert!(matches!(one, Err(AppError::Auth(_))), "{status}: {one:?}");
        let many = n.broker.get_multiquotes(&auth(), &[key("NFO", CALL)]).await;
        assert!(matches!(many, Err(AppError::Auth(_))), "{status}: {many:?}");
    }
}

/// Web test_a_read_whose_answer_is_lost_is_sent_once_more. An order goes to
/// Nubra by POST too, and is never sent again: it may have been placed.
#[tokio::test]
async fn a_read_whose_answer_is_lost_is_sent_once_more_and_an_order_never() {
    for (lost, answered) in [(1, true), (2, false)] {
        let sent = AtomicUsize::new(0);
        let n = nubra(move |path, body| {
            match path.starts_with(QUOTES) && sent.fetch_add(1, Ordering::SeqCst) < lost {
                true => None,
                false => market(path, body),
            }
        })
        .await;

        let q = n.broker.get_quote(&auth(), &key("NSE", "RELIANCE")).await;

        assert_eq!(q.is_ok(), answered, "{lost} lost: {q:?}");
        let requests = n.requests();
        assert_eq!(requests.len(), 2, "{lost} lost");
        assert_eq!(requests[0], requests[1]);
    }

    let n = nubra(|_, _| None).await;
    let order = ResolvedOrder {
        symbol: "RELIANCE".into(),
        exchange: openalgo_desktop_lib::brokers::common::mapping::Exchange::Nse,
        action: Action::Buy,
        quantity: 1,
        price: 0.0,
        trigger_price: 0.0,
        pricetype: PriceType::Market,
        product: Product::Mis,
        validity: Validity::Day,
        disclosed_quantity: 0,
        amo: false,
        instrument: listed("RELIANCE", "NSE", "71878"),
    };
    assert!(n.broker.place_order(&auth(), &order).await.is_err());
    assert_eq!(n.requests().len(), 1, "an order is sent once");
}

/// An open interest read still on its way when the trader logs out is answered
/// and not kept for the next session.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reading_that_crosses_a_logout_is_not_kept() {
    let (asked, chain_asked) = mpsc::channel::<()>();
    let (release, released) = mpsc::channel::<()>();
    let (asked, released) = (
        parking_lot::Mutex::new(asked),
        parking_lot::Mutex::new(released),
    );
    let n = Arc::new(
        nubra(move |path, body| {
            if path.starts_with(CHAIN) {
                let _ = asked.lock().send(());
                let _ = released.lock().recv_timeout(Duration::from_secs(10));
            }
            market(path, body)
        })
        .await,
    );
    let reading = tokio::spawn({
        let n = n.clone();
        async move { quote(&n, "NFO", CALL).await.oi }
    });
    let wait = move || chain_asked.recv_timeout(Duration::from_secs(10)).unwrap();
    tokio::task::spawn_blocking(wait).await.unwrap();

    n.broker.on_logout().await;
    release.send(()).unwrap();

    assert_eq!(reading.await.unwrap(), 15_563_080);
    drop(release);
    quote(&n, "NFO", CALL).await;
    assert_eq!(n.times_asked(CHAIN), 2, "read again after the logout");
}
