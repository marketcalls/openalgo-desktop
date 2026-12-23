//! Family unit tests. Payloads are built from the web's XTS code and the
//! XTS API shapes (`tests/fixtures/brokers/fivepaisaxts/`); no account data.

use super::auth::parse_session;
use super::binary;
use super::data::{
    depth_from, list_quotes, normalise_candles, ohlc_window, parse_ohlc, quote_from, quote_key,
};
use super::mapping::*;
use super::master_contract::{bse_index_symbol, parse_index_list, parse_segment};
use super::protection::Priced;
use super::socketio::{self, EioPacket, SioPacket};
use super::streaming::{
    normalise_message, socket_url, stall_reference, token_transport_allowed, ws_base, xts_time_ms,
    Command, FeedSource, XtsFeed, DATA_STALL_SECS,
};
use super::*;
use crate::brokers::common::mapping::{Action, PriceType, Product, Validity};
use crate::brokers::common::streaming::{FeedEvent, FeedMode, FeedSubscription, Message};
use chrono::NaiveDate;
use serde_json::{json, Value};

const BOOKS: &str = include_str!("../../../../tests/fixtures/brokers/fivepaisaxts/books.json");
const MARKET: &str = include_str!("../../../../tests/fixtures/brokers/fivepaisaxts/market.json");
const STREAM: &str = include_str!("../../../../tests/fixtures/brokers/fivepaisaxts/stream.json");

fn books() -> Value {
    serde_json::from_str(BOOKS).unwrap()
}
fn market() -> Value {
    serde_json::from_str(MARKET).unwrap()
}
fn stream(k: &str) -> String {
    let v: Value = serde_json::from_str(STREAM).unwrap();
    v[k].as_str().unwrap().to_string()
}

fn master() -> SymbolResolver {
    let mut rows = Vec::new();
    for (seg, body) in [
        (
            "NSECM",
            include_str!("../../../../tests/fixtures/brokers/fivepaisaxts/NSECM.txt"),
        ),
        (
            "NSEFO",
            include_str!("../../../../tests/fixtures/brokers/fivepaisaxts/NSEFO.txt"),
        ),
        (
            "BSECM",
            include_str!("../../../../tests/fixtures/brokers/fivepaisaxts/BSECM.txt"),
        ),
    ] {
        rows.extend(parse_segment(seg, body, &template()));
    }
    rows.extend(parse_index_list(1, &market()["indexlist_1"]["result"]));
    rows.extend(parse_index_list(11, &market()["indexlist_11"]["result"]));
    let r = SymbolResolver::new();
    r.load(rows);
    r
}

/// The template members' reading: every member switch off.
fn template() -> XtsHooks {
    XtsHooks::default()
}

/// The template with a funds `limitHeader` to look for.
fn funds_header(header: Option<&'static str>) -> XtsHooks {
    XtsHooks {
        funds_balance_header: header,
        ..XtsHooks::default()
    }
}

fn sub(symbol: &str, exchange: &str, token: &str, mode: FeedMode) -> FeedSubscription {
    FeedSubscription {
        symbol: symbol.into(),
        exchange: exchange.into(),
        token: token.into(),
        brsymbol: symbol.into(),
        brexchange: exchange.into(),
        mode,
        depth: 5,
    }
}

// ---------------------------------------------------------------------------
// Configs
// ---------------------------------------------------------------------------

fn all_configs() -> Vec<&'static XtsConfig> {
    vec![
        &crate::brokers::fivepaisaxts::CONFIG,
        &crate::brokers::jainamxts::CONFIG,
        &crate::brokers::compositedge::CONFIG,
        &crate::brokers::rmoney::CONFIG,
        &crate::brokers::ibulls::CONFIG,
        &crate::brokers::wisdom::CONFIG,
        &crate::brokers::iifl::CONFIG,
    ]
}

#[test]
fn every_member_config_is_well_formed() {
    for c in all_configs() {
        assert!(!c.base_url.ends_with('/'), "{}", c.id);
        assert!(c.base_url.starts_with("https://"), "{}", c.id);
        assert_eq!(c.interactive_path, "/interactive");
        assert!(c.socket_path.ends_with("/socket.io"), "{}", c.id);
        assert!(c.socket_login_path.ends_with("/auth/login"), "{}", c.id);
        assert!(c.master_segments.contains(&"NSECM"));
        assert!(c.supported_exchanges.contains(&Exchange::NseIndex));
        let b = XtsBroker::new(c, SymbolResolver::new());
        assert_eq!(b.id(), c.id);
        assert_eq!(b.login_kind(), LoginKind::ApiKeySecret);
        // 5paisa XTS has no `1s` (smallest compression 60, web #2504).
        let expected = if c.hooks.answers_as_documented { 9 } else { 10 };
        assert_eq!(b.timeframe_map().len(), expected, "{}", c.id);
        assert_eq!(b.capabilities().margin, c.hooks.margin_details);
    }
}

#[test]
fn member_deltas_match_the_audit_table() {
    use crate::brokers::*;
    let f = &fivepaisaxts::CONFIG;
    assert_eq!(f.base_url, "https://xtsmum.5paisa.com");
    assert_eq!(f.md_rest_path, "/apimarketdata");
    // Its feed logs in, when it has to, where history does (web #2484).
    assert_eq!(f.socket_login_path, "/apimarketdata/auth/login");
    assert_eq!(f.login, XtsLogin::Direct);
    assert_eq!(f.master_segments.len(), 4);
    assert_eq!(f.stream_mode_codes, [1512, 1501, 1502]);

    let j = &jainamxts::CONFIG;
    assert_eq!(j.base_url, "https://jtrade.jainam.in:5000");
    assert_eq!(j.md_rest_path, "/apibinarymarketdata");
    assert_eq!(j.socket_path, "/apibinarymarketdata/socket.io");
    assert_eq!(j.login, XtsLogin::DirectAccessToken);
    assert_eq!(j.binary_decoder, Some(BinaryDecoder::Jainam));

    let c = &compositedge::CONFIG;
    assert_eq!(c.login, XtsLogin::OAuthAccessToken);
    assert_eq!(c.master_segments.len(), 6);
    assert!(c.supported_exchanges.contains(&Exchange::Mcx));

    let r = &rmoney::CONFIG;
    // Web #2849: hosts without a port, the Interactive key login, and the
    // feed's login where quotes and history log in.
    assert_eq!(r.base_url, "https://xts.rmoneyindia.co.in");
    assert_eq!(r.md_rest_path, "/apibinarymarketdata");
    assert_eq!(r.socket_path, "/apimarketdata/socket.io");
    assert_eq!(r.socket_login_path, "/apibinarymarketdata/auth/login");
    assert!(r.socket_login_source);
    assert_eq!(r.subscription_path, "/apimarketdata");
    assert_eq!(r.login, XtsLogin::Direct);
    assert_eq!(r.hooks.history_window_days, 90);
    assert_eq!(r.stream_mode_codes, [1501, 1501, 1502]);
    assert_eq!(r.mode_code(1), 1501);
    assert_eq!(r.hooks.funds_balance_header, Some("ALL|ALL|ALL"));
    assert!(r.hooks.margin_details && r.hooks.multiquote_oi);
    assert_eq!(r.binary_decoder, Some(BinaryDecoder::Rmoney));

    let i = &ibulls::CONFIG;
    assert_eq!(i.md_rest_path, "/apibinarymarketdata");
    assert_eq!(i.socket_path, "/apimarketdata/socket.io");
    assert_eq!(
        i.master_segments,
        &["NSECM", "NSEFO", "BSECM", "BSEFO", "MCXFO"]
    );
    assert!(!i.supported_exchanges.contains(&Exchange::Cds));

    assert_eq!(wisdom::CONFIG.base_url, "https://trade.wisdomcapital.in");
    assert_eq!(wisdom::CONFIG.name, "Wisdom Capital (XTS)");
    assert_eq!(iifl::CONFIG.base_url, "https://ttblaze.iifl.com");
    assert_eq!(iifl::CONFIG.master_segments.len(), 6);
    assert_eq!(f.mode_code(1), 1512);
    assert_eq!(f.mode_code(2), 1501);
    assert_eq!(f.mode_code(3), 1502);
}

#[test]
fn thirdparty_url_carries_key_return_url_and_state() {
    let u = thirdparty_url(
        "compositedge",
        "app key",
        "http://127.0.0.1:5000/compositedge/callback",
        "st1",
    )
    .unwrap();
    assert!(u.starts_with("https://xts.compositedge.com/interactive/thirdparty?appKey=app%20key"));
    assert!(u.contains(
        "returnURL=http%3A%2F%2F127.0.0.1%3A5000%2Fcompositedge%2Fcallback%3Fstate%3Dst1"
    ));
    // RMoney signs in with its saved keys since web #2849: no redirect.
    assert!(thirdparty_url("rmoney", "k", "http://x/rmoney/callback", "s").is_none());
    assert!(thirdparty_url("iifl", "k", "r", "s").is_none());
    use crate::brokers::catalog;
    assert_ne!(catalog::auth_type("rmoney"), catalog::AuthType::OAuth);
    assert!(catalog::authorize_url("compositedge", "k", "r", "s").is_some());
    assert!(catalog::authorize_url("rmoney", "k", "r", "s").is_none());
    let p: std::collections::HashMap<String, String> =
        [("session".to_string(), "{}".to_string())].into();
    assert_eq!(
        catalog::extract_code("compositedge", &p).as_deref(),
        Some("{}")
    );
}

// ---------------------------------------------------------------------------
// Mapping
// ---------------------------------------------------------------------------

#[test]
fn exchange_maps() {
    assert_eq!(segment(Exchange::Nse), Some("NSECM"));
    assert_eq!(segment(Exchange::Mcx), Some("MCXFO"));
    assert_eq!(segment(Exchange::Cds), Some("NSECD"));
    assert_eq!(segment(Exchange::NseIndex), None);
    assert_eq!(history_segment(Exchange::NseIndex), Some("NSECM"));
    assert_eq!(history_segment(Exchange::BseIndex), Some("BSECM"));
    for (e, c) in [
        (Exchange::Nse, 1),
        (Exchange::NseIndex, 1),
        (Exchange::Nfo, 2),
        (Exchange::Cds, 3),
        (Exchange::Bse, 11),
        (Exchange::BseIndex, 11),
        (Exchange::Bfo, 12),
        (Exchange::Mcx, 51),
    ] {
        assert_eq!(segment_code(e), Some(c));
    }
    assert_eq!(segment_code(Exchange::Bcd), None);
    assert_eq!(oa_exchange("NSEFO"), "NFO");
    assert_eq!(oa_exchange("BSEFO"), "BFO");
    assert_eq!(oa_exchange("XYZ"), "XYZ");
    assert_eq!(exchange_for_code(51), Some("MCX"));
    assert_eq!(exchange_for_code(7), None);
}

#[test]
fn order_type_and_status_maps() {
    assert_eq!(order_type(PriceType::Sl), "STOPLIMIT");
    assert_eq!(order_type(PriceType::SlM), "STOPMARKET");
    assert_eq!(oa_order_type("StopLimit"), "SL");
    assert_eq!(oa_order_type("StopMarket"), "SL-M");
    assert_eq!(oa_order_type("Limit"), "LIMIT");
    assert_eq!(oa_status("Filled"), "complete");
    assert_eq!(oa_status("New"), "open");
    assert_eq!(oa_status("PartiallyFilled"), "open");
    assert_eq!(oa_status("Trigger Pending"), "trigger pending");
    assert_eq!(oa_status("Cancelled"), "cancelled");
    assert_eq!(oa_status("Rejected"), "rejected");
    assert_eq!(oa_status("PendingNew"), "pendingnew");
    assert!(is_token_error("Invalid Token"));
    assert!(is_token_error("Token expired"));
    assert!(!is_token_error("Order rejected"));
    assert_eq!(order_id(Some(&json!(1200002.0))), "1200002");
    assert_eq!(order_id(Some(&json!("1200003"))), "1200003");
    assert_eq!(order_id(Some(&json!(7))), "7");
}

fn resolved(symbols: &SymbolResolver, symbol: &str, ex: &str, pt: &str) -> ResolvedOrder {
    ResolvedOrder::resolve(
        &OrderRequest {
            symbol: symbol.into(),
            exchange: ex.into(),
            side: "BUY".into(),
            quantity: 50,
            price: 101.5,
            order_type: pt.into(),
            product: "NRML".into(),
            validity: "DAY".into(),
            trigger_price: Some(100.0),
            disclosed_quantity: None,
            amo: false,
        },
        symbols,
    )
    .unwrap()
}

fn as_set(o: &ResolvedOrder) -> Priced {
    Priced::as_set(o.pricetype, o.price)
}

#[test]
fn place_and_modify_payloads_are_typed() {
    let m = master();
    let o = resolved(&m, "NIFTY25APR2422500CE", "NFO", "SL");
    assert_eq!(o.validity, Validity::Day);
    assert_eq!(
        place_payload(&o, as_set(&o), "oa0123456789abcdef").unwrap(),
        json!({
            "exchangeSegment": "NSEFO",
            "exchangeInstrumentID": 43210,
            "productType": "NRML",
            "orderType": "STOPLIMIT",
            "orderSide": "BUY",
            "timeInForce": "DAY",
            "disclosedQuantity": 0,
            "orderQuantity": 50,
            "limitPrice": 101.5,
            "stopPrice": 100.0,
            "orderUniqueIdentifier": "oa0123456789abcdef",
        })
    );
    let mut idx = o.clone();
    idx.exchange = Exchange::NseIndex;
    assert!(place_payload(&idx, as_set(&idx), "oa").is_none());
    let md = ResolvedModify::resolve(
        "1200001",
        &ModifyOrderRequest {
            symbol: "SBIN".into(),
            exchange: "NSE".into(),
            action: "BUY".into(),
            product: "MIS".into(),
            pricetype: "LIMIT".into(),
            quantity: 5,
            price: 781.0,
            trigger_price: 0.0,
            disclosed_quantity: 0,
        },
        &m,
    )
    .unwrap();
    let p = modify_payload(&md, Priced::as_set(md.pricetype, md.price));
    assert_eq!(p["appOrderID"], 1200001);
    assert_eq!(p["modifiedOrderType"], "LIMIT");
    assert_eq!(p["modifiedProductType"], "MIS");
    assert_eq!(p["modifiedOrderQuantity"], 5);
    assert_eq!(p["modifiedLimitPrice"], 781.0);
    assert_eq!(p["modifiedTimeInForce"], "DAY");
    let market = Priced {
        order_type: "MARKET",
        limit: 0.0,
    };
    let x = exit_payload("NSECM", &json!("2885"), "MIS", -7, market, "oa1");
    assert_eq!(x["orderSide"], "BUY");
    assert_eq!(x["orderQuantity"], 7);
    assert_eq!(x["orderType"], "MARKET");
    assert_eq!(x["exchangeInstrumentID"], "2885");
}

#[test]
fn order_book_uses_openalgo_symbols_and_statuses() {
    let m = master();
    let o = orders(&books()["orders"]["result"], &m, &template());
    assert_eq!(o.len(), 6);
    assert_eq!(o[0].symbol, "RELIANCE");
    assert_eq!(o[0].exchange, "NSE");
    assert_eq!(o[0].status, "open");
    assert_eq!(o[0].order_type, "LIMIT");
    assert_eq!(o[0].order_id, "1200001");
    assert_eq!(o[0].pending_quantity, 10);
    assert_eq!(o[1].symbol, "NIFTY25APR2422500CE");
    assert_eq!(o[1].exchange, "NFO");
    assert_eq!(o[1].order_id, "1200002");
    assert_eq!(o[1].status, "complete");
    assert_eq!(o[1].average_price, 101.25);
    assert_eq!(o[1].filled_quantity, 50);
    assert_eq!(o[2].status, "trigger pending");
    assert_eq!(o[2].order_type, "SL");
    assert_eq!(o[2].trigger_price, 779.0);
    assert_eq!(o[3].order_type, "SL-M");
    assert_eq!(o[3].rejection_reason.as_deref(), Some("RMS:Margin Exceeds"));
    assert_eq!(o[3].exchange_order_id, None);
    assert_eq!(o[4].status, "open");
    assert_eq!(o[5].status, "cancelled");
    let pending: Vec<_> = o
        .iter()
        .filter(|x| {
            x.status
                .parse::<crate::brokers::common::mapping::OrderStatus>()
                .map(|s| s.is_pending())
                .unwrap_or(false)
        })
        .map(|x| x.order_id.as_str())
        .collect();
    assert_eq!(pending, ["1200001", "1200003", "1200005"]);
}

#[test]
fn trade_book() {
    let t = trades(&books()["trades"]["result"], &master(), &template());
    assert_eq!(t[0].symbol, "NIFTY25APR2422500CE");
    assert_eq!(t[0].trade_id, "T0001");
    assert_eq!(t[0].trade_value, 50.0 * 101.25);
    // Unknown token keeps the broker symbol; string prices are read.
    assert_eq!(t[1].symbol, "UNKNOWN-EQ");
    assert_eq!(t[1].average_price, 99.5);
}

#[test]
fn positions_pick_average_by_sign_and_accept_every_id_key() {
    let m = master();
    let p = positions(position_list(&books()["positions"]["result"]).unwrap(), &m);
    assert_eq!(p.len(), 3);
    assert_eq!((p[0].symbol.as_str(), p[0].quantity), ("RELIANCE", 10));
    assert_eq!(p[0].average_price, 2501.4);
    assert_eq!(p[0].pnl, 12.5);
    assert_eq!(p[1].symbol, "NIFTY25APR2422500CE");
    assert_eq!(p[1].quantity, -50);
    assert_eq!(p[1].average_price, 101.25);
    assert_eq!(p[2].quantity, 0);
    assert_eq!(p[2].average_price, 0.0);
    assert_eq!(p[2].realized_pnl, 10.0);
    let flat = positions(
        position_list(&books()["positions_flat"]["result"]).unwrap(),
        &m,
    );
    assert_eq!(flat[0].symbol, "SBIN");
    assert_eq!(flat[0].average_price, 781.0);
    assert_eq!(flat[1].symbol, "RELIANCE");
    assert_eq!(
        position_list(&json!({"positionList": []})).map(<[_]>::len),
        Some(0)
    );
    // BR-03: no list, or a row without its quantity, is not a flat book.
    assert!(position_list(&json!({})).is_none());
    assert!(position_list(&json!({"positionList": [{"TradingSymbol": "SBIN"}]})).is_none());
}

#[test]
fn holdings_by_isin() {
    let h = holdings(&books()["holdings"]["result"], &master()).unwrap();
    assert_eq!(h.len(), 2);
    let rel = h.iter().find(|x| x.symbol == "RELIANCE").unwrap();
    assert_eq!(rel.product, "CNC");
    assert_eq!(rel.quantity, 4);
    assert_eq!(rel.current_value, 4.0 * 2400.5);
    assert_eq!(rel.isin.as_deref(), Some("INE002A01018"));
    assert!(h.iter().any(|x| x.symbol == "INE000Z01011"));
    // BR-03: a reply without the holdings map is not an empty book.
    assert!(holdings(&json!({}), &master()).is_none());
    let empty = json!({"RMSHoldings": {"Holdings": {}}});
    assert!(holdings(&empty, &master()).unwrap().is_empty());
}

#[test]
fn funds_first_entry_or_named_header() {
    let r = &books()["balance"]["result"];
    let first = funds(r, &funds_header(None)).unwrap();
    assert_eq!(first.available_cash, 0.0);
    let all = funds(r, &funds_header(Some("ALL|ALL|ALL"))).unwrap();
    assert_eq!(all.available_cash, 85001.0);
    assert_eq!(all.collateral, 2500.46);
    assert_eq!(all.utilised_debits, 15000.1);
    assert_eq!(all.m2m_unrealized, -27.5);
    assert_eq!(all.m2m_realized, 0.0, "nan reads as 0");
    assert_eq!(funds(r, &funds_header(Some("NOPE"))).unwrap(), first);
    assert!(funds(&json!({"BalanceList": []}), &template()).is_none());
    // The template reads a list only; one entry alone is no balance.
    let one = json!({"BalanceList": r["BalanceList"][1].clone()});
    assert!(funds(&one, &funds_header(Some("ALL|ALL|ALL"))).is_none());
}

#[test]
fn rmoney_margin_mapping() {
    let leg = MarginLeg {
        key: QuoteKey::new("NFO", "NIFTY25APR2422500CE"),
        action: Action::Sell,
        quantity: 50,
        product: Product::Nrml,
        pricetype: PriceType::Limit,
        price: 100.0,
        trigger_price: 0.0,
    };
    assert_eq!(
        margin_leg(&leg, Exchange::Nfo, "43210").unwrap(),
        json!({"exchange": 2, "exchangeInstrumentId": 43210, "productType": "NRML",
               "orderType": "LIMIT", "orderSide": "SELL", "quantity": 50, "price": 100.0,
               "stopPrice": 0.0, "orderSessionType": 1})
    );
    assert!(margin_leg(&leg, Exchange::NseIndex, "x").is_none());
    let r = margin_result(&books()["margin_ok"]["result"]).unwrap();
    assert_eq!(r.total_margin_required, 150.75);
    assert!(margin_result(&json!({})).is_none());
}

#[test]
fn callback_session_parsing() {
    assert_eq!(
        parse_session(r#"{"accessToken":"a1"}"#)["accessToken"],
        "a1"
    );
    // Double encoded, like the web's second json.loads.
    assert_eq!(
        parse_session(r#""{\"token\":\"t1\",\"userID\":\"U\"}""#)["token"],
        "t1"
    );
    assert_eq!(parse_session("rawtoken"), json!("rawtoken"));
}

// ---------------------------------------------------------------------------
// Market data
// ---------------------------------------------------------------------------

#[test]
fn quote_and_depth_from_1502() {
    let list = list_quotes(&market()["quotes_1502"]);
    assert_eq!(list.len(), 1);
    assert_eq!(quote_key(&list[0]), "1_2885");
    let k = QuoteKey::new("NSE", "RELIANCE");
    let q = quote_from(&list[0], 0, &k);
    assert_eq!(q.ltp, 2500.25);
    assert_eq!(q.close, 2487.6);
    assert_eq!(q.bid, 2500.1);
    assert_eq!(q.ask, 2500.4);
    assert_eq!((q.bid_qty, q.ask_qty), (120, 95));
    assert_eq!(q.volume, 4500123);
    assert_eq!(q.change, 12.65);
    let d = depth_from(&list[0], 9, &k);
    assert_eq!(d.bids.len(), 5);
    assert_eq!(d.asks.len(), 5);
    assert_eq!(d.bids[1].price, 2500.05);
    assert_eq!(d.bids[0].orders, 3);
    assert_eq!(d.asks[1], DepthLevel::default());
    assert_eq!(d.ltq, 7);
    assert_eq!(d.oi, 9);
    assert_eq!((d.total_buy_qty, d.total_sell_qty), (150000, 160000));
    assert_eq!(d.prev_close, 2487.6);
}

#[test]
fn ohlc_rows_and_timestamps() {
    let raw = market()["ohlc_minute"]["result"]["dataReponse"]
        .as_str()
        .unwrap()
        .to_string();
    let c = parse_ohlc(&raw);
    assert_eq!(c.len(), 3, "short rows are skipped");
    let n = normalise_candles(c, "60");
    assert_eq!(n.len(), 2, "duplicates removed");
    // 09:15 IST written as UTC by XTS -> 03:45 UTC.
    assert_eq!(n[0].timestamp, 1704273300 - 19800);
    assert_eq!(n[1].close, 2495.5);
    let five = normalise_candles(parse_ohlc("1704273420|1|1|1|1|1"), "300");
    assert_eq!(five[0].timestamp % 300, 0);
    let d = normalise_candles(
        parse_ohlc(
            market()["ohlc_day"]["result"]["dataReponse"]
                .as_str()
                .unwrap(),
        ),
        "D",
    );
    assert!(d.iter().all(|c| c.timestamp % 86400 == 0));
    assert_eq!(d[0].timestamp, 1704240000);
    assert!(parse_ohlc("").is_empty());
    let (a, b) = ohlc_window(
        NaiveDate::from_ymd_opt(2026, 1, 2).unwrap(),
        NaiveDate::from_ymd_opt(2026, 1, 7).unwrap(),
    );
    assert_eq!(a, "Jan 02 2026 000000");
    assert_eq!(b, "Jan 07 2026 235959");
}

// ---------------------------------------------------------------------------
// Master contract
// ---------------------------------------------------------------------------

#[test]
fn master_cash_segments() {
    let nse = parse_segment(
        "NSECM",
        include_str!("../../../../tests/fixtures/brokers/fivepaisaxts/NSECM.txt"),
        &template(),
    );
    assert_eq!(nse.len(), 2, "only EQ series");
    assert_eq!(nse[0].symbol, "RELIANCE");
    assert_eq!(nse[0].brsymbol, "RELIANCE");
    assert_eq!(nse[0].exchange, "NSE");
    assert_eq!(nse[0].brexchange, "NSECM");
    assert_eq!(nse[0].token, "2885");
    assert_eq!(nse[0].instrument_type, "EQ");
    assert_eq!(nse[0].strike, 1.0);
    assert_eq!(nse[0].expiry, "");
    let bse = parse_segment(
        "BSECM",
        include_str!("../../../../tests/fixtures/brokers/fivepaisaxts/BSECM.txt"),
        &template(),
    );
    assert_eq!(bse.len(), 3);
    assert_eq!(bse[0].exchange, "BSE");
    assert_eq!(bse[1].exchange, "BSE_INDEX");
    assert_eq!(bse[1].symbol, "SENSEX");
    assert_eq!(bse[2].symbol, "BSEINFORMATIONTECHNOLOGY");
    assert_eq!(bse[2].name, "BSEINFORMATIONTECHNOLOGY");
    assert_eq!(bse_index_symbol(" bse   cg "), "BSECAPITALGOODS");
    assert_eq!(bse_index_symbol("S&P BSE-100"), "S&PBSE100");
}

#[test]
fn master_derivatives() {
    let fo = parse_segment(
        "NSEFO",
        include_str!("../../../../tests/fixtures/brokers/fivepaisaxts/NSEFO.txt"),
        &template(),
    );
    assert_eq!(fo.len(), 3);
    assert_eq!(fo[0].symbol, "BANKNIFTY24APR24FUT");
    assert_eq!(fo[0].instrument_type, "FUT");
    assert_eq!(fo[0].expiry, "24-APR-24");
    assert_eq!(fo[0].lot_size, 15);
    assert_eq!(fo[0].brsymbol, "BANKNIFTY24APRFUT");
    assert_eq!(fo[0].strike, 1.0);
    assert_eq!(fo[1].symbol, "NIFTY25APR2422500CE");
    assert_eq!(fo[1].instrument_type, "CE");
    assert_eq!(fo[1].strike, 22500.0);
    assert_eq!(fo[1].name, "NIFTY");
    assert_eq!(fo[2].symbol, "VEDL25APR24292.5PE");
    assert_eq!(fo[2].exchange, "NFO");
    let cd = parse_segment(
        "NSECD",
        include_str!("../../../../tests/fixtures/brokers/fivepaisaxts/NSECD.txt"),
        &template(),
    );
    assert_eq!(cd[0].symbol, "USDINR29MAY24FUT");
    assert_eq!(cd[1].symbol, "USDINR24MAY2483.25CE");
    assert_eq!(cd[1].tick_size, 0.0025);
    assert_eq!(cd[1].exchange, "CDS");
    let mcx = parse_segment(
        "MCXFO",
        include_str!("../../../../tests/fixtures/brokers/fivepaisaxts/MCXFO.txt"),
        &template(),
    );
    assert_eq!(mcx.len(), 1, "ContractExpiration == 1 rows are dropped");
    assert_eq!(mcx[0].symbol, "CRUDEOIL20MAY24FUT");
    assert_eq!(mcx[0].lot_size, 100);
    assert!(parse_segment("XYZ", "a|b", &template()).is_empty());
}

#[test]
fn master_index_lists() {
    let n = parse_index_list(1, &market()["indexlist_1"]["result"]);
    let syms: Vec<&str> = n.iter().map(|r| r.symbol.as_str()).collect();
    assert_eq!(
        syms,
        [
            "NIFTY",
            "BANKNIFTY",
            "INDIAVIX",
            "NIFTY100",
            "HANGSENGBEESNAV"
        ]
    );
    assert_eq!(n[0].token, "26000");
    assert_eq!(n[0].brsymbol, "NIFTY 50_26000");
    assert_eq!(n[0].exchange, "NSE_INDEX");
    assert_eq!(n[0].brexchange, "NSE_INDEX");
    assert_eq!(n[0].instrument_type, "INDEX");
    assert_eq!(n[0].lot_size, 1);
    let b = parse_index_list(11, &market()["indexlist_11"]["result"]);
    let syms: Vec<&str> = b.iter().map(|r| r.symbol.as_str()).collect();
    assert_eq!(syms, ["SENSEX", "BANKEX", "BSEINFORMATIONTECHNOLOGY"]);
    assert!(parse_index_list(1, &json!({})).is_empty());
    let m = master();
    assert_eq!(m.by_token("NSE_INDEX", "26000").unwrap().symbol, "NIFTY");
}

// ---------------------------------------------------------------------------
// Socket.IO codec
// ---------------------------------------------------------------------------

#[test]
fn engine_io_and_socket_io_packets() {
    let open = stream("open");
    match socketio::decode_eio(&open) {
        Some(EioPacket::Open(v)) => assert_eq!(v["pingInterval"], 25000),
        other => panic!("{:?}", other),
    }
    assert_eq!(socketio::decode_eio("2"), Some(EioPacket::Ping("")));
    assert_eq!(
        socketio::decode_eio("3probe"),
        Some(EioPacket::Pong("probe"))
    );
    assert_eq!(socketio::decode_eio("6"), Some(EioPacket::Noop));
    assert_eq!(socketio::decode_eio("x"), None);
    assert_eq!(socketio::decode_eio(""), None);
    assert_eq!(socketio::pong(""), "3");
    assert!(matches!(
        socketio::decode_sio("0{\"sid\":\"a\"}"),
        Some(SioPacket::Connect(_))
    ));
    match socketio::decode_sio(r#"4{"message":"Invalid token"}"#) {
        Some(SioPacket::ConnectError(v)) => {
            assert_eq!(socketio::error_message(&v), "Invalid token")
        }
        other => panic!("{:?}", other),
    }
    match socketio::decode_sio(r#"2["1501-json-full","{\"a\":1}"]"#) {
        Some(SioPacket::Event { name, args }) => {
            assert_eq!(name, "1501-json-full");
            assert_eq!(args[0], "{\"a\":1}");
        }
        other => panic!("{:?}", other),
    }
    // Namespace and ack id are skipped.
    assert!(matches!(
        socketio::decode_sio(r#"2/md,12["joined","x"]"#),
        Some(SioPacket::Event { .. })
    ));
    match socketio::decode_sio(r#"51-["xts-binary-packet",{"_placeholder":true,"num":0}]"#) {
        Some(SioPacket::BinaryEvent {
            attachments, name, ..
        }) => {
            assert_eq!(attachments, 1);
            assert_eq!(name, "xts-binary-packet");
        }
        other => panic!("{:?}", other),
    }
    assert_eq!(socketio::decode_sio("5x"), None);
    assert_eq!(socketio::decode_sio("2notjson"), None);
    assert_eq!(socketio::encode_event("e", &[json!("x")]), r#"42["e","x"]"#);
    let mut pkt = vec![4u8, 4, 0];
    pkt.extend([0u8; 20]);
    assert_eq!(socketio::strip_eio3_prefix(&pkt).len(), pkt.len() - 1);
    let raw = packet(4, 1501, 1, 2885, &[0u8; 8]);
    assert_eq!(socketio::strip_eio3_prefix(&raw), &raw[..]);
}

#[test]
fn token_only_travels_over_tls_or_loopback() {
    for cfg in [
        &crate::brokers::fivepaisaxts::CONFIG,
        &crate::brokers::jainamxts::CONFIG,
        &crate::brokers::compositedge::CONFIG,
        &crate::brokers::iifl::CONFIG,
        &crate::brokers::ibulls::CONFIG,
        &crate::brokers::wisdom::CONFIG,
        &crate::brokers::rmoney::CONFIG,
    ] {
        assert!(
            cfg.base_url.starts_with("https://"),
            "{} must be served over TLS",
            cfg.id
        );
        let sub = format!(
            "{}{}/instruments/subscription",
            cfg.base_url, cfg.subscription_path
        );
        assert!(token_transport_allowed(&sub), "{}", sub);
    }
    assert!(token_transport_allowed("http://127.0.0.1:9/x"));
    assert!(token_transport_allowed("http://localhost:9/x"));
    assert!(token_transport_allowed("http://[::1]:9/x"));
    assert!(!token_transport_allowed("http://xts.example.com/x"));
    assert!(!token_transport_allowed("http://10.0.0.5/x"));
    assert!(!token_transport_allowed("ws://127.0.0.1/x"));
    assert!(!token_transport_allowed("not a url"));
}

#[test]
fn socket_url_has_query_and_eio4() {
    let c = &crate::brokers::fivepaisaxts::CONFIG;
    assert_eq!(ws_base("https://h:3000"), "wss://h:3000");
    assert_eq!(ws_base("http://127.0.0.1:9"), "ws://127.0.0.1:9");
    let u = socket_url(c, "https://xtsmum.5paisa.com", "t+k", "U1");
    assert_eq!(
        u,
        "wss://xtsmum.5paisa.com/apimarketdata/socket.io/?token=t%2Bk&userID=U1&publishFormat=JSON&broadcastMode=FULL&EIO=4&transport=websocket"
    );
    let r = socket_url(&crate::brokers::rmoney::CONFIG, "https://h", "t", "U");
    assert!(r.contains("broadcastMode=Full"));
}

// ---------------------------------------------------------------------------
// Binary decoders (offsets from jainam `ws:580-1054`, rmoney `ws:739-844`)
// ---------------------------------------------------------------------------

fn packet(kind: u16, code: u16, seg: i16, id: i32, payload: &[u8]) -> Vec<u8> {
    let mut v = Vec::new();
    v.extend(kind.to_le_bytes());
    v.extend(code.to_le_bytes());
    v.extend(seg.to_le_bytes());
    v.extend(id.to_le_bytes());
    v.extend(1i16.to_le_bytes());
    v.extend(1i16.to_le_bytes());
    v.extend((payload.len() as u16).to_le_bytes());
    v.extend(payload);
    v
}

fn put_f64(p: &mut [u8], o: usize, v: f64) {
    p[o..o + 8].copy_from_slice(&v.to_le_bytes());
}

#[test]
fn binary_header() {
    let p = packet(260, 1502, 2, 43210, &[0u8; 4]);
    let h = binary::header(&p).unwrap();
    assert_eq!(h.packet_type, 260);
    assert!(h.compressed());
    assert_eq!(h.message_code, 1502);
    assert_eq!(h.segment, 2);
    assert_eq!(h.instrument_id, 43210);
    assert_eq!(h.uncompressed_size, 4);
    assert!(binary::header(&p[..15]).is_none());
    assert!(binary::decode_rmoney(&p).is_none(), "compressed is skipped");
    assert!(binary::decode_jainam(&p).is_none());
}

#[test]
fn rmoney_binary_touchline() {
    let mut pl = vec![0u8; 230];
    pl[0..2].copy_from_slice(&1501u16.to_le_bytes());
    put_f64(&mut pl, 48, 2500.25);
    put_f64(&mut pl, 156, 2490.0);
    put_f64(&mut pl, 164, 2510.5);
    put_f64(&mut pl, 172, 2485.0);
    put_f64(&mut pl, 180, 2487.6);
    pl[188..196].copy_from_slice(&4_500_123u64.to_le_bytes());
    let v = binary::decode_rmoney(&packet(4, 1501, 1, 2885, &pl)).unwrap();
    assert_eq!(v["LastTradedPrice"], 2500.25);
    assert_eq!(v["Open"], 2490.0);
    assert_eq!(v["Close"], 2487.6);
    assert_eq!(v["TotalTradedQuantity"], 4_500_123);
    assert_eq!(v["MessageCode"], 1501);
    assert_eq!(v["ExchangeInstrumentID"], 2885);
    // 1512: LTP right after the message code.
    let mut lp = vec![0u8; 40];
    put_f64(&mut lp, 2, 781.35);
    let v = binary::decode_rmoney(&packet(4, 1512, 1, 3045, &lp)).unwrap();
    assert_eq!(v["LastTradedPrice"], 781.35);
    // Nothing plausible -> nothing.
    assert!(binary::decode_rmoney(&packet(4, 1512, 1, 3045, &[0u8; 40])).is_none());
    assert!(binary::decode_rmoney(&packet(4, 1700, 1, 3045, &lp)).is_none());
}

#[test]
fn jainam_binary_ltp_touchline_and_depth() {
    let mut lp = vec![0u8; 40];
    put_f64(&mut lp, 10, 781.35);
    let v = binary::decode_jainam(&packet(4, 1512, 1, 3045, &lp)).unwrap();
    assert_eq!(v["LastTradedPrice"], 781.35);

    let mut tl = vec![0u8; 200];
    for (o, x) in [(156, 2490.0), (164, 2510.5), (172, 2485.0), (180, 2487.6)] {
        put_f64(&mut tl, o, x);
    }
    put_f64(&mut tl, 48, 2500.25);
    put_f64(&mut tl, 10, 9.0); // outside the OHLC window, skipped
    let v = binary::decode_jainam(&packet(4, 1501, 1, 2885, &tl)).unwrap();
    assert_eq!(v["LastTradedPrice"], 2500.25);
    assert_eq!(v["High"], 2510.5);

    // 1502: LTP at 166, bids at 52 + i*22, asks scanned after 162.
    let mut dp = vec![0u8; 260];
    put_f64(&mut dp, 166, 2500.25);
    for i in 0..5 {
        let o = 52 + i * 22;
        put_f64(&mut dp, o, 2500.0 - i as f64 * 0.05);
        dp[o + 8..o + 12].copy_from_slice(&(100u32 + i as u32).to_le_bytes());
        dp[o + 14..o + 16].copy_from_slice(&(2u16).to_le_bytes());
    }
    let v = binary::decode_jainam(&packet(4, 1502, 1, 2885, &dp)).unwrap();
    assert_eq!(v["LastTradedPrice"], 2500.25);
    let bids = v["Bids"].as_array().unwrap();
    assert!(bids.len() >= 2);
    let prices: Vec<f64> = bids.iter().map(|b| b["Price"].as_f64().unwrap()).collect();
    assert!(
        prices.windows(2).all(|w| w[0] >= w[1]),
        "bids sorted descending"
    );
    assert!(v["Asks"].as_array().is_some());
    // No invented levels: an empty book stays empty.
    let mut lonely = vec![0u8; 260];
    put_f64(&mut lonely, 166, 2500.25);
    let v = binary::decode_jainam(&packet(4, 1502, 1, 2885, &lonely)).unwrap();
    for side in ["Bids", "Asks"] {
        for l in v[side].as_array().unwrap() {
            assert_ne!(l["Price"], json!(2497.75));
            assert_ne!(l["Price"], json!(2502.75));
        }
    }
    assert!(binary::decode_jainam(&packet(4, 1510, 1, 2885, &lp)).is_none());
}

#[test]
fn text_1105() {
    let v = binary::parse_1105("t:1_2885,110:2501.5,111:3,112:4500200,999:x,117:2487.6").unwrap();
    assert_eq!(v["ExchangeSegment"], 1);
    assert_eq!(v["ExchangeInstrumentID"], 2885);
    assert_eq!(v["LastTradedPrice"], 2501.5);
    assert_eq!(v["Close"], 2487.6);
    assert!(v.get("MessageCode").is_none());
    assert!(binary::parse_1105("x:1_2").is_none());
    assert!(binary::parse_1105("t:12").is_none());
}

// ---------------------------------------------------------------------------
// Feed decoding
// ---------------------------------------------------------------------------

fn feed(cfg: &'static XtsConfig) -> XtsFeed {
    let mut f = XtsFeed::new(
        cfg,
        reqwest::Client::new(),
        "https://example.invalid".into(),
        None,
        FeedSource::stored("t", "U"),
    );
    f.insert(sub("SBIN", "NSE", "3045", FeedMode::Ltp));
    f.insert(sub("RELIANCE", "NSE", "2885", FeedMode::Depth));
    f.insert(sub("NIFTY25APR2422500CE", "NFO", "43210", FeedMode::Quote));
    f.insert(sub("NIFTY", "NSE_INDEX", "26000", FeedMode::Ltp));
    f
}

/// IST wall clock -> epoch seconds.
fn ist(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> i64 {
    use chrono::TimeZone;
    chrono_tz::Asia::Kolkata
        .with_ymd_and_hms(y, mo, d, h, mi, 0)
        .single()
        .unwrap()
        .timestamp()
}

/// Web test/test_fivepaisaxts_health_check.py (#2155): silence only counts
/// while a subscribed segment's session is open. 2026-09-30 is a
/// Wednesday, 2026-10-03 a Saturday; segment 2 is NSE F&O, 51 MCX.
#[test]
fn stall_reference_counts_silence_only_in_an_open_session() {
    let wed = |h, m| ist(2026, 9, 30, h, m);
    let sat = |h, m| ist(2026, 10, 3, h, m);
    let (nfo, mcx) = (2_i64, 51_i64);
    // test_no_reference_without_subscriptions
    assert_eq!(stall_reference(wed(11, 0), None, std::iter::empty()), None);
    // test_no_reference_on_weekend
    assert_eq!(stall_reference(sat(11, 0), None, [nfo]), None);
    // test_no_reference_outside_equity_session (15:30 is already closed)
    assert_eq!(stall_reference(wed(8, 0), None, [nfo]), None);
    assert_eq!(stall_reference(wed(16, 0), None, [nfo]), None);
    assert_eq!(stall_reference(wed(15, 30), None, [nfo]), None);
    // test_mcx_session_runs_late (5 is the web's own MCX code)
    assert!(stall_reference(wed(20, 0), None, [mcx]).is_some());
    assert!(stall_reference(wed(20, 0), None, [5]).is_some());
    assert_eq!(stall_reference(wed(23, 45), None, [mcx]), None);
    // test_stale_pre_open_message_does_not_count_against_the_open
    assert_eq!(
        stall_reference(wed(9, 20), Some(wed(8, 0)), [nfo]),
        Some(wed(9, 15))
    );
    // test_recent_message_is_the_reference
    assert_eq!(
        stall_reference(wed(11, 1), Some(wed(11, 0)), [nfo]),
        Some(wed(11, 0))
    );
    // The earliest live session wins: MCX opened at 09:00.
    assert_eq!(
        stall_reference(wed(9, 20), None, [nfo, mcx]),
        Some(wed(9, 0))
    );
}

/// Web #2155: the watchdog is fivepaisaxts's alone; every market-data event
/// (even one for an instrument not in the book) and a connect reset the
/// silence, other events do not.
#[test]
fn data_stall_watchdog_is_fivepaisaxts_only() {
    use crate::brokers::common::streaming::BrokerFeed;
    let now = ist(2026, 9, 30, 11, 5);
    let mut f = feed(&crate::brokers::fivepaisaxts::CONFIG);
    f.set_last_data(Some(now - DATA_STALL_SECS - 1));
    assert!(f.stalled_at(now));
    f.set_last_data(Some(now - DATA_STALL_SECS));
    assert!(!f.stalled_at(now));
    // Out of session nothing is stale.
    f.set_last_data(Some(ist(2026, 9, 30, 10, 0)));
    assert!(!f.stalled_at(ist(2026, 9, 30, 16, 0)));

    let mut other = feed(&crate::brokers::compositedge::CONFIG);
    other.set_last_data(Some(now - 3600));
    assert!(!other.stalled_at(now));

    for (frame, stamps) in [
        (stream("ltp_1512"), true),
        (
            r#"42["1501-json-partial","{\"ExchangeSegment\":1,\"ExchangeInstrumentID\":999999}"]"#
                .to_string(),
            true,
        ),
        (stream("joined"), false),
        (stream("ping"), false),
    ] {
        f.set_last_data(None);
        f.parse(&Message::Text(frame.clone()));
        assert_eq!(f.last_data().is_some(), stamps, "{}", frame);
    }
    f.set_last_data(None);
    f.on_connected();
    assert!(f.last_data().is_some());
}

fn ticks(ev: &[FeedEvent]) -> Vec<&crate::brokers::common::streaming::NormalizedTick> {
    ev.iter()
        .filter_map(|e| match e {
            FeedEvent::Tick(t) => Some(t),
            _ => None,
        })
        .collect()
}

#[test]
fn feed_decodes_json_events() {
    use crate::brokers::common::streaming::BrokerFeed;
    let mut f = feed(&crate::brokers::fivepaisaxts::CONFIG);
    let ev = f.parse(&Message::Text(stream("ltp_1512")));
    let t = ticks(&ev);
    assert_eq!(t.len(), 1);
    assert_eq!((t[0].symbol.as_str(), t[0].mode), ("SBIN", 1));
    assert_eq!(t[0].ltp, 781.35);
    assert_eq!(t[0].last_quantity, 5);
    assert_eq!(t[0].last_trade_time_ms, xts_time_ms(1388056311));

    let ev = f.parse(&Message::Text(stream("quote_1501")));
    let t = ticks(&ev);
    assert_eq!(t[0].mode, 2);
    assert_eq!(t[0].open, 2490.0);
    assert_eq!(t[0].volume, 4500123);
    assert_eq!(t[0].average_price, 2495.8);
    assert_eq!(t[0].change, 12.65);

    let ev = f.parse(&Message::Text(stream("quote_1501_root")));
    let t = ticks(&ev);
    assert_eq!(t[0].symbol, "NIFTY25APR2422500CE");
    assert_eq!(t[0].close, 100.0);
    assert_eq!(t[0].total_sell_quantity, 6000);

    let ev = f.parse(&Message::Text(stream("depth_1502")));
    assert_eq!(ev.len(), 2);
    assert_eq!(ticks(&ev)[0].mode, 3);
    match &ev[1] {
        FeedEvent::Depth(d) => {
            assert_eq!(d.symbol, "RELIANCE");
            // The levels XTS sent, never padded (the web pads to five).
            assert_eq!((d.buy.len(), d.sell.len()), (2, 1));
            assert_eq!(d.buy[0].price, 2500.1);
            assert_eq!(d.buy[0].quantity, 120);
            assert_eq!(d.sell[0].orders, 4);
            assert_eq!(d.total_sell_quantity, 160000);
        }
        other => panic!("{:?}", other),
    }

    let ev = f.parse(&Message::Text(stream("index_1512")));
    assert_eq!(ticks(&ev)[0].exchange, "NSE_INDEX");

    let ev = f.parse(&Message::Text(stream("text_1105")));
    let t = ticks(&ev);
    assert_eq!((t[0].symbol.as_str(), t[0].mode), ("RELIANCE", 2));
    assert_eq!(t[0].ltp, 2501.5);
    assert_eq!(t[0].total_buy_quantity, 150500);

    assert!(f.parse(&Message::Text(stream("unsubscribed"))).is_empty());
    assert!(f.parse(&Message::Text(stream("joined"))).is_empty());
    // An Engine.IO ping is answered with a pong through the manager.
    assert_eq!(
        f.parse(&Message::Text("2".into())),
        vec![
            FeedEvent::Reply(Message::Text("3".into())),
            FeedEvent::Heartbeat
        ]
    );
    assert_eq!(
        f.parse(&Message::Text(stream("connect_ack"))),
        vec![FeedEvent::AuthOk]
    );
    assert_eq!(
        f.parse(&Message::Ping(Vec::new())),
        vec![FeedEvent::Heartbeat]
    );
    // Snapshots from the subscribe answer have the full-event shape.
    let snap = market()["subscription_ok"]["result"]["listQuotes"][0].clone();
    let ev = f.parse(&Message::Text(socketio::encode_event(
        "1512-json-full",
        &[snap],
    )));
    assert_eq!(ticks(&ev)[0].ltp, 2500.25);
}

#[test]
fn feed_decodes_binary_for_members_with_a_decoder() {
    use crate::brokers::common::streaming::BrokerFeed;
    let mut lp = vec![0u8; 40];
    put_f64(&mut lp, 2, 781.35);
    let pkt = packet(4, 1512, 1, 3045, &lp);
    let mut r = feed(&crate::brokers::rmoney::CONFIG);
    // An attachment is decoded only after its placeholder event.
    assert!(r.parse(&Message::Binary(pkt.clone())).is_empty());
    assert!(r.parse(&Message::Text(stream("binary_event"))).is_empty());
    let ev = r.parse(&Message::Binary(pkt.clone()));
    assert_eq!(ticks(&ev)[0].ltp, 781.35);
    let mut f = feed(&crate::brokers::fivepaisaxts::CONFIG);
    f.parse(&Message::Text(stream("binary_event")));
    assert!(f.parse(&Message::Binary(pkt)).is_empty());
}

#[test]
fn subscribe_frames_group_by_message_code_and_unsubscribe_forgets() {
    use crate::brokers::common::streaming::BrokerFeed;
    let mut f = XtsFeed::new(
        &crate::brokers::fivepaisaxts::CONFIG,
        reqwest::Client::new(),
        "https://example.invalid".into(),
        None,
        FeedSource::default(),
    );
    let subs = [
        sub("SBIN", "NSE", "3045", FeedMode::Ltp),
        sub("RELIANCE", "NSE", "2885", FeedMode::Ltp),
        sub("NIFTY", "NSE_INDEX", "26000", FeedMode::Depth),
        sub("X", "NCDEX", "1", FeedMode::Ltp),
    ];
    // Subscriptions are REST calls, never socket frames.
    let cmds: Vec<Command> = f.commands(&subs, true);
    assert_eq!(cmds.len(), 2);
    assert!(f.subscribe_frames(&subs).is_empty());
    assert!(cmds.iter().all(|c| c.subscribe));
    assert_eq!(cmds[0].code, 1512);
    assert_eq!(
        cmds[0].instruments,
        vec![
            json!({"exchangeSegment": 1, "exchangeInstrumentID": 3045}),
            json!({"exchangeSegment": 1, "exchangeInstrumentID": 2885})
        ]
    );
    assert_eq!(cmds[1].code, 1502);
    let ev = f.parse(&Message::Text(stream("ltp_1512")));
    assert_eq!(ticks(&ev).len(), 1);
    let un = f.commands(&subs[..1], false);
    assert!(!un[0].subscribe);
    assert!(f.unsubscribe_frames(&subs[..1]).is_empty());
    assert!(f.parse(&Message::Text(stream("ltp_1512"))).is_empty());
}

#[test]
fn normalise_ignores_unknown_codes_and_converts_xts_time() {
    let s = sub("SBIN", "NSE", "3045", FeedMode::Ltp);
    assert!(normalise_message(&json!({"MessageCode": 1510, "OpenInterest": 5}), &s).is_empty());
    assert_eq!(xts_time_ms(0), 0);
    // 1388056311 s after 1980-01-01 IST = 2023-12-26 11:11:51 IST.
    assert_eq!(xts_time_ms(1_388_056_311), 1_703_569_311_000);
}

#[tokio::test]
async fn feed_speaks_engine_io() {
    use crate::brokers::common::streaming::BrokerFeed;
    let mut f = feed(&crate::brokers::fivepaisaxts::CONFIG);
    assert!(f.awaits_auth_ack());
    assert!(f.is_auth_failure(Some(400)));
    f.on_connected();
    // The server's open gets the Socket.IO connect, written by the manager.
    assert_eq!(
        f.parse(&Message::Text(stream("open"))),
        vec![FeedEvent::Reply(Message::Text("40".into()))]
    );
    assert_eq!(
        f.parse(&Message::Text(stream("connect_ack"))),
        vec![FeedEvent::AuthOk]
    );
    assert_eq!(
        f.parse(&Message::Text(stream("ping"))),
        vec![
            FeedEvent::Reply(Message::Text("3".into())),
            FeedEvent::Heartbeat
        ]
    );
    assert!(matches!(
        f.parse(&Message::Text(stream("connect_error")))[0],
        FeedEvent::AuthFailed(_)
    ));
    // With a stored feed token, prepare builds the socket address.
    f.prepare().await.unwrap();
    assert!(f
        .ws_request()
        .unwrap()
        .uri()
        .query()
        .unwrap()
        .contains("token=t&userID=U"));
    // Without a token (no market keys, nothing stored) the session is
    // refused before any connect.
    let mut none = XtsFeed::new(
        &crate::brokers::fivepaisaxts::CONFIG,
        reqwest::Client::new(),
        "https://example.invalid".into(),
        None,
        FeedSource::default(),
    );
    assert!(matches!(
        none.prepare().await,
        Err(crate::brokers::common::streaming::PrepareError::AuthFailed(
            _
        ))
    ));
    // Subscribing starts one owned REST worker; it is dropped with the feed.
    f.subscribe_frames(&[sub("SBIN", "NSE", "3045", FeedMode::Ltp)]);
    drop(f);
}

// ---------------------------------------------------------------------------
// Subscription batching (web test_rmoney_adapter_batch_subscriptions.py)
// ---------------------------------------------------------------------------

mod subscription_batches {
    use super::super::streaming::{
        is_already_subscribed, run_command, Command, SubscriptionTarget, SUBSCRIBE_BATCH,
    };
    use super::super::XtsConfig;
    use axum::routing::post;
    use axum::{Json, Router};
    use parking_lot::Mutex;
    use serde_json::{json, Value};
    use std::sync::Arc;
    use std::time::Duration;

    /// A subscription endpoint that records each request's instrument ids
    /// and refuses the calls whose 1-based index is in `duplicate_calls`
    /// with XTS's "Instrument Already Subscribed" (HTTP 400, plain text).
    async fn endpoint(duplicate_calls: &'static [usize]) -> (String, Arc<Mutex<Vec<Vec<i64>>>>) {
        let seen: Arc<Mutex<Vec<Vec<i64>>>> = Arc::default();
        let s2 = seen.clone();
        let app = Router::new().route(
            "/sub",
            post(move |Json(b): Json<Value>| {
                let seen = s2.clone();
                async move {
                    let ids: Vec<i64> = b["instruments"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|i| i["exchangeInstrumentID"].as_i64().unwrap())
                        .collect();
                    let n = {
                        let mut g = seen.lock();
                        g.push(ids.clone());
                        g.len()
                    };
                    if duplicate_calls.contains(&n) {
                        return (
                            axum::http::StatusCode::BAD_REQUEST,
                            "Instrument Already Subscribed !".to_string(),
                        );
                    }
                    let quotes: Vec<Value> = ids
                        .iter()
                        .map(|i| json!(format!("{{\"ExchangeInstrumentID\":{i}}}")))
                        .collect();
                    (
                        axum::http::StatusCode::OK,
                        json!({"type": "success", "result": {"listQuotes": quotes}}).to_string(),
                    )
                }
            }),
        );
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/sub", l.local_addr().unwrap());
        tokio::spawn(async move {
            let _ = axum::serve(l, app).await;
        });
        (url, seen)
    }

    fn cmd(n: i64) -> Command {
        Command {
            subscribe: true,
            code: 1501,
            instruments: (0..n)
                .map(|i| json!({"exchangeSegment": 1, "exchangeInstrumentID": i}))
                .collect(),
            waited: None,
            then_release: None,
        }
    }

    async fn run(duplicates: &'static [usize], c: Command) -> (Vec<Vec<i64>>, usize, usize) {
        run_as(&crate::brokers::rmoney::CONFIG, duplicates, c).await
    }

    async fn run_as(
        cfg: &XtsConfig,
        duplicates: &'static [usize],
        c: Command,
    ) -> (Vec<Vec<i64>>, usize, usize) {
        let (url, seen) = endpoint(duplicates).await;
        let http = crate::brokers::common::http::client();
        let t = SubscriptionTarget {
            broker: cfg.id,
            http: &http,
            url: &url,
            token: "tok",
            gap: Duration::ZERO,
            split: cfg.hooks.split_refused_batch,
        };
        let (tx, mut rx) = tokio::sync::mpsc::channel(512);
        let mut first = true;
        let calls = run_command(&t, &c, &tx, &mut first).await.calls;
        let mut snaps = 0;
        while rx.try_recv().is_ok() {
            snaps += 1;
        }
        let seen = seen.lock().clone();
        (seen, calls, snaps)
    }

    #[tokio::test]
    async fn one_request_carries_a_whole_batch() {
        let (seen, calls, snaps) = run(&[], cmd(2)).await;
        assert_eq!(seen, vec![vec![0, 1]]);
        assert_eq!((calls, snaps), (1, 2));
    }

    #[tokio::test]
    async fn each_request_is_capped_at_fifty_instruments() {
        assert_eq!(SUBSCRIBE_BATCH, 50);
        let (seen, _, snaps) = run(&[], cmd(51)).await;
        assert_eq!(seen.iter().map(Vec::len).collect::<Vec<_>>(), [50, 1]);
        assert_eq!(snaps, 51);
    }

    #[tokio::test]
    async fn duplicate_batch_retries_individually() {
        // Call 1 (the batch) and call 2 (instrument 0) are duplicates;
        // instrument 1 still starts.
        let (seen, calls, snaps) = run(&[1, 2], cmd(2)).await;
        assert_eq!(seen, vec![vec![0, 1], vec![0], vec![1]]);
        assert_eq!((calls, snaps), (3, 1));
    }

    /// Web test_reconnect_subscriptions_batch_all_saved_symbols_by_mode and
    /// test_websocket_client_caps_each_request_at_fifty_instruments: every
    /// saved rmoney subscription is sent again in one request group per
    /// mode, 50 instruments per request.
    #[tokio::test]
    async fn rmoney_resubscribes_everything_in_mode_batches_of_fifty() {
        use super::super::streaming::{FeedSource, XtsFeed};
        use crate::brokers::common::streaming::FeedMode;
        let f = XtsFeed::new(
            &crate::brokers::rmoney::CONFIG,
            crate::brokers::common::http::client(),
            "https://example.invalid".into(),
            None,
            FeedSource::default(),
        );
        let mut subs: Vec<_> = (0..120)
            .map(|i| super::sub("S", "NSE", &i.to_string(), FeedMode::Ltp))
            .collect();
        subs.extend((1000..1055).map(|i| super::sub("S", "NSE", &i.to_string(), FeedMode::Depth)));
        let cmds = f.commands(&subs, true);
        assert_eq!(
            cmds.iter()
                .map(|c| (c.code, c.instruments.len()))
                .collect::<Vec<_>>(),
            vec![
                (crate::brokers::rmoney::CONFIG.mode_code(1), 120),
                (crate::brokers::rmoney::CONFIG.mode_code(3), 55)
            ]
        );
        let mut sizes = Vec::new();
        for c in cmds {
            let (seen, _, snaps) = run(&[], c).await;
            sizes.push(seen.iter().map(Vec::len).collect::<Vec<_>>());
            assert_eq!(snaps, seen.iter().map(Vec::len).sum::<usize>());
        }
        assert_eq!(sizes, vec![vec![50, 50, 20], vec![50, 5]]);
    }

    /// Only rmoney (web #2176), wisdom (web #2469) and 5paisa XTS (web
    /// #2504) split a refused batch; the other members keep their web
    /// behaviour: the refusal is non-fatal and nothing is retried.
    #[tokio::test]
    async fn other_members_do_not_split_a_refused_batch() {
        use crate::brokers::families::xts::SplitRefused;
        assert_eq!(
            crate::brokers::rmoney::CONFIG.hooks.split_refused_batch,
            SplitRefused::AlreadySubscribed
        );
        for cfg in [
            &crate::brokers::wisdom::CONFIG,
            &crate::brokers::fivepaisaxts::CONFIG,
        ] {
            assert_eq!(
                cfg.hooks.split_refused_batch,
                SplitRefused::Any,
                "{}",
                cfg.id
            );
        }
        for cfg in [
            &crate::brokers::compositedge::CONFIG,
            &crate::brokers::jainamxts::CONFIG,
            &crate::brokers::ibulls::CONFIG,
            &crate::brokers::iifl::CONFIG,
        ] {
            assert_eq!(
                cfg.hooks.split_refused_batch,
                SplitRefused::Never,
                "{}",
                cfg.id
            );
            let (seen, calls, snaps) = run_as(cfg, &[1], cmd(2)).await;
            assert_eq!(seen, vec![vec![0, 1]], "{}", cfg.id);
            assert_eq!((calls, snaps), (1, 0), "{}", cfg.id);
            // Their normal batches are unchanged.
            let (seen, calls, snaps) = run_as(cfg, &[], cmd(51)).await;
            assert_eq!(seen.iter().map(Vec::len).collect::<Vec<_>>(), [50, 1]);
            assert_eq!((calls, snaps), (2, 51), "{}", cfg.id);
        }
    }

    /// Web test/test_wisdom_streaming.py::test_book_is_sent_in_capped_batches_per_mode
    /// (web #2469): the book Wisdom subscribes on a connection goes in one
    /// request group per mode, at most 50 instruments a request.
    #[tokio::test]
    async fn wisdom_sends_its_book_in_mode_batches_of_fifty() {
        use super::super::streaming::{FeedSource, XtsFeed};
        use crate::brokers::common::streaming::FeedMode;
        let cfg = &crate::brokers::wisdom::CONFIG;
        let f = XtsFeed::new(
            cfg,
            crate::brokers::common::http::client(),
            "https://example.invalid".into(),
            None,
            FeedSource::default(),
        );
        let mut subs: Vec<_> = (0..120)
            .map(|i| super::sub("S", "NSE", &i.to_string(), FeedMode::Ltp))
            .collect();
        subs.extend((1000..1055).map(|i| super::sub("S", "NSE", &i.to_string(), FeedMode::Depth)));
        let cmds = f.commands(&subs, true);
        assert_eq!(
            cmds.iter().map(|c| c.code).collect::<Vec<_>>(),
            [1512, 1502]
        );
        let mut sizes = Vec::new();
        for c in cmds {
            let (seen, _, _) = run_as(cfg, &[], c).await;
            sizes.push(seen.iter().map(Vec::len).collect::<Vec<_>>());
        }
        assert_eq!(sizes, vec![vec![50, 50, 20], vec![50, 5]]);
    }

    /// Web test_refused_batch_is_retried_one_instrument_at_a_time (web
    /// #2469): a Wisdom batch refused as already subscribed is sent again
    /// one instrument at a time, and the single refusal is non-fatal.
    #[tokio::test]
    async fn wisdom_splits_a_batch_refused_as_already_subscribed() {
        let (seen, calls, snaps) = run_as(&crate::brokers::wisdom::CONFIG, &[1, 3], cmd(3)).await;
        assert_eq!(seen, vec![vec![0, 1, 2], vec![0], vec![1], vec![2]]);
        assert_eq!((calls, snaps), (4, 2));
    }

    /// Web #2469 `subscribe_batch`: a Wisdom batch the broker refuses for
    /// any reason is sent again one instrument at a time, so one contract it
    /// no longer takes (after a reconnect) costs the others nothing; RMoney
    /// splits only an already-subscribed refusal (web #2176), the template
    /// members none.
    #[tokio::test]
    async fn wisdom_splits_a_refused_batch_and_keeps_the_others() {
        const REFUSED: &str = "{\"type\":\"error\",\"description\":\"Instrument not allowed\"}";
        for (cfg, calls) in [
            (&crate::brokers::wisdom::CONFIG, 4),
            (&crate::brokers::rmoney::CONFIG, 1),
            (&crate::brokers::ibulls::CONFIG, 1),
        ] {
            let (url, seen) = scripted(vec![(1, 400, REFUSED), (3, 400, REFUSED)]).await;
            let http = crate::brokers::common::http::client();
            let t = SubscriptionTarget {
                broker: cfg.id,
                http: &http,
                url: &url,
                token: "tok",
                gap: Duration::ZERO,
                split: cfg.hooks.split_refused_batch,
            };
            let (tx, _rx) = tokio::sync::mpsc::channel(512);
            let report = run_command(&t, &cmd(3), &tx, &mut true).await;
            assert_eq!(report.calls, calls, "{}", cfg.id);
            let refused: Vec<i64> = report
                .refused
                .iter()
                .map(|(i, _)| i["exchangeInstrumentID"].as_i64().unwrap())
                .collect();
            if calls == 4 {
                assert_eq!(
                    seen.lock().clone(),
                    vec![vec![0, 1, 2], vec![0], vec![1], vec![2]]
                );
                assert_eq!(refused, [1], "only the refused instrument is lost");
            } else {
                assert_eq!(refused, [0, 1, 2], "{}", cfg.id);
            }
        }
    }

    #[tokio::test]
    async fn a_single_duplicate_is_not_retried() {
        let (seen, calls, _) = run(&[1], cmd(1)).await;
        assert_eq!(seen.len(), 1);
        assert_eq!(calls, 1);
    }

    /// A subscription endpoint answering each call (1-based) with the
    /// scripted status and body, success otherwise.
    async fn scripted(
        script: Vec<(usize, u16, &'static str)>,
    ) -> (String, Arc<Mutex<Vec<Vec<i64>>>>) {
        let seen: Arc<Mutex<Vec<Vec<i64>>>> = Arc::default();
        let s2 = seen.clone();
        let script = Arc::new(script);
        let app = Router::new().route(
            "/sub",
            post(move |Json(b): Json<Value>| {
                let (seen, script) = (s2.clone(), script.clone());
                async move {
                    let ids: Vec<i64> = b["instruments"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|i| i["exchangeInstrumentID"].as_i64().unwrap())
                        .collect();
                    let n = {
                        let mut g = seen.lock();
                        g.push(ids);
                        g.len()
                    };
                    match script.iter().find(|(k, _, _)| *k == n) {
                        Some((_, status, body)) => (
                            axum::http::StatusCode::from_u16(*status).unwrap(),
                            body.to_string(),
                        ),
                        None => (
                            axum::http::StatusCode::OK,
                            json!({"type": "success", "result": {"listQuotes": []}}).to_string(),
                        ),
                    }
                }
            }),
        );
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/sub", l.local_addr().unwrap());
        tokio::spawn(async move {
            let _ = axum::serve(l, app).await;
        });
        (url, seen)
    }

    /// Run the worker loop of `cfg` against `url` until `until` holds (or
    /// the bound passes), then stop it as the feed does (drop the queue).
    async fn worker(
        cfg: &'static XtsConfig,
        url: String,
        cmds: Vec<super::super::streaming::Command>,
        retry_base: Duration,
        settle: Duration,
    ) -> bool {
        use std::sync::atomic::{AtomicBool, Ordering};
        let http = crate::brokers::common::http::client();
        let reconnect = Arc::new(AtomicBool::new(false));
        let (tx, rx) = tokio::sync::mpsc::channel(16);
        let (snap_tx, _snap_rx) = tokio::sync::mpsc::channel(512);
        for c in cmds {
            tx.send(c).await.unwrap();
        }
        let flag = reconnect.clone();
        let task = tokio::spawn(async move {
            let t = super::super::streaming::SubscriptionTarget {
                broker: cfg.id,
                http: &http,
                url: &url,
                token: "tok",
                gap: Duration::ZERO,
                split: cfg.hooks.split_refused_batch,
            };
            super::super::streaming::worker::run_commands(&t, rx, &snap_tx, &flag, retry_base)
                .await;
        });
        tokio::time::sleep(settle).await;
        drop(tx);
        task.abort();
        let _ = task.await;
        reconnect.load(Ordering::SeqCst)
    }

    /// BF-03: a batch whose call failed with a server error is sent again
    /// (only that batch) and then starts, for rmoney (the web's retry) and
    /// the other XTS members alike; a refused token asks for a reconnect,
    /// never a split. A validation refusal (400) is not retried by rmoney
    /// or a template member (iifl); 5paisa XTS sends that batch again one
    /// instrument at a time (web #2504, `SplitRefused::Any`).
    #[tokio::test]
    async fn a_failed_batch_is_sent_again() {
        let one_call: &[Vec<i64>] = &[vec![0, 1]];
        let one_at_a_time: &[Vec<i64>] = &[vec![0, 1], vec![0], vec![1]];
        for (cfg, after_a_400) in [
            (&crate::brokers::rmoney::CONFIG, one_call),
            (&crate::brokers::iifl::CONFIG, one_call),
            (&crate::brokers::fivepaisaxts::CONFIG, one_at_a_time),
        ] {
            let (url, seen) = scripted(vec![(2, 500, "{\"type\":\"error\"}")]).await;
            worker(
                cfg,
                url,
                vec![cmd(51)],
                Duration::from_millis(20),
                Duration::from_millis(600),
            )
            .await;
            let seen = seen.lock().clone();
            assert_eq!(
                seen.iter().map(Vec::len).collect::<Vec<_>>(),
                [50, 1, 1],
                "{}",
                cfg.id
            );
            assert_eq!(seen[2], vec![50], "{}", cfg.id);

            let (url, seen) = scripted(vec![(
                1,
                400,
                "{\"type\":\"error\",\"description\":\"Bad instrument\"}",
            )])
            .await;
            worker(
                cfg,
                url,
                vec![cmd(2)],
                Duration::from_millis(20),
                Duration::from_millis(300),
            )
            .await;
            assert_eq!(
                seen.lock().as_slice(),
                after_a_400,
                "{}: the calls after a 400",
                cfg.id
            );

            let (url, seen) = scripted(vec![(
                1,
                400,
                "{\"type\":\"error\",\"description\":\"Invalid Token\"}",
            )])
            .await;
            let reconnect = worker(
                cfg,
                url,
                vec![cmd(2)],
                Duration::from_millis(20),
                Duration::from_millis(300),
            )
            .await;
            assert!(reconnect, "{}", cfg.id);
            assert_eq!(seen.lock().len(), 1, "{}", cfg.id);
        }
    }

    /// Calls a fake subscription endpoint received: subscribe (POST) or
    /// not (PUT), with the instrument ids.
    type Calls = Arc<Mutex<Vec<(bool, Vec<i64>)>>>;

    /// A subscription endpoint answering the calls in `fail` (1-based) with
    /// a server error; records whether each call subscribed (POST) or
    /// unsubscribed (PUT), with its instrument ids.
    async fn recorded(fail: &'static [usize]) -> (String, Calls) {
        let seen: Calls = Arc::default();
        let answer = |subscribe: bool, seen: Calls, b: Value| {
            let ids: Vec<i64> = b["instruments"]
                .as_array()
                .unwrap()
                .iter()
                .map(|i| i["exchangeInstrumentID"].as_i64().unwrap())
                .collect();
            let n = {
                let mut g = seen.lock();
                g.push((subscribe, ids));
                g.len()
            };
            if fail.contains(&n) {
                (
                    axum::http::StatusCode::SERVICE_UNAVAILABLE,
                    "{\"type\":\"error\"}".to_string(),
                )
            } else {
                (
                    axum::http::StatusCode::OK,
                    json!({"type": "success", "result": {"listQuotes": []}}).to_string(),
                )
            }
        };
        let (s1, s2) = (seen.clone(), seen.clone());
        let app = Router::new().route(
            "/sub",
            post(move |Json(b): Json<Value>| {
                let seen = s1.clone();
                async move { answer(true, seen, b) }
            })
            .put(move |Json(b): Json<Value>| {
                let seen = s2.clone();
                async move { answer(false, seen, b) }
            }),
        );
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/sub", l.local_addr().unwrap());
        tokio::spawn(async move {
            let _ = axum::serve(l, app).await;
        });
        (url, seen)
    }

    /// BF-03 review: a newer command replaces a pending retry for the same
    /// instruments. An unsubscribe of instrument 7 fails and waits to be
    /// sent again; the trader adds 7 back meanwhile: the subscribe goes out
    /// and the failed unsubscribe is never sent again (it would silently
    /// stop 7 while the feed believes it is subscribed). The other way
    /// round, a failed subscribe is not sent again after an unsubscribe.
    #[tokio::test]
    async fn a_newer_command_replaces_a_pending_retry() {
        let one = |subscribe: bool| super::super::streaming::Command {
            subscribe,
            code: 1501,
            instruments: vec![json!({"exchangeSegment": 1, "exchangeInstrumentID": 7})],
            waited: None,
            then_release: None,
        };
        for first in [false, true] {
            let (url, seen) = recorded(&[1]).await;
            worker(
                &crate::brokers::rmoney::CONFIG,
                url,
                vec![one(first), one(!first)],
                Duration::from_millis(50),
                Duration::from_millis(500),
            )
            .await;
            assert_eq!(
                seen.lock().clone(),
                vec![(first, vec![7]), (!first, vec![7])],
                "the failed {} was sent again",
                if first { "subscribe" } else { "unsubscribe" }
            );
        }
    }

    /// BF-03: retries are bounded, and stop with the worker (logout or
    /// reconnect drops the queue) even in the middle of a back-off.
    #[tokio::test]
    async fn retries_are_bounded_and_stop_with_the_worker() {
        let always: Vec<(usize, u16, &'static str)> =
            (1..=50).map(|n| (n, 503, "{\"type\":\"error\"}")).collect();
        let (url, seen) = scripted(always.clone()).await;
        worker(
            &crate::brokers::rmoney::CONFIG,
            url,
            vec![cmd(1)],
            Duration::from_millis(5),
            Duration::from_millis(800),
        )
        .await;
        assert_eq!(
            seen.lock().len(),
            1 + super::super::streaming::worker::RETRY_ATTEMPTS as usize
        );
        let (url, seen) = scripted(always).await;
        worker(
            &crate::brokers::rmoney::CONFIG,
            url,
            vec![cmd(1)],
            Duration::from_millis(400),
            Duration::from_millis(150),
        )
        .await;
        let n = seen.lock().len();
        tokio::time::sleep(Duration::from_millis(700)).await;
        assert_eq!(n, 1);
        assert_eq!(seen.lock().len(), 1, "a retry ran after the worker stopped");
    }

    #[test]
    fn duplicate_refusal_is_recognised() {
        assert!(is_already_subscribed("Instrument Already Subscribed !"));
        assert!(is_already_subscribed(
            r#"{"type":"error","code":"e-session-0002","description":"x"}"#
        ));
        assert!(!is_already_subscribed(
            r#"{"type":"error","description":"Invalid Token"}"#
        ));
    }
}

// ---------------------------------------------------------------------------
// Credentials in log lines
// ---------------------------------------------------------------------------

/// Names that hold a credential (web test_xts_credential_logging.py).
const CREDENTIAL_NAMES: &[&str] = &[
    "token",
    "auth_token",
    "feed_token",
    "session_token",
    "access_token",
    "secret",
    "api_secret",
    "api_key",
    "password",
    "headers",
    "auth",
    "creds",
    "totp",
    "user_key",
];

fn rust_sources(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            rust_sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") && !path.ends_with("tests.rs") {
            out.push(path);
        }
    }
}

/// The argument text of every `trace!` .. `error!` call in `src`.
fn log_calls(src: &str) -> Vec<String> {
    let b = src.as_bytes();
    let ident = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let mut out = Vec::new();
    for i in 0..b.len() {
        let Some(level) = ["trace!(", "debug!(", "info!(", "warn!(", "error!("]
            .iter()
            .find(|l| b[i..].starts_with(l.as_bytes()))
        else {
            continue;
        };
        if i > 0 && ident(b[i - 1]) {
            continue;
        }
        let start = i + level.len();
        let (mut depth, mut j, mut in_str) = (1, start, false);
        while j < b.len() && depth > 0 {
            match (b[j], in_str) {
                (b'\\', true) => j += 1,
                (b'"', _) => in_str = !in_str,
                (b'(', false) => depth += 1,
                (b')', false) => depth -= 1,
                _ => {}
            }
            j += 1;
        }
        out.push(src[start..j.saturating_sub(1)].to_string());
    }
    out
}

/// The credential names a log call's arguments interpolate: as an argument
/// or as a `{name}` capture in its format string, other than through
/// `.len()`, `.is_empty()`, `.is_some()` or `.is_none()`.
fn credential_uses(args: &str) -> Vec<String> {
    // String literals reduced to their inline captures.
    let mut code = String::new();
    let mut rest = args;
    while let Some(q) = rest.find('"') {
        code.push_str(&rest[..q]);
        let lit = &rest[q + 1..];
        let mut end = 0;
        let lb = lit.as_bytes();
        while end < lb.len() && lb[end] != b'"' {
            end += if lb[end] == b'\\' { 2 } else { 1 };
        }
        let lit = &lit[..end.min(lit.len())];
        for cap in lit.split('{').skip(1) {
            let name: String = cap
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            code.push(' ');
            code.push_str(&name);
            code.push(' ');
        }
        rest = rest.get(q + 1 + end + 1..).unwrap_or("");
    }
    code.push_str(rest);
    let mut found = Vec::new();
    let cb = code.as_bytes();
    let mut i = 0;
    while i < cb.len() {
        let c = cb[i];
        if !(c.is_ascii_alphabetic() || c == b'_') {
            i += 1;
            continue;
        }
        let start = i;
        while i < cb.len() && (cb[i].is_ascii_alphanumeric() || cb[i] == b'_' || cb[i] == b'.') {
            i += 1;
        }
        let path = code[start..i].trim_end_matches('.');
        let parts: Vec<&str> = path.split('.').collect();
        let checked = matches!(
            parts.last(),
            Some(&"len") | Some(&"is_empty") | Some(&"is_some") | Some(&"is_none")
        ) && code[i..].starts_with('(');
        if !checked && parts.iter().any(|p| CREDENTIAL_NAMES.contains(p)) {
            found.push(path.to_string());
        }
    }
    found
}

/// Web test/test_xts_credential_logging.py (b06c14d29, de03682a9,
/// openalgo#2313): no log line of the XTS family, nor of Samco (which
/// logged its session token's ends the same way on the web), interpolates
/// a credential other than through its length. Static, as on the web: every
/// tracing call outside the tests is read.
#[test]
fn no_log_line_carries_a_credential() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/brokers");
    let mut files = Vec::new();
    for dir in ["families/xts", "samco"] {
        rust_sources(&root.join(dir), &mut files);
    }
    let (mut calls, mut leaks) = (0, Vec::new());
    for f in &files {
        let src = std::fs::read_to_string(f).unwrap();
        let code = src.split("#[cfg(test)]\nmod tests {").next().unwrap_or("");
        for args in log_calls(code) {
            calls += 1;
            for name in credential_uses(&args) {
                leaks.push(format!("{}: {} in {}", f.display(), name, args.trim()));
            }
        }
    }
    assert!(calls > 20, "the scan read only {} log calls", calls);
    assert!(leaks.is_empty(), "{:#?}", leaks);
    // The scan finds what it looks for.
    assert_eq!(
        credential_uses(r#""Using {}", s.session_token"#),
        vec!["s.session_token"]
    );
    assert_eq!(
        credential_uses(r#"n = token.len(), "x {feed_token}""#),
        vec!["feed_token"]
    );
    assert!(credential_uses(r#""Market data session renewed""#).is_empty());
}
