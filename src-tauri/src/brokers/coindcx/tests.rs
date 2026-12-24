//! Ported web cases (`test/test_coindcx_plugin.py`) that need no HTTP: the
//! master rows, symbols, order payloads, order mapping and the stream's
//! fields and channels. The cases against a stubbed broker are in
//! `tests/it/broker_coindcx.rs`.

use super::mapping::{map_order, to_number, Kind, Row};
use super::master_contract::{self as mc, assemble, MasterRow};
use super::orders::{futures_payload, spot_payload, tradable, Tradable};
use super::stream_relay::{self, Endpoints, Seeder, StreamKind};
use super::streaming::{channels, depth_name, kind_of, CoinDcxFeed, Fields, Merged};
use crate::brokers::common::mapping::Exchange;
use crate::brokers::common::streaming::{
    BrokerFeed, FeedEvent, FeedMode, FeedSubscription, NormalizedTick,
};
use crate::brokers::common::symbols::SymbolResolver;
use crate::brokers::types::*;
use serde_json::{json, Value};
use std::sync::Arc;

fn option(over: Value) -> Value {
    let mut base = json!({
        "symbol": "BTC-17DEC26-44250-C-USDT",
        "isActive": true,
        "baseCoin": "BTC",
        "optionsType": "Call",
        "expiryTime": "1797494400000",
        "strikePrice": "44250",
        "priceFilter": {"tickSize": "5"},
        "lotSizeFilter": {"qtyStep": "0.01"},
    });
    for (k, v) in over.as_object().unwrap() {
        base[k] = v.clone();
    }
    base
}

fn spot_market() -> Value {
    json!({
        "coindcx_name": "BTCINR",
        "pair": "I-BTC_INR",
        "status": "active",
        "target_currency_short_name": "BTC",
        "step": 1e-05,
        "min_quantity": 1e-05,
        "base_currency_precision": 1,
    })
}

fn futures_instrument() -> Value {
    json!({
        "pair": "B-BTC_USDT",
        "status": "active",
        "price_increment": 0.1,
        "quantity_increment": 0.001,
        "min_quantity": 0.001,
        "unit_contract_value": 1.0,
    })
}

fn master() -> SymbolResolver {
    let r = SymbolResolver::new();
    r.load_master(assemble([
        mc::spot_rows(&[spot_market()]),
        mc::futures_rows(&[futures_instrument()]),
        mc::option_rows(&[option(json!({}))]),
    ]));
    r
}

fn order(symbol: &str, pricetype: &str, price: f64, trigger: Option<f64>) -> ResolvedOrder {
    let req = OrderRequest {
        symbol: symbol.into(),
        exchange: "CRYPTO".into(),
        side: "BUY".into(),
        quantity: 1,
        price,
        order_type: pricetype.into(),
        product: "NRML".into(),
        validity: "DAY".into(),
        trigger_price: trigger,
        disclosed_quantity: None,
        amo: false,
    };
    ResolvedOrder::resolve(&req, &master()).unwrap()
}

fn qty(s: &str) -> CryptoQuantity {
    CryptoQuantity::parse(Exchange::Crypto, &json!(s)).unwrap()
}

fn tokens(rows: &[MasterRow]) -> Vec<String> {
    rows.iter().map(|r| r.row.token.clone()).collect()
}

// -- numbers ------------------------------------------------------------------

#[test]
fn to_number_rejects_blank_and_non_finite() {
    for raw in [
        Value::Null,
        json!(""),
        json!(" "),
        json!("-"),
        json!("nan"),
        json!("inf"),
        json!(true),
    ] {
        assert_eq!(to_number(Some(&raw)), None, "{raw}");
    }
    assert_eq!(to_number(None), None);
}

#[test]
fn to_number_and_plain_string() {
    use super::mapping::{plain, plain_f64, to_decimal};
    assert_eq!(to_number(Some(&json!("1.5"))), Some(1.5));
    assert_eq!(plain_f64(0.0001), "0.0001");
    assert_eq!(plain_f64(1e-05), "0.00001");
    assert_eq!(plain(to_decimal(Some(&json!("5.000"))).unwrap()), "5");
}

// -- master contract ------------------------------------------------------------

#[test]
fn spot_rows() {
    let rows = mc::spot_rows(&[
        spot_market(),
        json!({"coindcx_name": "DEADINR", "pair": "I-DEAD_INR", "status": "inactive"}),
    ]);
    assert_eq!(rows.len(), 1);
    let r = &rows[0].row;
    assert_eq!(
        (
            r.symbol.as_str(),
            r.brsymbol.as_str(),
            r.token.as_str(),
            r.name.as_str()
        ),
        ("BTCINR", "BTCINR", "S:I-BTC_INR", "BTC")
    );
    assert_eq!(
        (
            r.exchange.as_str(),
            r.brexchange.as_str(),
            r.instrument_type.as_str()
        ),
        ("CRYPTO", "COINDCX", "SPOT")
    );
    assert!((r.tick_size - 0.1).abs() < 1e-12);
    assert_eq!(rows[0].lot, Some(1e-05));
}

#[test]
fn futures_rows_skip_exit_only_and_inactive() {
    let rows = mc::futures_rows(&[
        futures_instrument(),
        json!({"pair": "B-OLD_USDT", "status": "active", "exit_only": true}),
        json!({"pair": "B-GONE_USDT", "status": "inactive"}),
    ]);
    assert_eq!(rows.len(), 1);
    let r = &rows[0].row;
    assert_eq!(r.symbol, "BTCUSDFUT");
    assert_eq!(
        (
            r.token.as_str(),
            r.brsymbol.as_str(),
            r.name.as_str(),
            r.instrument_type.as_str()
        ),
        ("B-BTC_USDT", "B-BTC_USDT", "BTC", "PERPFUT")
    );
    assert_eq!(r.expiry, "");
    assert_eq!(rows[0].lot, Some(0.001));
}

#[test]
fn spot_and_futures_tokens_never_collide() {
    let spot = mc::spot_rows(&[
        json!({"coindcx_name": "BTCUSDT", "pair": "B-BTC_USDT", "status": "active"}),
    ]);
    let fut = mc::futures_rows(&[json!({"pair": "B-BTC_USDT", "status": "active"})]);
    let (s, f) = (tokens(&spot), tokens(&fut));
    assert!(s.iter().all(|t| !f.contains(t)), "{s:?} {f:?}");
}

#[test]
fn option_rows() {
    let rows = mc::option_rows(&[
        option(json!({})),
        option(json!({"symbol": "BTC-17DEC26-44250-P-USDT", "optionsType": "Put"})),
        option(json!({"symbol": "X-OLD", "isActive": false})),
        option(json!({"symbol": "X-NOSTRIKE", "strikePrice": ""})),
    ]);
    assert_eq!(rows.len(), 2);
    let (call, put) = (&rows[0].row, &rows[1].row);
    assert_eq!(
        (
            call.symbol.as_str(),
            call.instrument_type.as_str(),
            call.expiry.as_str()
        ),
        ("BTC17DEC2644250CE", "CE", "17-DEC-26")
    );
    assert_eq!(
        (put.symbol.as_str(), put.instrument_type.as_str()),
        ("BTC17DEC2644250PE", "PE")
    );
    assert_eq!(
        (
            call.brsymbol.as_str(),
            call.token.as_str(),
            call.name.as_str(),
            call.strike
        ),
        (
            "BTC-17DEC26-44250-C-USDT",
            "BTC-17DEC26-44250-C-USDT",
            "BTC",
            44250.0
        )
    );
    assert_eq!((rows[0].lot, call.tick_size), (Some(0.01), 5.0));
    assert_eq!(
        (call.exchange.as_str(), call.brexchange.as_str()),
        ("CRYPTO", "COINDCX")
    );
}

#[test]
fn option_symbol_pads_the_day_the_broker_leaves_bare() {
    // CoinDCX writes 1JAN27; OpenAlgo's option tools build 01JAN27.
    let rows = mc::option_rows(&[option(
        json!({"symbol": "BTC-1JAN27-44250-C-USDT", "expiryTime": "1798790400000"}),
    )]);
    assert_eq!(rows[0].row.symbol, "BTC01JAN2744250CE");
    assert_eq!(rows[0].row.expiry, "01-JAN-27");
}

#[test]
fn option_tokens_do_not_collide_with_spot_or_futures() {
    let opt = tokens(&mc::option_rows(&[option(json!({}))]));
    let spot = tokens(&mc::spot_rows(&[
        json!({"coindcx_name": "BTCUSDT", "pair": "B-BTC_USDT", "status": "active"}),
    ]));
    let fut = tokens(&mc::futures_rows(&[
        json!({"pair": "B-BTC_USDT", "status": "active"}),
    ]));
    assert!(opt.iter().all(|t| !spot.contains(t) && !fut.contains(t)));
}

#[test]
fn perpetual_is_named_the_way_the_option_tools_look_it_up() {
    assert_eq!(mc::futures_symbol("B-BTC_USDT"), "BTCUSDFUT");
    assert_eq!(mc::futures_symbol("B-1000SHIB_USDT"), "1000SHIBUSDFUT");
}

#[test]
fn a_fractional_lot_is_kept_beside_the_row_and_the_first_token_wins() {
    let m = assemble([
        mc::spot_rows(&[spot_market()]),
        mc::futures_rows(&[futures_instrument(), futures_instrument()]),
        Vec::new(),
    ]);
    assert_eq!(m.rows.len(), 2);
    assert!(m.rows.iter().all(|r| r.lot_size == 1));
    assert_eq!(m.lot_sizes.get("S:I-BTC_INR"), Some(&1e-05));
    assert_eq!(m.contract_values.get("B-BTC_USDT"), Some(&1.0));
}

// -- order payloads ---------------------------------------------------------------

#[test]
fn futures_market_has_no_price_and_no_time_in_force() {
    let o = futures_payload(&order("BTCUSDFUT", "MARKET", 0.0, None), &qty("0.5"), None).unwrap();
    assert_eq!(
        (o["order_type"].as_str(), o["side"].as_str()),
        (Some("market_order"), Some("buy"))
    );
    assert!(o.get("price").is_none() && o.get("time_in_force").is_none());
    assert_eq!(o["total_quantity"], "0.5");
    assert_eq!(o["pair"], "B-BTC_USDT");
    assert!(o.get("leverage").is_none());
}

#[test]
fn futures_stop_orders_and_the_leverage_set_before() {
    let sl = futures_payload(
        &order("BTCUSDFUT", "SL", 100.0, Some(99.0)),
        &qty("0.5"),
        Some(5),
    )
    .unwrap();
    assert_eq!(
        (
            sl["order_type"].as_str(),
            sl["price"].as_str(),
            sl["stop_price"].as_str()
        ),
        (Some("stop_limit"), Some("100"), Some("99"))
    );
    assert_eq!(sl["leverage"], 5);
    let slm = futures_payload(
        &order("BTCUSDFUT", "SL-M", 0.0, Some(99.0)),
        &qty("0.5"),
        None,
    )
    .unwrap();
    assert_eq!(slm["order_type"], "stop_market");
    assert!(slm.get("price").is_none());
}

#[test]
fn limit_without_price_is_refused() {
    let e =
        futures_payload(&order("BTCUSDFUT", "LIMIT", 0.0, None), &qty("0.5"), None).unwrap_err();
    assert!(e.to_string().contains("price"), "{e}");
}

#[test]
fn spot_refuses_stop_orders() {
    let e = spot_payload(&order("BTCINR", "SL-M", 0.0, Some(1.0)), &qty("1"), "c").unwrap_err();
    assert!(e.to_string().contains("MARKET and LIMIT"), "{e}");
}

#[test]
fn spot_limit_payload() {
    let id = super::orders::new_client_order_id();
    let o = spot_payload(
        &order("BTCINR", "LIMIT", 4_500_000.0, None),
        &qty("0.0001"),
        &id,
    )
    .unwrap();
    assert_eq!(o["market"], "BTCINR");
    assert_eq!(o["price_per_unit"], "4500000");
    assert_eq!(o["total_quantity"], "0.0001");
    assert!(o["client_order_id"].as_str().unwrap().len() <= 36);
}

#[test]
fn unknown_exchange_and_option_orders_are_refused_with_a_way_forward() {
    let m = master();
    let spot = m.by_symbol("CRYPTO", "BTCINR").unwrap();
    assert_eq!(
        tradable("BTCINR", Exchange::Crypto, &spot).unwrap(),
        Tradable::Spot
    );
    let e = tradable("BTCINR", Exchange::Nse, &spot).unwrap_err();
    assert!(e.to_string().contains("CRYPTO"), "{e}");
    let ce = m.by_symbol("CRYPTO", "BTC17DEC2644250CE").unwrap();
    let e = tradable("BTC17DEC2644250CE", Exchange::Crypto, &ce).unwrap_err();
    assert!(e.to_string().contains("CoinDCX app"), "{e}");
}

#[test]
fn spot_ids_are_numbers_and_futures_ids_uuids() {
    use super::orders::is_spot_order_id;
    assert!(is_spot_order_id("815052513"));
    assert!(!is_spot_order_id("714d2080-1fe3-4c6e-ba81-9d2ac9a46003"));
    assert!(!is_spot_order_id(""));
}

// -- order book mapping ------------------------------------------------------------

#[test]
fn order_mapping_statuses_and_symbols() {
    let m = master();
    let fut = map_order(
        &Row::new(
            Kind::Futures,
            json!({
                "id": "u1", "pair": "B-BTC_USDT", "side": "sell", "status": "untriggered",
                "order_type": "stop_market", "total_quantity": 1.0, "remaining_quantity": 1.0,
                "stop_price": 99.0, "price": 0.0, "created_at": 1797400000000_i64,
            }),
        ),
        &m,
    );
    assert_eq!(
        (fut.row.symbol.as_str(), fut.row.order_type.as_str()),
        ("BTCUSDFUT", "SL-M")
    );
    assert_eq!(
        (fut.row.status.as_str(), fut.row.product.as_str()),
        ("open", "NRML")
    );
    let spot = map_order(
        &Row::new(
            Kind::Spot,
            json!({
                "id": "8", "market": "BTCINR", "side": "buy", "status": "partially_filled",
                "order_type": "limit_order", "total_quantity": 2, "remaining_quantity": 1,
                "price_per_unit": 10, "created_at": "2026-12-16T05:00:00.000Z",
            }),
        ),
        &m,
    );
    assert_eq!(
        (spot.row.symbol.as_str(), spot.row.product.as_str()),
        ("BTCINR", "CNC")
    );
    assert_eq!(spot.row.filled_quantity, 1);
    assert_eq!(spot.row.order_timestamp, "2026-12-16 10:30:00");
    assert_eq!(spot.row.status, "open");
}

/// A cancelled order's remaining size is 0, so `total - remaining` alone
/// reads it as filled in full.
#[test]
fn a_cancelled_or_rejected_order_reports_only_what_filled() {
    let m = master();
    // (kind, status, total, remaining, cancelled, average price) -> fill
    let cases = [
        (Kind::Futures, "cancelled", 10, 0, Some(10), 0.0, Some(0)),
        (
            Kind::Futures,
            "partially_cancelled",
            10,
            0,
            Some(6),
            101.5,
            Some(4),
        ),
        (Kind::Futures, "rejected", 10, 0, None, 0.0, Some(0)),
        (Kind::Futures, "filled", 10, 0, Some(0), 101.5, Some(10)),
        (
            Kind::Futures,
            "partially_filled",
            10,
            7,
            Some(0),
            101.5,
            Some(3),
        ),
        (Kind::Spot, "cancelled", 10, 0, None, 0.0, Some(0)),
        // The rest still shown as remaining.
        (
            Kind::Spot,
            "partially_cancelled",
            10,
            6,
            None,
            101.5,
            Some(4),
        ),
        // Something filled, and the row does not say how much.
        (Kind::Spot, "partially_cancelled", 10, 0, None, 101.5, None),
        (Kind::Spot, "cancelled", 10, 0, None, 101.5, None),
    ];
    for (kind, status, total, remaining, cancelled, avg, want) in cases {
        let mut v = json!({
            "id": "1", "pair": "B-BTC_USDT", "market": "BTCINR", "side": "buy",
            "status": status, "order_type": "limit_order", "avg_price": avg,
            "total_quantity": total, "remaining_quantity": remaining,
        });
        if let Some(c) = cancelled {
            v["cancelled_quantity"] = json!(c);
        }
        let row = map_order(&Row::new(kind, v.clone()), &m).row;
        assert_eq!(row.reported_filled_quantity, want, "{v}");
        assert_eq!(row.filled_quantity, want.unwrap_or(0), "{v}");
        assert_eq!(row.quantity, 10);
    }
}

// -- stream ---------------------------------------------------------------------------

fn ticker() -> Value {
    json!({
        "symbol": "BTC-17DEC26-44250-C-USDT",
        "lastPrice": "720",
        "highPrice24h": "920",
        "lowPrice24h": "695",
        "bidPrice": "725",
        "askPrice": "730",
        "volume24h": "5.27",
        "openInterest": "2.63",
        "change24h": "0.0714285",
    })
}

#[test]
fn option_stream_fields_and_channels() {
    let f = Fields::of_ticker(&ticker());
    assert_eq!(
        (f.ltp, f.bid_price, f.oi),
        (Some(720.0), Some(725.0), Some(2.63))
    );
    assert!((f.change_percent.unwrap() - 7.14285).abs() < 1e-9);
    assert_eq!(f.bid_qty, None); // the broker did not send it
    let sym = "BTC-17DEC26-44250-C-USDT";
    assert_eq!(kind_of(sym), StreamKind::Options);
    assert_eq!(
        channels(StreamKind::Options, sym, sym, FeedMode::Quote),
        [format!("{sym}.ticker")]
    );
    assert_eq!(
        channels(StreamKind::Options, sym, sym, FeedMode::Depth),
        [format!("{sym}.ticker"), format!("{sym}.orderbook.25")]
    );
}

#[test]
fn spot_and_futures_channels_per_mode() {
    assert_eq!(kind_of("S:I-BTC_INR"), StreamKind::Spot);
    assert_eq!(kind_of("B-BTC_USDT"), StreamKind::Futures);
    assert_eq!(
        channels(StreamKind::Spot, "BTCINR", "I-BTC_INR", FeedMode::Ltp),
        ["currentPrices@spot@1s"]
    );
    assert_eq!(
        channels(StreamKind::Spot, "BTCINR", "I-BTC_INR", FeedMode::Quote),
        ["currentPrices@spot@1s", "priceStats@spot@60s"]
    );
    assert_eq!(
        channels(StreamKind::Spot, "BTCINR", "I-BTC_INR", FeedMode::Depth),
        ["currentPrices@spot@1s", "I-BTC_INR@orderbook@20"]
    );
    assert_eq!(
        channels(
            StreamKind::Futures,
            "B-BTC_USDT",
            "B-BTC_USDT",
            FeedMode::Depth
        ),
        [
            "currentPrices@futures@rt",
            "B-BTC_USDT@orderbook@10-futures"
        ]
    );
    assert_eq!(depth_name(StreamKind::Futures, "B-BTC_USDT"), "BTCUSDT");
    assert_eq!(depth_name(StreamKind::Spot, "BTCINR"), "BTCINR");
}

#[test]
fn merging_widens_the_range_and_derives_the_close() {
    let mut m = Merged::default();
    m.seed(Fields {
        ltp: Some(100.0),
        high: Some(110.0),
        low: Some(90.0),
        change_percent: Some(25.0),
        ..Default::default()
    });
    assert_eq!(m.close, Some(80.0));
    assert_eq!(m.change(), Some(20.0));
    m.merge(Fields {
        ltp: Some(120.0),
        ..Default::default()
    });
    assert_eq!((m.f.high, m.f.low), (Some(120.0), Some(90.0)));
    // The change follows the last percentage, as the web's merge.
    assert_eq!(m.close, Some(80.0));
    m.merge(Fields {
        ltp: Some(85.0),
        ..Default::default()
    });
    assert_eq!(m.f.low, Some(85.0));
}

/// The feed holding `BTCINR` (spot) at `mode`, connected.
fn spot_feed(mode: FeedMode) -> (CoinDcxFeed, FeedSubscription) {
    struct NoSeed;
    #[async_trait::async_trait]
    impl Seeder for NoSeed {
        async fn seed(&self, _: StreamKind, _: &str) -> Option<Value> {
            None
        }
    }
    let mut feed = CoinDcxFeed::new(Endpoints::default(), Arc::new(NoSeed));
    feed.on_connected();
    let sub = FeedSubscription {
        symbol: "BTCINR".into(),
        exchange: "CRYPTO".into(),
        token: "S:I-BTC_INR".into(),
        brsymbol: "BTCINR".into(),
        brexchange: "COINDCX".into(),
        mode,
        depth: 5,
    };
    feed.subscribe_frames(std::slice::from_ref(&sub));
    (feed, sub)
}

const SPOT_SNAPSHOT: &str = r#"{"openalgo_coindcx_seed":{"kind":"spot","brsymbol":"BTCINR",
    "fields":{"ltp":200.0,"high":210.0,"low":190.0,"change_percent":25.0,
              "bid_price":199.0,"ask_price":201.0}}}"#;

fn last_tick(events: &[FeedEvent]) -> NormalizedTick {
    events
        .iter()
        .rev()
        .find_map(|e| match e {
            FeedEvent::Tick(t) => Some(t.clone()),
            _ => None,
        })
        .expect("a tick")
}

/// The snapshot is read over REST and can wait in line behind others, so it
/// can arrive after the stream's first price. That price is the newer one:
/// the snapshot fills in the day's range and the previous close only.
#[test]
fn a_late_snapshot_never_replaces_a_newer_live_price() {
    let price = r#"42["currentPrices@spot#update",{"data":"{\"prices\":{\"BTCINR\":\"220\"}}"}]"#;
    let snapshot = SPOT_SNAPSHOT.replace('\n', "");
    let (mut feed, _) = spot_feed(FeedMode::Quote);
    assert_eq!(last_tick(&feed.parse_text(price)).ltp, 220.0);
    let t = last_tick(&feed.parse_text(&snapshot));
    assert_eq!(t.ltp, 220.0, "the snapshot's 200 is older");
    assert_eq!((t.high, t.low), (220.0, 190.0), "its range holds the price");
    assert_eq!(t.close, 160.0, "200 / 1.25, from its own price and change");
    assert_eq!(t.change, 60.0);
    assert_eq!(t.extras.bid_price, Some(199.0));

    // In time, it is the first value, as on the web.
    let (mut feed, _) = spot_feed(FeedMode::Quote);
    let t = last_tick(&feed.parse_text(&snapshot));
    assert_eq!((t.ltp, t.high, t.close), (200.0, 210.0, 160.0));
    assert_eq!(last_tick(&feed.parse_text(price)).ltp, 220.0);
}

/// A book that came first says who bids and asks, also that nobody bids.
#[test]
fn a_late_snapshot_never_brings_back_a_bid_the_book_does_not_have() {
    let book = r#"42["depth-snapshot",{"data":"{\"pr\":\"spot\",\"s\":\"BTCINR\",\"bids\":{},\"asks\":{\"222\":\"1\"}}"}]"#;
    let (mut feed, _) = spot_feed(FeedMode::Depth);
    assert!(!feed.parse_text(book).is_empty());
    let t = last_tick(&feed.parse_text(&SPOT_SNAPSHOT.replace('\n', "")));
    assert_eq!(t.ltp, 200.0, "no live price yet");
    assert_eq!(t.extras.bid_price, None);
    assert_eq!(t.extras.ask_price, Some(222.0));
}

/// A subscription that ends before its snapshot came takes the request back,
/// so a closed option chain does not hold up the next one; one that was
/// answered has nothing to take back.
#[test]
fn a_snapshot_no_longer_wanted_is_taken_back() {
    let take_back = stream_relay::seed_drop_frame(StreamKind::Spot, "BTCINR");
    let (mut feed, sub) = spot_feed(FeedMode::Quote);
    let quote = std::slice::from_ref(&sub);
    assert!(feed.unsubscribe_frames(quote).contains(&take_back));

    let (mut feed, _) = spot_feed(FeedMode::Quote);
    feed.parse_text(&SPOT_SNAPSHOT.replace('\n', ""));
    assert!(!feed.unsubscribe_frames(quote).contains(&take_back));
}
