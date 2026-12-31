//! Firstock mapping, master and feed tests against recorded payloads
//! (`src-tauri/tests/fixtures/brokers/firstock/`).

use super::data::{to_depth, to_quote};
use super::mapping::*;
use super::master_contract::{index_symbol, parse_file, parse_index_list};
use super::streaming::FirstockFeed;
use super::*;
use crate::brokers::common::mapping::{Action, PriceType};
use crate::brokers::common::streaming::{FeedEvent, FeedMode, FeedSubscription, Message};
use crate::brokers::families::noren::mapping::MppOrder;
use serde_json::{json, Value};

macro_rules! fixture {
    ($name:literal) => {
        include_str!(concat!("../../../tests/fixtures/brokers/firstock/", $name))
    };
}

fn resp(name: &str) -> Value {
    let all: Value = serde_json::from_str(fixture!("responses.json")).unwrap();
    all[name].clone()
}

fn master() -> SymbolResolver {
    let mut rows = parse_file("NSE", fixture!("NSE.csv"));
    rows.extend(parse_file("BSE", fixture!("BSE.csv")));
    rows.extend(parse_file("NFO", fixture!("NFO.csv")));
    rows.extend(parse_index_list(&resp("index_list")));
    let r = SymbolResolver::new();
    r.load(rows);
    r
}

fn list(name: &str) -> Vec<Value> {
    resp(name)["data"].as_array().cloned().unwrap()
}

#[test]
fn master_csvs_and_index_list() {
    let r = master();
    let sbin = r.by_symbol("NSE", "SBIN").unwrap();
    assert_eq!((sbin.brsymbol.as_str(), sbin.tick_size), ("SBIN-EQ", 0.05));
    assert_eq!(
        r.by_symbol("NSE", "YESBANK").unwrap().brsymbol,
        "YESBANK-BE"
    );
    let nifty = r.by_symbol("NSE_INDEX", "NIFTY").unwrap();
    assert_eq!(
        (nifty.brexchange.as_str(), nifty.token.as_str()),
        ("NSE", "26000")
    );
    assert!(r.by_symbol("NSE_INDEX", "FINNIFTY").is_some());
    assert!(r.by_symbol("NSE_INDEX", "BANKNIFTY").is_some());
    assert_eq!(
        r.by_symbol("BSE_INDEX", "SENSEX").unwrap().brexchange,
        "BSE"
    );
    assert!(r
        .by_symbol("BSE_INDEX", "BSEINFORMATIONTECHNOLOGY")
        .is_some());
    let fut = r.by_symbol("NFO", "NIFTY27OCT26FUT").unwrap();
    assert_eq!((fut.expiry.as_str(), fut.lot_size), ("27-OCT-26", 75));
    assert!(r.by_symbol("NFO", "NIFTY27OCT2625000CE").is_some());
    assert_eq!(
        index_symbol("NIFTY MIDCAP 150", "", "NSE"),
        "NIFTYMIDCAP150"
    );
    assert_eq!(index_symbol("Some New Index", "", "NSE"), "SOMENEWINDEX");
}

#[test]
fn credentials_and_session() {
    assert_eq!(user_from_vendor("AB1234_API"), "AB1234");
    assert_eq!(user_from_vendor("AB1234"), "AB1234");
    let b = login_body("AB1234", "pw", "123456", "AB1234_API", "key");
    assert_eq!(b["password"], sha256_hex(&["pw"]));
    assert_eq!(b["TOTP"], "123456");
    assert_eq!(b["vendorCode"], "AB1234_API");
    let s = session(&AuthToken::new("AB1234:::jk")).unwrap();
    assert_eq!((s.uid.as_str(), s.jkey.as_str()), ("AB1234", "jk"));
    assert!(session(&AuthToken::new("jk")).is_err());
    assert_eq!(
        error_message(&resp("cancel_failed")),
        "Order not found to cancel"
    );
    assert!(matches!(
        firstock_error(&json!({"status":"failed","error":{"message":"Invalid jKey"}})),
        AppError::Auth(_)
    ));
}

#[test]
fn books_are_openalgo_shaped() {
    let r = master();
    let orders: Vec<Order> = list("order_book")
        .iter()
        .map(|o| map_order(o, &r))
        .collect();
    assert_eq!(
        (
            orders[0].symbol.as_str(),
            orders[0].product.as_str(),
            orders[0].order_type.as_str(),
            orders[0].status.as_str()
        ),
        ("SBIN", "CNC", "LIMIT", "open")
    );
    assert_eq!(orders[1].symbol, "NIFTY27OCT26FUT");
    assert_eq!(
        (orders[1].status.as_str(), orders[1].order_type.as_str()),
        ("trigger_pending", "SL-M")
    );
    assert_eq!(
        orders[2].rejection_reason.as_deref(),
        Some("RMS:Margin Exceeds")
    );
    assert_eq!(
        (orders[2].order_type.as_str(), orders[2].product.as_str()),
        ("LIMIT", "MIS")
    );
    assert_eq!(orders[3].status, "complete");
    let trades: Vec<Trade> = list("trade_book")
        .iter()
        .map(|t| map_trade(t, &r))
        .collect();
    assert_eq!(
        (trades[0].symbol.as_str(), trades[0].side.as_str()),
        ("SBIN", "SELL")
    );
    assert_eq!(trades[0].trade_value, 4059.75);
    assert_eq!(trades[0].trade_id, "77001");
    let pos: Vec<Position> = list("positions")
        .iter()
        .map(|p| map_position(p, &r))
        .collect();
    assert_eq!((pos[0].quantity, pos[0].product.as_str()), (-75, "NRML"));
    assert_eq!((pos[0].pnl, pos[0].unrealized_pnl), (150.0, 1500.0));
    let h = map_holdings(&list("holdings"), &r);
    assert_eq!(h.len(), 1);
    assert_eq!(
        (h[0].symbol.as_str(), h[0].exchange.as_str(), h[0].quantity),
        ("SBIN", "NSE", 0)
    );
    let f = funds_from(&resp("limit")["data"]);
    assert_eq!(
        (f.available_cash, f.collateral, f.utilised_debits),
        (85000.0, 2500.0, 20000.0)
    );
    assert_eq!((f.m2m_realized, f.m2m_unrealized), (0.0, 0.0));
    assert_eq!(map_status("CANCELED"), "cancelled");
    assert_eq!(map_status("PENDING"), "open");
}

fn order(pt: &str) -> ResolvedOrder {
    let req = OrderRequest {
        symbol: "SBIN".into(),
        exchange: "NSE".into(),
        side: "BUY".into(),
        quantity: 10,
        price: 0.0,
        order_type: pt.into(),
        product: "MIS".into(),
        validity: "DAY".into(),
        trigger_price: None,
        disclosed_quantity: None,
        amo: false,
    };
    ResolvedOrder::resolve(&req, &master()).unwrap()
}

#[test]
fn order_payloads_and_mpp() {
    let b = place_body(&order("MARKET"), Some(812.4)).unwrap();
    assert_eq!(
        b,
        json!({"exchange":"NSE","tradingSymbol":"SBIN-EQ","quantity":"10","price":"816.45",
               "triggerPrice":"0","product":"I","transactionType":"B","priceType":"LMT",
               "retention":"DAY","mkt_protection":"0","remarks":"Place Order"})
    );
    // No quote: sent as MKT, server-side protection applies.
    assert_eq!(
        place_body(&order("MARKET"), None).unwrap()["priceType"],
        "MKT"
    );
    let terms = |action, pricetype, price, trigger| MppOrder {
        symbol: "SBIN",
        action,
        pricetype,
        price,
        trigger,
    };
    // SL-M is priced off its trigger whatever the LTP (web #2390).
    assert_eq!(
        mpp(
            &terms(Action::Sell, PriceType::SlM, 0.0, 980.0),
            Some(1000.0),
            0.05,
            false
        )
        .unwrap(),
        ("SL-LMT", "975.1".into(), "0")
    );
    // Modify without a quote defers to the server with mkt_protection 1.
    assert_eq!(
        mpp(
            &terms(Action::Buy, PriceType::Market, 0.0, 0.0),
            None,
            0.05,
            true
        )
        .unwrap(),
        ("MKT", "0".into(), "1")
    );
    assert_eq!(
        mpp(
            &terms(Action::Buy, PriceType::Limit, 811.0, 0.0),
            None,
            0.05,
            true
        )
        .unwrap(),
        ("LMT", "811".into(), "0")
    );
    let basket = basket_body(vec![
        json!({"tradingSymbol":"A"}),
        json!({"tradingSymbol":"B"}),
    ])
    .unwrap();
    assert_eq!(basket["BasketList_Params"], json!([{"tradingSymbol":"B"}]));
}

#[test]
fn quotes_and_depth() {
    let k = QuoteKey::new("NSE", "SBIN");
    let q = to_quote(&k, &resp("quote")["data"]);
    assert_eq!(
        (q.ltp, q.close, q.bid, q.ask, q.bid_qty),
        (812.4, 808.0, 812.35, 812.45, 100)
    );
    let d = to_depth(&k, &resp("quote")["data"]);
    assert_eq!(
        (d.bids[1].price, d.asks[1].quantity, d.asks[4].price),
        (812.3, 210, 0.0)
    );
    assert_eq!((d.total_buy_qty, d.total_sell_qty), (345678, 456789));
}

fn sub(symbol: &str, exchange: &str, token: &str, mode: FeedMode) -> FeedSubscription {
    FeedSubscription {
        symbol: symbol.into(),
        exchange: exchange.into(),
        token: token.into(),
        brsymbol: String::new(),
        brexchange: exchange.into(),
        mode,
        depth: 5,
    }
}

#[test]
fn feed_url_frames_and_ticks() {
    use crate::brokers::common::streaming::BrokerFeed;
    let mut f = FirstockFeed::new(WS_URL, "AB1234", "jk/1");
    let req = f.ws_request().unwrap();
    assert_eq!(
        req.uri().to_string(),
        "wss://socket.firstock.in/V2/ws?userId=AB1234&jKey=jk%2F1&source=developer-api"
    );
    assert!(f.on_connected().is_empty());
    assert!(f.awaits_auth_ack());
    let frames = f.subscribe_frames(&[
        sub("SBIN", "NSE", "3045", FeedMode::Quote),
        sub("NIFTY27OCT26FUT", "NFO", "54321", FeedMode::Depth),
    ]);
    match &frames[0] {
        Message::Text(t) => assert_eq!(
            serde_json::from_str::<Value>(t).unwrap(),
            json!({"action":"subscribe","tokens":"NSE:3045|NFO:54321"})
        ),
        _ => panic!(),
    }
    let ev = f.parse_text(&resp("feed_v1").to_string());
    let FeedEvent::Tick(t) = &ev[0] else { panic!() };
    assert_eq!(
        (t.symbol.as_str(), t.ltp, t.close, t.volume),
        ("SBIN", 812.4, 808.0, 1234567)
    );
    assert_eq!(t.change, 4.4);
    let ev = f.parse_text(&resp("feed_v2").to_string());
    assert_eq!(ev.len(), 2);
    let FeedEvent::Tick(t) = &ev[0] else { panic!() };
    assert_eq!((t.ltp, t.open, t.oi, t.volume), (25080.0, 0.0, 9876525, 0));
    let FeedEvent::Depth(d) = &ev[1] else {
        panic!()
    };
    assert_eq!((d.buy[0].price, d.sell[0].quantity), (25079.9, 150));
    // The sentinel ask is dropped and no zero level is added: a side has
    // the levels Firstock sent (lead rule 2026-11-09).
    assert_eq!((d.buy.len(), d.sell.len()), (1, 1));
    assert!(matches!(
        f.parse_text(&resp("feed_failed").to_string())[0],
        FeedEvent::AuthFailed(_)
    ));
    assert_eq!(f.cached(), 2);
    let u = f.unsubscribe_frames(&[sub("SBIN", "NSE", "3045", FeedMode::Quote)]);
    assert_eq!(u.len(), 1);
    assert_eq!(f.cached(), 1);
    assert!(f.parse_text(&resp("feed_v1").to_string()).is_empty());
    assert!(matches!(f.heartbeat().unwrap().1, Message::Ping(_)));
}

/// A run of subscriptions is one frame without repeated instruments; mode
/// changes need no wire frame (web test_firstock_batch_subscriptions.py).
#[test]
fn subscribe_run_is_one_deduplicated_frame() {
    let mut f = FirstockFeed::new("wss://x", "u", "k");
    let frames = f.subscribe_frames(&[
        sub("SBIN", "NSE", "3045", FeedMode::Ltp),
        sub("TCS", "NSE", "11536", FeedMode::Quote),
        sub("SBIN", "NSE", "3045", FeedMode::Ltp),
        sub("NIFTY27OCT26FUT", "NFO", "54321", FeedMode::Depth),
    ]);
    assert_eq!(frames.len(), 1);
    match &frames[0] {
        Message::Text(t) => assert_eq!(
            serde_json::from_str::<Value>(t).unwrap(),
            json!({"action":"subscribe","tokens":"NSE:3045|NSE:11536|NFO:54321"})
        ),
        _ => panic!(),
    }
    assert!(f
        .mode_change_frames(
            &sub("SBIN", "NSE", "3045", FeedMode::Ltp),
            &sub("SBIN", "NSE", "3045", FeedMode::Depth)
        )
        .is_empty());
    assert!(f.subscribe_frames(&[]).is_empty());
}

/// Unsubscribing one instrument of a batch retires only that instrument;
/// the others keep streaming (web test_firstock_batch_subscriptions.py
/// test_unsubscribe_retires_batched_tracking_only_after_last_token). A new
/// connection starts without the old snapshots
/// (test_connection_close_clears_batch_tracking_before_reconnect).
#[test]
fn unsubscribe_retires_only_its_instrument_from_a_batch() {
    use crate::brokers::common::streaming::BrokerFeed;
    let mut f = FirstockFeed::new(WS_URL, "AB1234", "jk");
    let frames = f.subscribe_frames(&[
        sub("SBIN", "NSE", "3045", FeedMode::Quote),
        sub("NIFTY27OCT26FUT", "NFO", "54321", FeedMode::Depth),
    ]);
    assert_eq!(frames.len(), 1);
    assert!(!f.parse_text(&resp("feed_v1").to_string()).is_empty());
    assert!(!f.parse_text(&resp("feed_v2").to_string()).is_empty());
    let u = f.unsubscribe_frames(&[sub("NIFTY27OCT26FUT", "NFO", "54321", FeedMode::Depth)]);
    match &u[..] {
        [Message::Text(t)] => assert_eq!(
            serde_json::from_str::<Value>(t).unwrap(),
            json!({"action":"unsubscribe","tokens":"NFO:54321"})
        ),
        other => panic!("{other:?}"),
    }
    // SBIN, from the same batch, still streams; the future no longer does.
    assert!(!f.parse_text(&resp("feed_v1").to_string()).is_empty());
    assert!(f.parse_text(&resp("feed_v2").to_string()).is_empty());
    assert_eq!(f.cached(), 1);
    assert!(f.on_connected().is_empty());
    assert_eq!(f.cached(), 0);
}

/// web test_a_closed_option_chain_is_dropped_in_one_message
/// (openalgo#3009): a run of releases is one frame. The manager hands a run
/// over whole (`subscription_bursts_reach_the_feed_as_one_run`).
#[test]
fn a_closed_option_chain_is_dropped_in_one_message() {
    use crate::brokers::common::streaming::BrokerFeed;
    let mut f = FirstockFeed::new(WS_URL, "AB1234", "jk");
    let chain: Vec<FeedSubscription> = (0..100)
        .map(|n| sub(&format!("S{n}"), "NFO", &n.to_string(), FeedMode::Quote))
        .collect();
    f.subscribe_frames(&chain);
    let tokens: Vec<String> = (0..100).map(|n| format!("NFO:{n}")).collect();
    match &f.unsubscribe_frames(&chain)[..] {
        [Message::Text(t)] => assert_eq!(
            serde_json::from_str::<Value>(t).unwrap(),
            json!({"action": "unsubscribe", "tokens": tokens.join("|")})
        ),
        other => panic!("{other:?}"),
    }
}

/// web test_a_tick_goes_to_every_mode_of_its_own_scrip_only: the same token
/// on another exchange is another instrument.
#[test]
fn a_tick_goes_to_its_own_scrip_only() {
    use crate::brokers::common::streaming::BrokerFeed;
    let mut f = FirstockFeed::new(WS_URL, "AB1234", "jk");
    f.subscribe_frames(&[
        sub("S1", "NFO", "1", FeedMode::Quote),
        sub("S2", "NFO", "2", FeedMode::Quote),
        sub("S1", "BFO", "1", FeedMode::Quote),
    ]);
    let frame = json!({
        "NFO:1": {"i_last_traded_price": 12345}, "NFO:9": {"i_last_traded_price": 1},
    });
    match &f.parse_text(&frame.to_string())[..] {
        [FeedEvent::Tick(t)] => {
            assert_eq!(
                (t.exchange.as_str(), t.symbol.as_str(), t.ltp),
                ("NFO", "S1", 123.45)
            );
        }
        other => panic!("{other:?}"),
    }
}

/// web test_a_refused_login_is_not_retried: only a 401 asks for a new
/// login. Any other refused upgrade passes, so the feed connects again.
#[test]
fn only_a_refused_login_ends_the_reconnecting() {
    use crate::brokers::common::streaming::BrokerFeed;
    let f = FirstockFeed::new(WS_URL, "AB1234", "jk");
    assert!(f.is_auth_failure(Some(401)));
    for passing in [Some(403), Some(429), Some(502), None] {
        assert!(!f.is_auth_failure(passing), "{passing:?}");
    }
}

/// Audit FB-01 (web `firstock_websocket.py::_on_message`, which queues every
/// subscription until `{"status":"success"}`): the feed waits for Firstock's
/// answer to the address's credentials, and that answer is what lets the
/// subscriptions go; a refusal stops it.
#[test]
fn subscriptions_wait_for_firstocks_login_answer() {
    use crate::brokers::common::streaming::BrokerFeed;
    let mut f = FirstockFeed::new(WS_URL, "AB1234", "jk");
    assert!(f.awaits_auth_ack());
    assert_eq!(
        f.parse_text(r#"{"status":"success","message":"Authentication successful"}"#),
        vec![FeedEvent::AuthOk]
    );
    assert!(matches!(
        f.parse_text(&resp("feed_failed").to_string())[..],
        [FeedEvent::AuthFailed(_)]
    ));
}

/// Audit FB-02 (web `firstock_adapter.py::_filter_depth_data` and
/// `_update_market_snapshot`): a level whose price, quantity or orders is
/// the "no value" sentinel, or with neither a price nor a quantity, is
/// dropped before the side is stored, and a side with no valid level keeps
/// the previous one. The audit's case: a valid bid of 100.00 x 10 (1 order),
/// then a side of sentinels, keeps 100.00 x 10.
#[test]
fn an_invalid_depth_side_keeps_the_valid_book() {
    use crate::brokers::common::streaming::BrokerFeed;
    use crate::brokers::types::DepthLevel;
    const S: u64 = super::streaming::SENTINEL;
    let mut f = FirstockFeed::new(WS_URL, "AB1234", "jk");
    f.subscribe_frames(&[sub("SBIN", "NSE", "3045", FeedMode::Depth)]);
    let book = |ev: Vec<FeedEvent>| match ev.into_iter().nth(1) {
        Some(FeedEvent::Depth(d)) => d,
        other => panic!("no book: {other:?}"),
    };
    let side = |l: &[DepthLevel]| {
        l.iter()
            .map(|x| (x.price, x.quantity, x.orders))
            .collect::<Vec<_>>()
    };
    let tick = |buy: Value, sell: Value| {
        json!({"NSE:3045": {"i_last_traded_price": 10000, "best_buy": buy, "best_sell": sell}})
            .to_string()
    };
    let valid = json!([{"price": 10000, "quantity": 10, "orders": 1}]);
    let d = book(f.parse_text(&tick(valid.clone(), valid.clone())));
    assert_eq!(side(&d.buy)[0], (100.0, 10, 1));

    let sentinels = json!([
        {"price": S, "quantity": S, "orders": S},
        {"price": "9223372036854775808", "quantity": 5, "orders": 1}
    ]);
    let zeros = json!([{"price": 0, "quantity": 0, "orders": 0}]);
    let d = book(f.parse_text(&tick(sentinels, zeros)));
    assert_eq!(
        side(&d.buy)[0],
        (100.0, 10, 1),
        "a side of sentinels keeps the bid"
    );
    assert_eq!(
        side(&d.sell)[0],
        (100.0, 10, 1),
        "a side of zero levels keeps the ask"
    );

    let mixed = json!([
        {"price": 10005, "quantity": 7, "orders": 2},
        {"price": S, "quantity": 0, "orders": 0},
        {"price": 9995, "quantity": 3, "orders": 1},
        {"price": 9990, "quantity": S, "orders": 1}
    ]);
    let d = book(f.parse_text(&tick(mixed, valid)));
    assert_eq!(
        side(&d.buy),
        vec![(100.05, 7, 2), (99.95, 3, 1)],
        "invalid levels drop out instead of pushing valid ones down, and no zero level is added"
    );
}

/// The trade time of a Firstock quote tick for RELIANCE.
fn ltp_and_trade_time(f: &mut FirstockFeed, data: Value) -> (f64, i64) {
    let events = f.parse_text(&json!({ "NSE:2885": data }).to_string());
    match &events[..] {
        [FeedEvent::Tick(t)] => (t.ltp, t.last_trade_time_ms),
        other => panic!("no tick: {other:?}"),
    }
}

/// Firstock's ticks are partial updates (docs/port/market-data-frames.md,
/// "Partial-update feeds"): a new price without `i_last_trade_time` keeps
/// the cached time, as on the web, until a tick brings its own (the "no
/// value" sentinel is not one); a new connection starts afresh.
#[test]
fn a_partial_tick_keeps_the_trade_time_for_its_connection() {
    use crate::brokers::common::streaming::BrokerFeed;
    let mut f = FirstockFeed::new(WS_URL, "AB1234", "jk");
    f.subscribe_frames(&[sub("RELIANCE", "NSE", "2885", FeedMode::Quote)]);
    let first = json!({"i_last_traded_price": 129600, "i_last_trade_time": 1794302702});
    assert_eq!(
        ltp_and_trade_time(&mut f, first),
        (1296.0, 1_794_302_702_000)
    );
    assert_eq!(
        ltp_and_trade_time(&mut f, json!({"i_last_traded_price": 129700})),
        (1297.0, 1_794_302_702_000),
        "a new price without a time keeps the last one"
    );
    let sentinel = json!({
        "i_last_traded_price": 129710,
        "i_last_trade_time": super::streaming::SENTINEL
    });
    assert_eq!(
        ltp_and_trade_time(&mut f, sentinel),
        (1297.1, 1_794_302_702_000),
        "the no-value sentinel is no new time"
    );
    let timed = json!({"i_last_traded_price": 129750, "i_last_trade_time": 1794302712});
    assert_eq!(
        ltp_and_trade_time(&mut f, timed),
        (1297.5, 1_794_302_712_000)
    );
    f.on_connected();
    assert_eq!(
        ltp_and_trade_time(&mut f, json!({"i_last_traded_price": 129800})),
        (1298.0, 0),
        "a new connection starts afresh"
    );
}

/// No trade time yet on this connection: `ltt` is left out, never a receipt
/// time passed off as one (lead ruling, do-not-invent-data). A tick with a
/// time brings it, a partial tick keeps it, a new connection starts without.
#[test]
fn ltt_waits_for_the_connections_first_trade_time() {
    use crate::brokers::common::streaming::{BrokerFeed, NormalizedTick, QuoteField};
    fn tick(f: &mut FirstockFeed, data: Value) -> NormalizedTick {
        let events = f.parse_text(&json!({ "NSE:2885": data }).to_string());
        match events.into_iter().next() {
            Some(FeedEvent::Tick(t)) => t,
            other => panic!("no tick: {other:?}"),
        }
    }
    let left_out = |t: &NormalizedTick| t.absent.contains(QuoteField::LastTradeTime);
    let mut f = FirstockFeed::new(WS_URL, "AB1234", "jk");
    f.subscribe_frames(&[sub("RELIANCE", "NSE", "2885", FeedMode::Quote)]);

    let t = tick(&mut f, json!({"i_last_traded_price": 129600}));
    assert!(left_out(&t), "no time yet on this connection");
    let zero = json!({"i_last_traded_price": 129650, "i_last_trade_time": 0});
    assert!(left_out(&tick(&mut f, zero)), "a time of 0 is none");

    let timed = json!({"i_last_traded_price": 129700, "i_last_trade_time": 1794302702});
    let t = tick(&mut f, timed);
    assert!(!left_out(&t));
    assert_eq!(t.last_trade_time_ms, 1_794_302_702_000);
    let t = tick(&mut f, json!({"i_last_traded_price": 129750}));
    assert!(!left_out(&t), "a partial tick keeps it");
    assert_eq!(t.last_trade_time_ms, 1_794_302_702_000);

    f.on_connected();
    let t = tick(&mut f, json!({"i_last_traded_price": 129800}));
    assert!(left_out(&t), "a new connection starts without one");
}
