//! Noren family mapping tests against recorded payloads
//! (`src-tauri/tests/fixtures/brokers/<member>/`), built from the web code
//! and the Noren API documentation; no account data.

use super::auth::{exchange_request, sha256_hex, split_api_key};
use super::data::{
    candle_number, clean_intraday, has_finite_prices, parse_candle, parse_candle_strict,
    quote_matches, repair, sort_dedupe_last, to_depth, to_quote,
};
use super::funds::{basket_body, funds_from, limits_margin_used, own_basket_margin};
use super::mapping::*;
use super::master_contract::{expiry, nse_index_symbol, parse_file};
use super::streaming::NorenFeed;
use super::*;
use crate::brokers::common::mapping::{Action, Exchange, PriceType, Product};
use crate::brokers::common::streaming::{FeedEvent, FeedMode, FeedSubscription, Message};
use crate::brokers::common::SymToken;
use crate::brokers::{flattrade, shoonya, tradesmart, zebu};
use serde_json::{json, Value};

macro_rules! fixture {
    ($b:literal, $name:literal) => {
        include_str!(concat!(
            "../../../../tests/fixtures/brokers/",
            $b,
            "/",
            $name
        ))
    };
}

fn shoonya_master() -> SymbolResolver {
    let cfg = shoonya::config();
    let mut rows = Vec::new();
    for (ex, text) in [
        ("NSE", fixture!("shoonya", "NSE_symbols.txt")),
        ("BSE", fixture!("shoonya", "BSE_symbols.txt")),
        ("NFO", fixture!("shoonya", "NFO_symbols.txt")),
        ("CDS", fixture!("shoonya", "CDS_symbols.txt")),
        ("MCX", fixture!("shoonya", "MCX_symbols.txt")),
        ("BFO", fixture!("shoonya", "BFO_symbols.txt")),
    ] {
        rows.extend(parse_file(cfg, ex, text));
    }
    let r = SymbolResolver::new();
    r.load(rows);
    r
}

fn json(s: &str) -> Value {
    serde_json::from_str(s).unwrap()
}

fn rows(s: &str) -> Vec<Value> {
    json(s).as_array().cloned().unwrap()
}

// ---------------------------------------------------------------------------
// Member configuration
// ---------------------------------------------------------------------------

#[test]
fn member_configs_carry_the_web_hosts_and_login_variants() {
    let s = shoonya::config();
    assert_eq!(s.rest_url, "https://api.shoonya.com/NorenWClientAPI");
    assert_eq!(s.ws_url, "wss://api.shoonya.com/NorenWSAPI/");
    assert_eq!(s.dialect, Dialect::BearerJData);
    assert_eq!(s.chart_dialect, Some(Dialect::JKeyForm));
    assert!(
        matches!(s.login, Login::GenAcsTok { authorize_url } if authorize_url == "https://api.shoonya.com/OAuthlogin/authorize/oauth")
    );
    assert_eq!(s.master_files.len(), 6);
    assert!(s
        .master_files
        .iter()
        .all(|f| f.zipped
            && f.url == format!("https://api.shoonya.com/{}_symbols.txt.zip", f.exchange)));

    let z = zebu::config();
    assert_eq!(z.rest_url, "https://go.mynt.in/NorenWClientAPI");
    assert_eq!(z.ws_url, "wss://go.mynt.in/NorenWSAPI/");
    assert!(z.exchanges.contains(&Exchange::BseIndex));
    assert_eq!(z.margin, MarginApi::Unsupported);
    assert_eq!(z.mpp, MppScope::MarketOnly);
    assert!(z
        .master_files
        .iter()
        .all(|f| f.url.starts_with("https://go.mynt.in/")));

    let t = tradesmart::config();
    assert_eq!(
        t.rest_url,
        "https://v2api.tradesmartonline.in/NorenWClientAPIv2"
    );
    assert_eq!(t.ws_url, "wss://v2api.tradesmartonline.in/NorenWSAPI/");
    assert_eq!(t.place_remarks, Some("openalgo"));
    assert!(!t.send_mkt_protection);
    assert!(!t.timeframes.iter().any(|(k, _)| *k == "4h"));
    assert_eq!(t.margin, MarginApi::PerLeg);
    assert!(!t.order_feed_subscribe);

    let f = flattrade::config();
    assert_eq!(f.rest_url, "https://piconnect.flattrade.in/PiConnectAPI");
    assert_eq!(f.ws_url, "wss://piconnect.flattrade.in/PiConnectWSAPI/");
    assert_eq!(f.dialect, Dialect::JKeyForm);
    assert!(
        matches!(f.login, Login::ApiToken { token_url, .. } if token_url == "https://authapi.flattrade.in/trade/apitoken")
    );
    assert_eq!(f.master_files.len(), 8);
    assert!(f.master_files.iter().all(|m| !m.zipped
        && m.url
            .starts_with("https://flattrade.s3.ap-south-1.amazonaws.com/scripmaster/")));
    assert_eq!(
        f.master_files
            .iter()
            .filter(|m| m.exchange == "NFO")
            .count(),
        2
    );
    assert!(f.persistent_socket);
    assert_eq!(
        f.rate.order,
        Some(Window {
            per_second: 9,
            per_minute: 38
        })
    );
    assert_eq!(
        f.rate.data,
        Some(Window {
            per_second: 9,
            per_minute: 110
        })
    );
}

#[test]
fn endpoints_and_authorize_urls() {
    let e = NorenEndpoints::from_config(shoonya::config());
    assert_eq!(e.token, "https://api.shoonya.com/NorenWClientAPI/GenAcsTok");
    let r = NorenEndpoints::rebased(shoonya::config(), "http://127.0.0.1:9", "ws://127.0.0.1:8");
    assert_eq!(r.rest, "http://127.0.0.1:9/NorenWClientAPI");
    assert_eq!(r.ws, "ws://127.0.0.1:8/NorenWSAPI/");
    assert_eq!(r.master_urls[0], "http://127.0.0.1:9/NSE_symbols.txt.zip");
    assert!(e.tick_urls.is_empty() && r.tick_urls.is_empty());
    let f = NorenEndpoints::rebased(flattrade::config(), "http://h", "ws://w");
    assert_eq!(f.token, "http://h/trade/apitoken");
    // Shoonya's six symbol files, for Flattrade's ticks (web #2508).
    let from = NorenEndpoints::from_config(flattrade::config());
    assert_eq!(from.tick_urls.len(), 6);
    assert_eq!(
        from.tick_urls[0],
        "https://api.shoonya.com/NSE_symbols.txt.zip"
    );
    assert_eq!(f.tick_urls[0], "http://h/NSE_symbols.txt.zip");

    assert_eq!(
        authorize_url(shoonya::config(), "FA123:::FA123_U", "st").as_deref(),
        Some("https://api.shoonya.com/OAuthlogin/authorize/oauth?client_id=FA123_U&state=st")
    );
    assert_eq!(
        authorize_url(flattrade::config(), "FT1:::abc", "s2").as_deref(),
        Some("https://auth.flattrade.in/?app_key=abc&state=s2")
    );
}

// ---------------------------------------------------------------------------
// Auth
// ---------------------------------------------------------------------------

#[test]
fn checksums_follow_each_login_variant() {
    assert_eq!(
        sha256_hex(&["abc", "def", "ghi"]),
        "19cc02f26df43cc571bc9ed7b0c4d29224a3ec229529221725ef76d021c8326f"
    );
    let (body, ct) = exchange_request(shoonya::config().login, "abc", "def", "ghi");
    assert_eq!(ct, "text/plain");
    assert!(body.starts_with("jData="));
    let j = json(&body["jData=".len()..]);
    assert_eq!(j["code"], "ghi");
    assert_eq!(j["checksum"], sha256_hex(&["abc", "def", "ghi"]));
    // Flattrade orders the hash api_key + code + secret.
    let (body, ct) = exchange_request(flattrade::config().login, "abc", "def", "ghi");
    assert_eq!(ct, "application/json");
    let j = json(&body);
    assert_eq!(j["api_key"], "abc");
    assert_eq!(j["request_code"], "ghi");
    assert_eq!(j["api_secret"], sha256_hex(&["abc", "ghi", "def"]));
}

#[test]
fn api_key_split_and_login_hooks() {
    assert_eq!(
        split_api_key("Z56004:::Z56004_U", None),
        ("Z56004".into(), "Z56004_U".into())
    );
    assert_eq!(
        split_api_key("KEY", Some("U1")),
        ("U1".into(), "KEY".into())
    );
    assert_eq!(
        hooks::login_access_token(&json!({"stat":"Ok","access_token":"t1"})),
        Some(("t1".into(), None))
    );
    assert_eq!(
        hooks::login_token(&json!({"token":"t2"})),
        Some(("t2".into(), None))
    );
    assert_eq!(
        hooks::login_any(&json!({"susertoken":"t3","actid":"TS1"})),
        Some(("t3".into(), Some("TS1".into())))
    );
    assert_eq!(hooks::login_any(&json!({"stat":"Ok"})), None);
}

// ---------------------------------------------------------------------------
// Master contract
// ---------------------------------------------------------------------------

#[test]
fn shoonya_master_symbols_expiry_and_ticks() {
    let r = shoonya_master();
    let sbin = r.by_symbol("NSE", "SBIN").unwrap();
    assert_eq!(sbin.brsymbol, "SBIN-EQ");
    assert_eq!(sbin.tick_size, 0.05);
    assert_eq!(sbin.instrument_type, "EQ");
    assert_eq!(sbin.strike, -1.0);
    assert_eq!(r.by_symbol("NSE", "YESBANK").unwrap().instrument_type, "EQ");
    assert_eq!(r.by_symbol("NSE", "M&M").unwrap().brsymbol, "M&M-EQ");
    let nifty = r.by_symbol("NSE_INDEX", "NIFTY").unwrap();
    assert_eq!(nifty.brsymbol, "Nifty 50");
    assert_eq!(nifty.brexchange, "NSE_INDEX");
    assert_eq!(nifty.token, "26000");
    for s in ["BANKNIFTY", "FINNIFTY", "INDIAVIX", "NIFTYIT"] {
        assert!(r.by_symbol("NSE_INDEX", s).is_some(), "{}", s);
    }
    // Placeholder row with blank symbol columns is dropped.
    assert!(r.by_token("NSE", "99999").is_none());
    // BSE: all EQ, manual SENSEX/BANKEX.
    assert_eq!(r.by_symbol("BSE", "SBIN").unwrap().instrument_type, "EQ");
    assert_eq!(r.by_symbol("BSE_INDEX", "SENSEX").unwrap().token, "1");
    assert_eq!(r.by_symbol("BSE_INDEX", "BANKEX").unwrap().token, "12");
    // NFO.
    let fut = r.by_symbol("NFO", "NIFTY27OCT26FUT").unwrap();
    assert_eq!(fut.brsymbol, "NIFTY27OCT26F");
    assert_eq!(fut.expiry, "27-OCT-26");
    assert_eq!(fut.lot_size, 75);
    assert_eq!(fut.tick_size, 0.1);
    let ce = r.by_symbol("NFO", "NIFTY27OCT2625000CE").unwrap();
    assert_eq!((ce.strike, ce.instrument_type.as_str()), (25000.0, "CE"));
    assert!(r.by_symbol("NFO", "VEDL27OCT26292.5CE").is_some());
    assert_eq!(r.expiries("NFO", "NIFTY", None), ["27-OCT-26"]);
    // CDS: token <= 100 dropped, OPTCUR -> CE.
    assert!(r.by_token("CDS", "1").is_none());
    assert!(r.by_symbol("CDS", "USDINR27OCT26FUT").is_some());
    assert_eq!(
        r.by_symbol("CDS", "USDINR27OCT2683.25CE")
            .unwrap()
            .tick_size,
        0.0025
    );
    // MCX: OPTFUT -> CE.
    assert!(r.by_symbol("MCX", "CRUDEOIL19OCT26FUT").is_some());
    assert_eq!(
        r.by_symbol("MCX", "CRUDEOIL15OCT268650CE")
            .unwrap()
            .lot_size,
        100
    );
    // BFO: underlying and type from the trading symbol.
    let bfo = r.by_symbol("BFO", "SENSEX29OCT2682000CE").unwrap();
    assert_eq!(bfo.name, "SENSEX");
    assert!(r.by_symbol("BFO", "SENSEX29OCT26FUT").is_some());
}

/// Zebu's BSE file carries no index row, so SENSEX and BANKEX are added
/// with the tokens the other Noren members use
/// (marketcalls/openalgo-desktop#271).
#[test]
fn zebu_lists_the_bse_indices_beside_its_stocks() {
    let file = "Exchange,Token,LotSize,Symbol,TradingSymbol,Instrument,TickSize,\nBSE,500112,1,SBIN,SBIN,A,0.05,\nBSE,538683,1,SENSEXBEES,SENSEXBEES,B,0.01,\n";
    let rows = parse_file(zebu::config(), "BSE", file);
    let indices: Vec<_> = rows
        .iter()
        .filter(|r| r.exchange == "BSE_INDEX")
        .map(|r| (r.symbol.as_str(), r.br_symbol(), r.token.as_str()))
        .collect();
    assert_eq!(
        indices,
        [("SENSEX", "SENSEX", "1"), ("BANKEX", "BANKEX", "12")]
    );
    assert_eq!(rows.iter().filter(|r| r.exchange == "BSE").count(), 2);
    // Zebu is asked for them on its own exchange code, as for NIFTY.
    assert_eq!(noren_exchange("BSE_INDEX"), "BSE");
}

#[test]
fn flattrade_master_csv_layout() {
    let cfg = flattrade::config();
    let nse = parse_file(cfg, "NSE", fixture!("flattrade", "NSE_Equity.csv"));
    assert_eq!(nse.len(), 4, "blank trading symbol dropped");
    let sbin = nse.iter().find(|r| r.symbol == "SBIN").unwrap();
    assert_eq!((sbin.tick_size, sbin.lot_size), (0.05, 1));
    assert_eq!(sbin.instrument_type, "EQ");
    let nifty = nse
        .iter()
        .find(|r| r.exchange == "NSE_INDEX" && r.symbol == "NIFTY")
        .unwrap();
    // Web #2198 (QA MC-04): index rows are EQ; NSE_INDEX marks the index.
    assert_eq!(nifty.instrument_type, "EQ");
    assert!(nse.iter().any(|r| r.symbol == "MIDCPNIFTY"));
    let bse = parse_file(cfg, "BSE", fixture!("flattrade", "BSE_Equity.csv"));
    let sensex = bse
        .iter()
        .find(|r| r.exchange == "BSE_INDEX" && r.symbol == "SENSEX")
        .unwrap();
    assert_eq!(
        (sensex.brexchange.as_str(), sensex.instrument_type.as_str()),
        ("BSE", "EQ")
    );
    assert!(bse.iter().any(|r| r.symbol == "SENSEX50"));
    assert!(bse.iter().all(|r| r.instrument_type == "EQ"));
    // Web #2198 (QA MC-14): the stale rows with a NULL or blank Exchange
    // are dropped, including GLOBAL under its old token.
    assert_eq!(bse.len(), 3);
    for token in ["212716", "212255", "212139"] {
        assert!(!bse.iter().any(|r| r.token == token), "{}", token);
    }
    assert!(!bse
        .iter()
        .any(|r| r.symbol == "GLOBAL" || r.name.is_empty()));
    let nfo = parse_file(
        cfg,
        "NFO",
        fixture!("flattrade", "Nfo_Index_Derivatives.csv"),
    );
    assert_eq!(nfo[0].symbol, "NIFTY27OCT26FUT");
    assert_eq!(nfo[0].expiry, "27-OCT-26");
    assert_eq!(nfo[1].symbol, "NIFTY27OCT2625000CE");
    let cds = parse_file(
        cfg,
        "CDS",
        "Exchange,Token,Lotsize,Symbol,Tradingsymbol,Instrument,Expiry,Strike,Optiontype\nCDS,5,1,USDINR,USDINR27OCT26F,FUTCUR,27-OCT-2026,0,XX\n",
    );
    assert_eq!(cds[0].tick_size, 0.0025);
}

/// Web #3000: Shoonya's `Instrument` column on NSE holds the series, which is
/// no instrument type. Every cash and index row is EQ; the symbol at the
/// broker keeps the series, and Zebu's rows are as before.
#[test]
fn shoonya_types_every_cash_and_index_row_eq() {
    let nse = "Exchange,Token,LotSize,Symbol,TradingSymbol,Instrument,TickSize,\n\
        NSE,1,1,SBIN,SBIN-EQ,EQ,5,\nNSE,2,100,SMEFIRM,SMEFIRM-SM,SM,5,\n\
        NSE,3,1,SGBAUG28,SGBAUG28-GB,GB,1,\nNSE,4,1,10YBOND,10YBOND-N0,N0,1,\n\
        NSE,26000,1,Nifty 50,Nifty 50,INDEX,5,\n";
    let kinds = |rows: &[SymToken]| -> Vec<String> {
        rows.iter().map(|r| r.instrument_type.clone()).collect()
    };
    let rows = parse_file(shoonya::config(), "NSE", nse);
    assert_eq!(kinds(&rows), ["EQ"; 5]);
    assert_eq!(rows[1].brsymbol, "SMEFIRM-SM");
    assert_eq!(rows[4].exchange, "NSE_INDEX");
    let bse = "Exchange,Token,LotSize,Symbol,TradingSymbol,Instrument,TickSize,\n\
        BSE,500112,1,SBIN,SBIN,A,5,\n";
    let rows = parse_file(shoonya::config(), "BSE", bse);
    assert!(rows.iter().any(|r| r.exchange == "BSE_INDEX"));
    assert!(kinds(&rows).iter().all(|kind| kind == "EQ"));
    let zebu = parse_file(zebu::config(), "NSE", nse);
    assert_eq!(kinds(&zebu), ["EQ", "SM", "GB", "N0", "INDEX"]);
}

/// Web #2198 is Flattrade's alone: Shoonya keeps a BSE row whatever its
/// Exchange cell says; Flattrade keeps every row of a file that has no
/// Exchange column at all (the web skips the drop with a warning rather than
/// failing).
#[test]
fn stale_bse_rows_are_dropped_for_flattrade_only() {
    let stale = "Exchange,Token,LotSize,Symbol,TradingSymbol,Instrument,TickSize,\nNULL,212255,1,NULL,GLOBAL,NULL,5,\n";
    let rows = parse_file(shoonya::config(), "BSE", stale);
    assert!(rows.iter().any(|r| r.token == "212255"));
    let no_column = "Token,Lotsize,Symbol,Tradingsymbol,Instrument\n212255,1,GLOBAL,GLOBAL,A\n";
    let rows = parse_file(flattrade::config(), "BSE", no_column);
    assert_eq!(rows.len(), 1);
    // The drop is BSE only: an NSE row is never dropped for it.
    let nse = "Exchange,Token,Lotsize,Symbol,Tradingsymbol,Instrument,Expiry,Strike,Optiontype\nNULL,3045,1,SBIN,SBIN-EQ,EQ,,,\n";
    assert_eq!(parse_file(flattrade::config(), "NSE", nse).len(), 1);
}

#[test]
fn zebu_master_exact_index_names_raw_ticks() {
    let rows = parse_file(zebu::config(), "NSE", fixture!("zebu", "NSE_symbols.txt"));
    let nifty = rows.iter().find(|r| r.token == "26000").unwrap();
    assert_eq!(
        (nifty.symbol.as_str(), nifty.brexchange.as_str()),
        ("NIFTY", "NSE")
    );
    assert_eq!(
        rows.iter().find(|r| r.token == "26009").unwrap().symbol,
        "BANKNIFTY"
    );
    // Not in the exact table: keeps the broker name.
    assert_eq!(
        rows.iter().find(|r| r.token == "26014").unwrap().symbol,
        "NIFTY IT"
    );
    assert_eq!(
        rows.iter().find(|r| r.token == "3045").unwrap().tick_size,
        0.05
    );
}

#[test]
fn expiry_and_index_helpers() {
    assert_eq!(expiry("27-OCT-2026"), "27-OCT-26");
    assert_eq!(expiry("05-Jan-2027"), "05-JAN-27");
    assert_eq!(expiry(""), "");
    assert_eq!(expiry("garbage"), "");
    assert_eq!(
        nse_index_symbol(IndexNaming::StripAndOverride, "Nifty Fin Service"),
        "FINNIFTY"
    );
    assert_eq!(
        nse_index_symbol(IndexNaming::StripAndOverride, "NIFTY MIDCAP SELECT"),
        "MIDCPNIFTY"
    );
    assert_eq!(
        nse_index_symbol(IndexNaming::ExactName, "NIFTY FIN SERVICE"),
        "FINNIFTY"
    );
    assert_eq!(
        nse_index_symbol(IndexNaming::ExactName, "Nifty 50"),
        "Nifty 50"
    );
}

// ---------------------------------------------------------------------------
// Enum maps and statuses
// ---------------------------------------------------------------------------

#[test]
fn enum_maps() {
    assert_eq!(noren_exchange("NSE_INDEX"), "NSE");
    assert_eq!(noren_exchange("BSE_INDEX"), "BSE");
    assert_eq!(noren_exchange("NFO"), "NFO");
    assert_eq!(product_code(Product::Cnc), "C");
    assert_eq!(product_code(Product::Nrml), "M");
    assert_eq!(product_code(Product::Mis), "I");
    assert_eq!(reverse_product("M"), Some("NRML"));
    assert_eq!(reverse_product("H"), None);
    assert_eq!(book_product("NSE", "C"), "CNC");
    assert_eq!(book_product("NFO", "C"), "C");
    assert_eq!(book_product("MCX", "M"), "NRML");
    assert_eq!(book_product("NSE", "M"), "M");
    assert_eq!(book_product("BFO", "I"), "MIS");
    assert_eq!(pricetype_code(PriceType::Sl), "SL-LMT");
    assert_eq!(pricetype_code(PriceType::SlM), "SL-MKT");
    assert_eq!(book_pricetype("SL-MKT"), "SL-M");
    assert_eq!(book_pricetype("SLLMT"), "SL");
    assert_eq!(book_pricetype("MKT"), "MARKET");
    assert_eq!(escape_tsym("M&M-EQ"), "M%26M-EQ");
}

#[test]
fn rest_and_push_statuses() {
    assert_eq!(normalize_status("COMPLETE"), "complete");
    assert_eq!(normalize_status("TRIGGER_PENDING"), "open");
    assert_eq!(normalize_status("Open"), "open");
    assert_eq!(normalize_status("REJECT"), "rejected");
    assert_eq!(normalize_status("CANCELED"), "cancelled");
    assert_eq!(normalize_status("AFTER MARKET ORDER REQ RECEIVED"), "open");
    assert_eq!(normalize_status("SOMETHING_ELSE"), "something else");
    assert_eq!(push_status("TRIGGER_PENDING", ""), "trigger pending");
    assert_eq!(push_status("Executed", ""), "complete");
    assert_eq!(push_status("", "Rejected"), "rejected");
    assert_eq!(push_status("", "Canceled"), "cancelled");
    assert_eq!(push_status("", "Fill"), "open");
    assert_eq!(push_status("weird", "Fill"), "weird");
}

// ---------------------------------------------------------------------------
// Books
// ---------------------------------------------------------------------------

#[test]
fn shoonya_order_book_is_openalgo_shaped() {
    let r = shoonya_master();
    let cfg = shoonya::config();
    let book: Vec<Order> = rows(fixture!("shoonya", "order_book.json"))
        .iter()
        .map(|o| map_order(cfg, o, &r))
        .collect();
    assert_eq!(book.len(), 5);
    let o = &book[0];
    assert_eq!(
        (
            o.symbol.as_str(),
            o.side.as_str(),
            o.product.as_str(),
            o.order_type.as_str(),
            o.status.as_str()
        ),
        ("SBIN", "BUY", "CNC", "LIMIT", "open")
    );
    assert_eq!(o.price, 812.5);
    assert_eq!(o.exchange_order_id.as_deref(), Some("1100000012345678"));
    let sl = &book[1];
    assert_eq!(sl.symbol, "NIFTY27OCT2625000PE");
    assert_eq!(
        (
            sl.order_type.as_str(),
            sl.product.as_str(),
            sl.status.as_str()
        ),
        ("SL-M", "NRML", "open")
    );
    assert_eq!(sl.trigger_price, 118.0);
    let m = &book[2];
    assert_eq!(
        (m.status.as_str(), m.filled_quantity, m.pending_quantity),
        ("complete", 5, 0)
    );
    assert_eq!(m.price, 0.0, "shoonya keeps prc as sent");
    assert_eq!(
        book[3].rejection_reason.as_deref(),
        Some("RMS:Margin Exceeds")
    );
    assert_eq!(book[3].symbol, "YESBANK");
    assert_eq!(
        book[4].symbol, "UNKNOWN-EQ",
        "unknown instrument keeps the broker symbol"
    );
    assert_eq!(book[4].status, "cancelled");
}

#[test]
fn flattrade_order_book_price_fallbacks() {
    let r = shoonya_master();
    let cfg = flattrade::config();
    let book: Vec<Order> = rows(fixture!("flattrade", "order_book.json"))
        .iter()
        .map(|o| map_order(cfg, o, &r))
        .collect();
    assert_eq!(book[0].price, 812.45, "rprc for a zero-priced MARKET");
    assert_eq!((book[0].filled_quantity, book[0].pending_quantity), (4, 6));
    assert_eq!(book[1].price, 25010.55, "avgprc when instname is present");
    assert_eq!(book[1].average_price, 25010.55);
}

#[test]
fn trade_book_per_member() {
    let r = shoonya_master();
    let t = rows(fixture!("shoonya", "trade_book.json"));
    let s: Vec<Trade> = t
        .iter()
        .map(|x| map_trade(shoonya::config(), x, &r))
        .collect();
    assert_eq!(s[0].symbol, "RELIANCE");
    assert_eq!(s[0].timestamp, "09:22:00");
    assert_eq!(s[0].trade_id, "55001");
    assert_eq!(s[0].trade_value, 7091.0);
    assert_eq!(s[1].symbol, "NIFTY27OCT26FUT");
    assert_eq!(
        (s[1].side.as_str(), s[1].product.as_str()),
        ("SELL", "NRML")
    );
    let f: Vec<Trade> = t
        .iter()
        .map(|x| map_trade(flattrade::config(), x, &r))
        .collect();
    assert_eq!(f[1].timestamp, "10:01:02 03-10-2026");
    assert_eq!(f[1].average_price, 25123.46);
    assert_eq!(f[1].trade_value, 1884259.5);
}

/// A row for a part of an order: the members that show the order's quantity
/// know what the row alone traded, and nothing where it has no fill.
#[test]
fn a_trade_row_knows_its_own_fill_beside_the_orders_quantity() {
    let symbols = SymbolResolver::new();
    let row = |flqty: Value| {
        json!({"norenordno": "1", "flid": "T1", "exch": "NFO", "tsym": "X", "prd": "I",
            "trantype": "S", "qty": "130", "avgprc": "10", "flprc": "10", "flqty": flqty})
    };
    for cfg in [shoonya::config(), zebu::config(), tradesmart::config()] {
        let part = map_trade(cfg, &row(json!("65")), &symbols);
        assert_eq!((part.quantity, part.traded), (130, Traded::Fill(65)));
        let untold = map_trade(cfg, &row(Value::Null), &symbols);
        assert_eq!((untold.quantity, untold.traded), (130, Traded::NotTold));
    }
}

#[test]
fn positions_and_pnl_rules() {
    let r = shoonya_master();
    let p = rows(fixture!("shoonya", "positions.json"));
    let s: Vec<Position> = p
        .iter()
        .map(|x| map_position(shoonya::config(), x, &r))
        .collect();
    assert_eq!(s[0].symbol, "RELIANCE");
    assert_eq!((s[0].quantity, s[0].product.as_str()), (5, "MIS"));
    assert_eq!(s[0].pnl, 34.0);
    // Short future without urmtom: (avg - lp) * |qty| + rpnl.
    assert_eq!(s[1].quantity, -75);
    assert_eq!(s[1].pnl, 20.0 * 75.0 + 150.0);
    // Closed row: average from the day buy average, pnl = rpnl.
    assert_eq!((s[2].average_price, s[2].pnl), (810.0, -25.5));
    let f: Vec<Position> = p
        .iter()
        .map(|x| map_position(flattrade::config(), x, &r))
        .collect();
    assert_eq!(f[1].unrealized_pnl, (25080.0 - 25100.0) * -75.0);
    assert_eq!(f[1].pnl, 1650.0);
    assert_eq!(f[2].average_price, 0.0);
}

#[test]
fn holdings_quantity_formulas() {
    let r = shoonya_master();
    let h = rows(fixture!("shoonya", "holdings.json"));
    let s = map_holdings(shoonya::config(), &h, &r);
    assert_eq!(s.len(), 2, "Not_Ok rows and non-NSE legs dropped");
    assert_eq!(s[0].symbol, "SBIN");
    assert_eq!(s[0].quantity, 10);
    assert_eq!(s[0].isin.as_deref(), Some("INE062A01020"));
    assert_eq!(
        (s[0].average_price, s[0].ltp, s[0].pnl),
        (780.0, 780.0, 0.0)
    );
    // btst 2 + max(npoad 3, dp 0) - used 1.
    assert_eq!(s[1].quantity, 4);
    assert_eq!(s[1].symbol, "M&M");
    assert_eq!(map_holdings(flattrade::config(), &h, &r)[1].quantity, 3);
    assert_eq!(map_holdings(zebu::config(), &h, &r)[0].quantity, 10);
    assert_eq!(hooks::holding_qty_npoadt1(&h[0]), 10);
}

#[test]
fn funds_formulas() {
    let l = json(fixture!("shoonya", "limits.json"));
    let s = funds_from(shoonya::config(), &l, &[]);
    assert_eq!(s.available_cash, 85000.0);
    assert_eq!(s.collateral, 2500.0);
    assert_eq!(s.utilised_debits, 20000.0);
    assert_eq!((s.m2m_realized, s.m2m_unrealized), (150.0, 34.0));
    let p = rows(fixture!("shoonya", "positions.json"));
    let f = funds_from(flattrade::config(), &l, &p);
    assert_eq!(f.collateral, 9999.0, "flattrade prefers collateral");
    assert_eq!(f.m2m_realized, 124.5);
    assert_eq!(f.m2m_unrealized, 34.0 + 1500.0);
}

// ---------------------------------------------------------------------------
// Order payloads and MPP
// ---------------------------------------------------------------------------

fn resolved(symbol: &str, exchange: &str, pricetype: &str, price: f64) -> ResolvedOrder {
    let req = OrderRequest {
        symbol: symbol.into(),
        exchange: exchange.into(),
        side: "BUY".into(),
        quantity: 10,
        price,
        order_type: pricetype.into(),
        product: "CNC".into(),
        validity: "DAY".into(),
        trigger_price: Some(0.0),
        disclosed_quantity: None,
        amo: false,
    };
    ResolvedOrder::resolve(&req, &shoonya_master()).unwrap()
}

#[test]
fn place_payload_per_member() {
    let o = resolved("M&M", "NSE", "LIMIT", 2900.5);
    let s = place_jdata(shoonya::config(), "U1", &o, "LMT", "2900.5");
    assert_eq!(
        s,
        json!({"uid":"U1","actid":"U1","exch":"NSE","tsym":"M%26M-EQ","qty":"10","prc":"2900.5",
               "trgprc":"0","dscqty":"0","prd":"C","trantype":"B","prctyp":"LMT",
               "mkt_protection":"0","ret":"DAY","ordersource":"API"})
    );
    let t = place_jdata(tradesmart::config(), "U1", &o, "LMT", "2900.5");
    assert!(t.get("mkt_protection").is_none());
    assert_eq!(t["remarks"], "openalgo");
}

#[test]
fn modify_payload_trigger_only_for_stops() {
    let sym = shoonya_master();
    let m = |pt: &str| {
        ResolvedModify::resolve(
            "26100300000001",
            &ModifyOrderRequest {
                symbol: "SBIN".into(),
                exchange: "NSE".into(),
                action: "BUY".into(),
                product: "CNC".into(),
                pricetype: pt.into(),
                quantity: 5,
                price: 810.0,
                trigger_price: 805.0,
                disclosed_quantity: 0,
            },
            &sym,
        )
        .unwrap()
    };
    let lim = modify_jdata(shoonya::config(), "U1", &m("LIMIT"));
    assert!(lim.get("trgprc").is_none());
    assert_eq!(lim["norenordno"], "26100300000001");
    assert_eq!(lim["tsym"], "SBIN-EQ");
    assert!(lim.get("actid").is_none());
    assert_eq!(
        modify_jdata(shoonya::config(), "U1", &m("SL"))["trgprc"],
        "805"
    );
    assert_eq!(modify_jdata(zebu::config(), "U1", &m("MARKET"))["prc"], "0");
    assert_eq!(
        modify_jdata(shoonya::config(), "U1", &m("MARKET"))["prc"],
        "810"
    );
}

fn mo(pricetype: PriceType, price: f64, trigger: f64) -> MppOrder<'static> {
    MppOrder {
        symbol: "SBIN",
        action: Action::Buy,
        pricetype,
        price,
        trigger,
    }
}

/// Web test/test_mpp_slab_instrument_type.py
/// `TestBrokerCallSite::test_flattrade_market_buy_reliance` (web #2388): a
/// MARKET BUY of RELIANCE at LTP 1339.7 goes as LMT 1346.4 (the 0.5%
/// equity slab), not 1353.1 (the 1% option slab its CE ending gave it).
#[test]
fn flattrade_prices_a_cash_symbol_ending_in_ce_as_equity() {
    let q = Some(MppQuote {
        ltp: 1339.7,
        tick: Some(0.1),
    });
    let m = MppOrder {
        symbol: "RELIANCE",
        ..mo(PriceType::Market, 0.0, 0.0)
    };
    assert_eq!(
        mpp_place(flattrade::config().mpp, &m, q, 0.1).unwrap(),
        ("LMT", "1346.4".into())
    );
}

#[test]
fn mpp_scopes() {
    let q = Some(MppQuote {
        ltp: 812.4,
        tick: Some(0.05),
    });
    // 812.4 * 1.005 = 816.462 -> 816.45 on a 0.05 tick.
    let m = mo(PriceType::Market, 0.0, 0.0);
    assert_eq!(
        mpp_place(MppScope::MarketAndStop, &m, q, 0.05).unwrap(),
        ("LMT", "816.45".into())
    );
    assert_eq!(
        mpp_place(MppScope::MarketAndStop, &m, None, 0.05).unwrap(),
        ("MKT", "0".into())
    );
    let slm = mo(PriceType::SlM, 0.0, 800.0);
    assert_eq!(
        mpp_place(MppScope::MarketAndStop, &slm, q, 0.05).unwrap().0,
        "SL-LMT"
    );
    // No quote: SL-LMT priced off the trigger, buffered by the master tick.
    assert_eq!(
        mpp_place(MppScope::MarketAndStop, &slm, None, 0.05).unwrap(),
        ("SL-LMT", "804".into())
    );
    assert_eq!(
        mpp_place(MppScope::MarketAndStop, &slm, None, 0.0).unwrap(),
        ("SL-LMT", "800".into())
    );
    // Zebu: MARKET only.
    assert_eq!(
        mpp_place(MppScope::MarketOnly, &slm, q, 0.05).unwrap(),
        ("SL-MKT", "0".into())
    );
    assert_eq!(
        mpp_place(MppScope::MarketOnly, &m, q, 0.05).unwrap().0,
        "LMT"
    );
    // Tradesmart: always converts, SL-M off the trigger.
    assert_eq!(
        mpp_place(MppScope::AlwaysConvert, &slm, q, 0.05).unwrap(),
        ("SL-LMT", "804".into())
    );
    assert_eq!(
        mpp_place(MppScope::AlwaysConvert, &m, None, 0.05).unwrap(),
        ("LMT", "0".into())
    );
    let lim = mo(PriceType::Limit, 811.0, 0.0);
    assert_eq!(
        mpp_place(MppScope::AlwaysConvert, &lim, q, 0.05).unwrap(),
        ("LMT", "811".into())
    );
    // Web #2052: a quote that is not a number refuses the order instead of
    // becoming its limit price.
    let inf = Some(MppQuote {
        ltp: f64::INFINITY,
        tick: Some(0.05),
    });
    assert!(mpp_place(MppScope::MarketAndStop, &m, inf, 0.05).is_err());
    assert!(mpp_margin(&m, inf).is_err());
    // Margin legs always convert.
    assert_eq!(mpp_margin(&m, None).unwrap(), ("LMT", "0".into()));
    assert_eq!(mpp_margin(&slm, None).unwrap(), ("SL-LMT", "800".into()));
    assert_eq!(mpp_margin(&m, q).unwrap().1, "816.45");
}

/// Web flattrade `margin_data._apply_mpp` (#2161): SL-M is protected off
/// its trigger, MARKET off the LTP, the tick comes from the quote or else
/// the master, and a leg with no positive price is refused, not sent at 0.
#[test]
fn trigger_first_margin_pricing() {
    let quote = |ltp: f64, tick: Option<f64>| Some(MppQuote { ltp, tick });
    let sell = |pricetype, price, trigger| MppOrder {
        action: Action::Sell,
        ..mo(pricetype, price, trigger)
    };
    let slm = mo(PriceType::SlM, 0.0, 800.0);
    // Off the trigger (800 * 1.005), not the LTP (810 * 1.005 = 814.05).
    assert_eq!(
        mpp_margin_trigger_first(&slm, quote(810.0, Some(0.05)), 0.05),
        Ok(("SL-LMT", "804".into()))
    );
    // A SELL stop stays below its trigger.
    assert_eq!(
        mpp_margin_trigger_first(&sell(PriceType::SlM, 0.0, 800.0), quote(810.0, None), 0.05),
        Ok(("SL-LMT", "796".into()))
    );
    // No trigger: the LTP.
    assert_eq!(
        mpp_margin_trigger_first(&mo(PriceType::SlM, 0.0, 0.0), quote(810.0, Some(0.05)), 0.0),
        Ok(("SL-LMT", "814.05".into()))
    );
    // The quote has no tick: the master's (paise would give 816.36).
    let m = mo(PriceType::Market, 0.0, 0.0);
    assert_eq!(
        mpp_margin_trigger_first(&m, quote(812.3, None), 0.05),
        Ok(("LMT", "816.35".into()))
    );
    // No tick anywhere: the LTP unprotected.
    assert_eq!(
        mpp_margin_trigger_first(&m, quote(812.3, None), 0.0),
        Ok(("LMT", "812.3".into()))
    );
    // The quote failed: the supplied price, or the trigger, unprotected.
    assert_eq!(
        mpp_margin_trigger_first(&mo(PriceType::Market, 805.0, 0.0), None, 0.05),
        Ok(("LMT", "805".into()))
    );
    assert_eq!(
        mpp_margin_trigger_first(&slm, None, 0.05),
        Ok(("SL-LMT", "800".into()))
    );
    // Nothing positive: refused with a reason a trader can act on.
    for q in [None, quote(0.0, Some(0.05))] {
        let e = mpp_margin_trigger_first(&m, q, 0.05).unwrap_err();
        assert!(
            e.starts_with("Could not get a live price for SBIN."),
            "{}",
            e
        );
    }
    assert!(mpp_margin_trigger_first(&mo(PriceType::SlM, 0.0, -5.0), None, 0.05).is_err());
    // Priced orders pass through.
    assert_eq!(
        mpp_margin_trigger_first(&mo(PriceType::Limit, 811.0, 0.0), None, 0.05),
        Ok(("LMT", "811".into()))
    );
    // The shoonya rule is unchanged: a MARKET leg without a quote goes at 0.
    assert_eq!(mpp_margin(&m, None).unwrap(), ("LMT", "0".into()));
}

/// Web shoonya `_repair_candles` (#2161) drops a bar with a NaN price.
#[test]
fn finite_prices_only() {
    let ok = Candle {
        open: 1.0,
        high: 2.0,
        low: 0.5,
        close: 1.5,
        ..Default::default()
    };
    assert!(has_finite_prices(&ok));
    for bad in [
        Candle {
            open: f64::NAN,
            ..ok
        },
        Candle {
            close: f64::INFINITY,
            ..ok
        },
    ] {
        assert!(!has_finite_prices(&bad));
    }
}

/// Web test/test_margin_2156.py (web #2156): Flattrade's GetBasketMargin
/// figures are account totals; the basket's own margin is
/// `marginusedtrade` less `/Limits` `marginused` (the issue's figures:
/// Flattrade's basket screen showed 178201.58 with "Include existing
/// margin" unticked).
#[test]
fn flattrade_reports_the_baskets_own_margin() {
    // test_flattrade_subtracts_margin_already_in_use
    let basket = json!({"stat":"Ok","marginused":"324330.00","marginusedtrade":"186778.30"});
    assert_eq!(own_basket_margin(&basket, 8576.72).unwrap(), 178201.58);
    // test_flattrade_with_nothing_in_use_reports_marginusedtrade
    let basket = json!({"stat":"Ok","marginused":"315753.18","marginusedtrade":"178201.58"});
    assert_eq!(own_basket_margin(&basket, 0.0).unwrap(), 178201.58);
    // test_flattrade_missing_post_trade_margin_is_an_error_not_naked_margin
    for basket in [
        json!({"stat":"Ok","marginused":"315753.18"}),
        json!({"stat":"Ok","marginused":"315753.18","marginusedtrade":""}),
    ] {
        let e = own_basket_margin(&basket, 0.0).unwrap_err();
        assert_eq!(
            e.client_message(),
            "Broker did not return the post-trade margin"
        );
    }
}

/// Web `test_flattrade_limits_without_marginused_means_zero_in_use` and
/// `test_flattrade_failed_limits_is_reported_as_unknown`.
#[test]
fn margin_in_use_is_read_from_limits() {
    assert_eq!(
        limits_margin_used(&json!({"stat":"Ok","cash":"500000.00"})),
        Some(0.0)
    );
    assert_eq!(
        limits_margin_used(&json!({"stat":"Ok","marginused":"8576.72"})),
        Some(8576.72)
    );
    assert_eq!(
        limits_margin_used(&json!({"stat":"Not_Ok","emsg":"Session Expired"})),
        None
    );
    assert_eq!(limits_margin_used(&Value::Null), None);
}

/// Web test/test_margin_2156.py
/// `test_flattrade_busy_limits_call_reaches_margin_service` (web #2439): a
/// `/Limits` read the data budget refuses before sending stays the busy
/// refusal (the margin service answers it as the web's busy result), never
/// a generic failure.
#[tokio::test]
async fn a_busy_limits_read_is_the_busy_refusal() {
    let app = axum::Router::new().fallback(|| async {
        axum::Json(serde_json::json!({"stat":"Ok","marginusedtrade":"186778.30"}))
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let host = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let cfg = flattrade::config();
    let mut b = NorenBroker::with_endpoints(
        cfg,
        shoonya_master(),
        NorenEndpoints::rebased(cfg, &host, "ws://127.0.0.1:1"),
    );
    // One data send a minute: GetBasketMargin takes it, and /Limits would
    // wait about a minute, past the queue bound.
    b.data_limiter = std::sync::Arc::new(transport::Limiter::new(Some(Window {
        per_second: 1,
        per_minute: 1,
    })));
    let leg = MarginLeg {
        key: QuoteKey::new("NSE", "SBIN"),
        action: Action::Buy,
        quantity: 1,
        product: Product::Cnc,
        pricetype: PriceType::Limit,
        price: 800.0,
        trigger_price: 0.0,
    };
    let e = b
        .calculate_margin(&AuthToken::new("U1:::tok"), &[leg])
        .await
        .unwrap_err();
    assert!(matches!(e, crate::error::AppError::Busy(_)), "{e:?}");
    server.abort();
}

#[test]
fn basket_margin_body_first_leg_flat() {
    let legs = vec![
        json!({"exch":"NFO","tsym":"A"}),
        json!({"exch":"NFO","tsym":"B"}),
    ];
    let b = basket_body("U1", legs).unwrap();
    assert_eq!(b["tsym"], "A");
    assert_eq!(b["uid"], "U1");
    assert_eq!(b["actid"], "U1");
    assert_eq!(b["basketlists"], json!([{"exch":"NFO","tsym":"B"}]));
    assert!(basket_body("U1", vec![]).is_none());
    assert_eq!(hooks::order_margin(&json!({"marginused":"7"})), Some(7.0));
    assert_eq!(
        hooks::cancel_message(&json!({"emsg":"x"})).as_deref(),
        Some("x")
    );
    assert_eq!(
        hooks::cancel_emsg(&json!({"emsg":"y","message":"z"})).as_deref(),
        Some("y")
    );
}

// ---------------------------------------------------------------------------
// Quotes and history
// ---------------------------------------------------------------------------

#[test]
fn quote_and_depth() {
    let v = json(fixture!("shoonya", "quote.json"));
    let key = QuoteKey::new("NSE", "SBIN");
    let q = to_quote(&key, &v);
    assert_eq!(
        (q.ltp, q.close, q.bid, q.ask, q.volume),
        (812.4, 808.0, 812.35, 812.45, 1234567)
    );
    assert_eq!((q.bid_qty, q.ask_qty), (100, 200));
    assert_eq!(q.change, 4.4);
    let d = to_depth(&key, &v, false);
    assert_eq!(d.bids.len(), 5);
    assert_eq!(d.asks[4].price, 812.65);
    assert_eq!(d.bids[0].orders, 3);
    assert_eq!(d.total_buy_qty, 600);
    assert_eq!(d.total_sell_qty, 1100);
    assert_eq!(d.oi, 0, "shoonya reports no depth OI");
    assert_eq!(to_depth(&key, &v, true).oi, 7);
    assert!(quote_matches(&v, "NSE", "3045"));
    assert!(!quote_matches(&v, "NSE", "26000"));
    assert!(!quote_matches(&v, "BSE", "3045"));
    assert!(quote_matches(&json!({"stat":"Ok"}), "NSE", "1"));
}

#[test]
fn candles_parse_repair_and_dedupe() {
    let raw = rows(fixture!("shoonya", "tpseries.json"));
    let mut c: Vec<Candle> = raw.iter().filter_map(parse_candle).collect();
    assert_eq!(c.len(), 3, "all-zero row skipped");
    c = sort_dedupe_last(c);
    assert_eq!(c[0].timestamp, 1790826300);
    c.iter_mut().for_each(repair);
    let bad = c.iter().find(|x| x.timestamp == 1790848200).unwrap();
    assert_eq!((bad.low, bad.high, bad.volume), (811.0, 813.0, 0));
    let eod = rows(fixture!("shoonya", "eod.json"));
    let d: Vec<Candle> = eod.iter().filter_map(parse_candle).collect();
    assert_eq!(d[0].timestamp, 1790726400);
    // No ssboe: DD-MON-YYYY at UTC midnight.
    assert_eq!(d[1].timestamp, 1790812800);
    assert_eq!(d[1].volume, 8000000);
    // IST wall clock when only `time` is present.
    let t = parse_candle(
        &json!({"time":"01-10-2026 09:15:00","into":"1","inth":"1","intl":"1","intc":"1"}),
    )
    .unwrap();
    assert_eq!(t.timestamp, 1790826300);
    let dup = sort_dedupe_last(vec![
        Candle {
            timestamp: 1,
            close: 1.0,
            ..Default::default()
        },
        Candle {
            timestamp: 1,
            close: 2.0,
            ..Default::default()
        },
    ]);
    assert_eq!((dup.len(), dup[0].close), (1, 2.0));
    assert_eq!(shoonya_history_window("1m"), 5 * 86400);
    assert_eq!(shoonya_history_window("D"), 730 * 86400);
}

/// Web flattrade `_candle_number` (#2198): missing, null, empty, unreadable,
/// NaN and infinite all read as no value.
#[test]
fn candle_numbers_reject_missing_and_non_finite_values() {
    let c = json!({
        "a": "12.5", "b": 7, "c": " 3 ", "n": null, "e": "", "x": "abc",
        "nan": "NaN", "lnan": "nan", "inf": "inf", "ninf": "-inf", "full": "Infinity",
        "obj": {}
    });
    assert_eq!(candle_number(&c, "a"), Some(12.5));
    assert_eq!(candle_number(&c, "b"), Some(7.0));
    assert_eq!(candle_number(&c, "c"), Some(3.0));
    for k in [
        "n", "e", "x", "nan", "lnan", "inf", "ninf", "full", "obj", "absent",
    ] {
        assert_eq!(candle_number(&c, k), None, "{}", k);
    }
}

/// Web #2198 (flattrade `get_history`): a candle with a missing or
/// non-finite price is skipped rather than charted at 0, while the lenient
/// parser the other members use reads the same rows as 0.
#[test]
fn strict_candles_skip_missing_prices() {
    let raw = rows(fixture!("flattrade", "tpseries.json"));
    let strict: Vec<Candle> = raw.iter().filter_map(parse_candle_strict).collect();
    let ts: Vec<i64> = strict.iter().map(|c| c.timestamp).collect();
    // 09:16 (null high), 09:17 (no low), 09:18 (NaN close) and the all-zero
    // 15:21 row are gone; the 09:14 pre-open bar stays for the history
    // service (web #2482).
    assert_eq!(
        ts,
        [1790826240, 1790826300, 1790826540, 1790848200],
        "strict rows"
    );
    assert_eq!(strict[2].volume, 0, "an infinite volume reads as 0");
    assert_eq!(strict[3].volume, -13357992, "floored in clean_intraday");
    let lenient: Vec<Candle> = raw.iter().filter_map(parse_candle).collect();
    assert_eq!(lenient.len(), 7);
    let null_high = lenient.iter().find(|c| c.timestamp == 1790826360).unwrap();
    assert_eq!(null_high.high, 0.0, "the lenient parser charts it at 0");
    // An EOD row with a missing low is skipped, so widening cannot keep a
    // 0 low (web: "a missing one became 0, which the EOD range widening
    // then kept as a real low").
    let eod = json!("{\"time\":\"30-SEP-2026\",\"into\":\"81000\",\"inth\":\"81500\",\"intc\":\"81650\",\"ssboe\":\"1790726400\",\"intv\":\"0\"}");
    assert!(parse_candle_strict(&eod).is_none());
    assert_eq!(parse_candle(&eod).unwrap().low, 0.0);
    // Strict keeps the desktop's `time` fallback when ssboe is unusable.
    let no_ssboe =
        json!({"time":"01-OCT-2026","into":"1","inth":"2","intl":"1","intc":"2","ssboe":"NaN"});
    assert_eq!(
        parse_candle_strict(&no_ssboe).unwrap().timestamp,
        1790812800
    );
}

/// Web #2198: intraday volume is floored at 0. The 09:14 pre-open bar
/// stays on every exchange: web #2482 replaced the fixed 09:15 drop with
/// the history service's fold from the market calendar.
#[test]
fn intraday_clean_up_floors_negative_volume_and_keeps_the_pre_open_bar() {
    let raw = rows(fixture!("flattrade", "tpseries.json"));
    let parsed: Vec<Candle> = raw.iter().filter_map(parse_candle_strict).collect();
    let mut c = parsed.clone();
    clean_intraday(&mut c);
    let ts: Vec<i64> = c.iter().map(|c| c.timestamp).collect();
    assert_eq!(ts, [1790826240, 1790826300, 1790826540, 1790848200]);
    assert!(c.iter().all(|c| c.volume >= 0));
    assert_eq!((c[1].volume, c[3].volume), (120000, 0));
}

/// Web #2482, #2570 and #3001: Flattrade's, TradeSmart's and Shoonya's
/// intraday bars include the pre-open, so the history service is told each
/// interval's bar length (its `intrv`, as the web reads
/// `int(self.timeframe_map[interval])`) and which bar holds the opening
/// price. TradeSmart's and Shoonya's bars at the close are folded into the
/// session, and Shoonya's on a holiday left out. Daily bars and Zebu's are
/// left alone.
#[test]
fn each_members_intraday_history_is_fitted_as_its_bars_need() {
    use DiscoveredPrice::{LastBar, LastTradedBar};
    let minutes = |interval: &str| match interval {
        "1m" => 1,
        "3m" => 3,
        "5m" => 5,
        "10m" => 10,
        "15m" => 15,
        "30m" => 30,
        "1h" => 60,
        "2h" => 120,
        "4h" => 240,
        other => panic!("no bar length for {other}"),
    };
    for (cfg, price, folds, holidays) in [
        (flattrade::config(), Some(LastBar), false, false),
        (tradesmart::config(), Some(LastBar), true, false),
        (shoonya::config(), Some(LastTradedBar), true, true),
        (zebu::config(), None, false, false),
    ] {
        for (interval, _) in cfg.timeframes.iter().filter(|(k, _)| *k != "D") {
            let what = format!("{} {interval}", cfg.id);
            let pre_open = price.map(|price| PreOpenBars {
                minutes: minutes(interval),
                price,
            });
            assert_eq!(data::pre_open(cfg, interval), pre_open, "{what}");
            assert_eq!(data::folds_after_close(cfg, interval), folds, "{what}");
            assert_eq!(data::drops_holiday_bars(cfg, interval), holidays, "{what}");
        }
        assert_eq!(data::pre_open(cfg, "D"), None, "{}", cfg.id);
        assert!(!data::folds_after_close(cfg, "D"), "{}", cfg.id);
        assert!(!data::drops_holiday_bars(cfg, "D"), "{}", cfg.id);
    }
    // Not an interval TradeSmart and Flattrade offer.
    assert_eq!(data::pre_open(tradesmart::config(), "4h"), None);
    assert_eq!(data::pre_open(flattrade::config(), "4h"), None);
}

// ---------------------------------------------------------------------------
// Feed
// ---------------------------------------------------------------------------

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

fn frame(name: &str) -> String {
    json(fixture!("shoonya", "feed.json"))[name].to_string()
}

fn text_of(m: &Message) -> Value {
    match m {
        Message::Text(t) => json(t),
        _ => panic!("text frame expected"),
    }
}

#[test]
fn feed_handshake_subscribe_and_heartbeat() {
    use crate::brokers::common::streaming::BrokerFeed;
    let mut f = NorenFeed::new(
        shoonya::config(),
        "wss://x/NorenWSAPI/",
        "U1",
        "tok",
        shoonya_master(),
    );
    assert!(f.awaits_auth_ack());
    let c = f.on_connected();
    assert_eq!(
        text_of(&c[0]),
        json!({"t":"a","uid":"U1","actid":"U1","source":"API","accesstoken":"tok"})
    );
    // The order subscription goes once per connection, after the login
    // ack, whether or not anything is subscribed.
    let after_ack = f.on_authenticated();
    assert_eq!(text_of(&after_ack[0]), json!({"t":"o","actid":"U1"}));
    let frames = f.subscribe_frames(&[
        sub("SBIN", "NSE", "3045", FeedMode::Quote),
        sub("NIFTY", "NSE_INDEX", "26000", FeedMode::Ltp),
        sub("NIFTY27OCT26FUT", "NFO", "54321", FeedMode::Depth),
    ]);
    assert_eq!(
        text_of(&frames[0]),
        json!({"t":"t","k":"NSE|3045#NSE|26000"})
    );
    assert_eq!(text_of(&frames[1]), json!({"t":"d","k":"NFO|54321"}));
    let again = f.subscribe_frames(&[sub("RELIANCE", "NSE", "2885", FeedMode::Ltp)]);
    assert_eq!(again.len(), 1);
    let many: Vec<FeedSubscription> = (0..250)
        .map(|n| sub(&format!("S{}", n), "NSE", &n.to_string(), FeedMode::Ltp))
        .collect();
    assert_eq!(f.subscribe_frames(&many).len(), 3, "100 scrips per frame");
    let (period, hb) = f.heartbeat().unwrap();
    assert_eq!(period.as_secs(), 30);
    assert_eq!(text_of(&hb), json!({"t":"h"}));
    // Tradesmart pushes order updates without asking.
    let mut t = NorenFeed::new(
        tradesmart::config(),
        "wss://x/",
        "U1",
        "tok",
        shoonya_master(),
    );
    t.on_connected();
    assert!(t.on_authenticated().is_empty());
    let tf = t.subscribe_frames(&[sub("SBIN", "NSE", "3045", FeedMode::Ltp)]);
    assert_eq!(tf.len(), 1);
    assert_eq!(text_of(&tf[0])["t"], "t");
}

#[test]
fn feed_parses_acks_ticks_depth_and_orders() {
    use crate::brokers::common::streaming::BrokerFeed;
    let mut f = NorenFeed::new(shoonya::config(), "wss://x/", "U1", "tok", shoonya_master());
    f.on_connected();
    assert_eq!(f.parse_text(&frame("ack_ok")), vec![FeedEvent::AuthOk]);
    assert!(matches!(
        f.parse_text(&frame("ack_bad"))[0],
        FeedEvent::AuthFailed(_)
    ));
    assert_eq!(
        f.parse_text(&frame("heartbeat_ack")),
        vec![FeedEvent::Heartbeat]
    );
    f.subscribe_frames(&[
        sub("SBIN", "NSE", "3045", FeedMode::Quote),
        sub("NIFTY", "NSE_INDEX", "26000", FeedMode::Ltp),
        sub("NIFTY27OCT26FUT", "NFO", "54321", FeedMode::Depth),
    ]);
    let ev = f.parse_text(&frame("touchline_snapshot"));
    let FeedEvent::Tick(t) = &ev[0] else { panic!() };
    assert_eq!(
        (t.symbol.as_str(), t.exchange.as_str(), t.mode),
        ("SBIN", "NSE", 2)
    );
    assert_eq!(
        (t.ltp, t.open, t.close, t.volume),
        (812.4, 809.0, 808.0, 1234567)
    );
    // FB-07: the trade time is Noren's ltt (10:04:59 IST on ft's day), not
    // the feed time ft, which goes out as the member's timestamp.
    assert_eq!(t.last_trade_time_ms, 1790829299000);
    assert_eq!(t.extras.exchange_time_ms, Some(1790837699000));
    assert_eq!(t.change, 4.4);
    assert_eq!(t.change_percent, 0.54);
    // Update overlays the snapshot; a zero open does not wipe it.
    let ev = f.parse_text(&frame("touchline_update"));
    let FeedEvent::Tick(t) = &ev[0] else { panic!() };
    assert_eq!(
        (t.ltp, t.open, t.high, t.volume),
        (812.9, 809.0, 815.0, 1234600)
    );
    // Index under its OpenAlgo exchange; a touchline packet is a quote
    // packet whatever the subscription's mode.
    let ev = f.parse_text(&frame("index_tick"));
    let FeedEvent::Tick(t) = &ev[0] else { panic!() };
    assert_eq!(
        (t.symbol.as_str(), t.exchange.as_str(), t.mode),
        ("NIFTY", "NSE_INDEX", 2)
    );
    // Depth.
    let ev = f.parse_text(&frame("depth_snapshot"));
    assert_eq!(ev.len(), 2);
    let FeedEvent::Depth(d) = &ev[1] else {
        panic!()
    };
    assert_eq!(d.buy[1].quantity, 150);
    assert_eq!(d.sell[4].price, 25080.5);
    assert_eq!(d.total_sell_quantity, 450);
    let FeedEvent::Tick(t) = &ev[0] else { panic!() };
    assert_eq!(t.oi, 9876525);
    let ev = f.parse_text(&frame("depth_update"));
    let FeedEvent::Depth(d) = &ev[1] else {
        panic!()
    };
    assert_eq!(
        (d.buy[0].price, d.buy[0].quantity, d.buy[1].quantity),
        (25080.9, 150, 150)
    );
    // Unknown scrip ignored.
    assert!(f.parse_text(&frame("unsubscribed")).is_empty());
    assert!(f.parse_text("not json").is_empty());
    // Order updates.
    let ev = f.parse_text(&frame("order_update"));
    let FeedEvent::OrderUpdate(u) = &ev[0] else {
        panic!()
    };
    assert_eq!(u.symbol, "NIFTY27OCT2625000PE");
    assert_eq!(
        (
            u.order_status.as_str(),
            u.pricetype.as_str(),
            u.product.as_str()
        ),
        ("trigger pending", "SL-M", "NRML")
    );
    assert_eq!(
        (u.action.as_str(), u.quantity, u.pending_quantity),
        ("SELL", 75, 75)
    );
    let ev = f.parse_text(&frame("order_rejected"));
    let FeedEvent::OrderUpdate(u) = &ev[0] else {
        panic!()
    };
    assert_eq!(u.orderid, "26100300000004");
    assert_eq!(
        (
            u.order_status.as_str(),
            u.product.as_str(),
            u.symbol.as_str()
        ),
        ("rejected", "CNC", "YESBANK")
    );
    assert_eq!(u.rejection_reason, "RMS:Margin Exceeds");
    // Unsubscribe drops the routing entry and the cached snapshot.
    assert_eq!(f.cached(), 3);
    let u = f.unsubscribe_frames(&[
        sub("SBIN", "NSE", "3045", FeedMode::Quote),
        sub("NIFTY27OCT26FUT", "NFO", "54321", FeedMode::Depth),
    ]);
    assert_eq!(text_of(&u[0]), json!({"t":"u","k":"NSE|3045"}));
    assert_eq!(text_of(&u[1]), json!({"t":"ud","k":"NFO|54321"}));
    assert_eq!(f.cached(), 1);
    assert!(f.parse_text(&frame("touchline_update")).is_empty());
    // Reconnect clears the cache.
    f.parse_text(&frame("index_tick"));
    f.on_connected();
    assert_eq!(f.cached(), 0);
}
