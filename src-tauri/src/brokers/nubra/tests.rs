//! Nubra mapping and master-contract tests against payloads built from the
//! web code (`broker/nubra/**`), and the fixtures the feed tests share. No
//! account data.

use super::auth::{mask_phone, normalize_totp, totp_candidates};
use super::mapping::{self, *};
use super::master_contract::{parse_indexes, parse_refdata};
use super::*;
use crate::brokers::common::mapping::{Action, Exchange, PriceType, Product, Validity};
use crate::brokers::common::symbols::{SymToken, SymbolResolver};
use serde_json::{json, Value};

macro_rules! fixture {
    ($name:literal) => {
        include_str!(concat!("../../../tests/fixtures/brokers/nubra/", $name))
    };
}

fn j(s: &str) -> Value {
    serde_json::from_str(s).unwrap()
}

/// A binary frame of `feed_frames.json`.
pub(super) fn hexframe(name: &str) -> Vec<u8> {
    let frames = j(fixture!("feed_frames.json"));
    hex::decode(frames[name].as_str().unwrap()).unwrap()
}

/// The master the fixtures resolve against (built by the parser itself).
pub(super) fn symbols() -> SymbolResolver {
    let mut rows = Vec::new();
    for f in [
        fixture!("refdata_nse.json"),
        fixture!("refdata_bse.json"),
        fixture!("refdata_mcx.json"),
    ] {
        let v = j(f);
        rows.extend(parse_refdata(v["refdata"].as_array().unwrap()));
    }
    rows.extend(parse_indexes(fixture!("indexes.csv")));
    let r = SymbolResolver::new();
    r.load(rows);
    r
}

fn row(symbol: &str, exchange: &str, token: &str) -> SymToken {
    symbols()
        .by_symbol(exchange, symbol)
        .unwrap_or_else(|| SymToken {
            symbol: symbol.into(),
            brsymbol: symbol.into(),
            name: symbol.into(),
            exchange: exchange.into(),
            brexchange: exchange.into(),
            token: token.into(),
            expiry: String::new(),
            strike: 0.0,
            lot_size: 1,
            instrument_type: "EQ".into(),
            tick_size: 0.05,
        })
}

fn order(pt: PriceType, action: Action, price: f64, trigger: f64) -> ResolvedOrder {
    ResolvedOrder {
        symbol: "RELIANCE".into(),
        exchange: Exchange::Nse,
        action,
        quantity: 1,
        price,
        trigger_price: trigger,
        pricetype: pt,
        product: Product::Mis,
        validity: Validity::Day,
        disclosed_quantity: 0,
        amo: false,
        instrument: row("RELIANCE", "NSE", "72329"),
    }
}

// ---------------------------------------------------------------------------
// Scalars and order payloads
// ---------------------------------------------------------------------------

#[test]
fn paise_and_strategy_tags() {
    assert_eq!(paise(1270.0), 127000);
    assert_eq!(paise(0.05), 5);
    assert_eq!(paise(f64::NAN), 0);
    assert_eq!(sanitize_strat_tag(None), "openalgo");
    assert_eq!(sanitize_strat_tag(Some("My Strategy_v2")), "my-strategy-v2");
    assert_eq!(sanitize_strat_tag(Some("__x__")), "x");
    assert_eq!(sanitize_strat_tag(Some("***")), "openalgo");
}

#[test]
fn enum_maps_match_the_web() {
    assert_eq!(delivery_type(Product::Cnc), "CNC");
    assert_eq!(delivery_type(Product::Nrml), "CNC");
    assert_eq!(delivery_type(Product::Mis), "IDAY");
    assert_eq!(product_from("IDAY"), "MIS");
    assert_eq!(product_from("cnc"), "CNC");
    assert_eq!(product_from(""), "MIS");
    assert_eq!(price_type(PriceType::Sl), "LIMIT");
    assert_eq!(price_type(PriceType::SlM), "MARKET");
    assert_eq!(validity_type(PriceType::Market), "IOC");
    assert_eq!(validity_type(PriceType::SlM), "IOC");
    assert_eq!(validity_type(PriceType::Limit), "DAY");
    assert_eq!(mapping::ref_id("72329"), Some(72329));
    assert_eq!(mapping::ref_id("NIFTY"), None);
    assert_eq!(mapping::ref_id(""), None);
}

#[test]
fn place_items_match_the_web_payload() {
    // web transform_data docstring example.
    let v = place_item(&order(PriceType::Limit, Action::Buy, 1270.0, 0.0), 72329);
    assert_eq!(
        v,
        json!({"refId": 72329, "qty": 1, "side": "BUY", "deliveryType": "IDAY",
               "priceType": "LIMIT", "validityType": "DAY", "isMultiLeg": false,
               "executionMode": "ENTRY", "entryPrice": 127000, "stratTags": ["openalgo"]})
    );
    let m = place_item(&order(PriceType::Market, Action::Sell, 0.0, 0.0), 72329);
    assert_eq!(m["priceType"], "MARKET");
    assert_eq!(m["validityType"], "IOC");
    assert!(m.get("entryPrice").is_none() && m.get("entryConfig").is_none());
    let sl = place_item(&order(PriceType::Sl, Action::Buy, 1270.0, 1260.0), 72329);
    assert_eq!(sl["entryPrice"], 127000);
    assert_eq!(
        sl["entryConfig"],
        json!({"triggers": {"ltp": {"atOrAbove": {"value": 126000}}}})
    );
    let slm = place_item(&order(PriceType::SlM, Action::Sell, 0.0, 1250.5), 72329);
    assert_eq!(slm["priceType"], "MARKET");
    assert_eq!(
        slm["entryConfig"],
        json!({"triggers": {"ltp": {"atOrBelow": {"value": 125050}}}})
    );
}

#[test]
fn modify_item_is_an_order_level_patch() {
    let m = ResolvedModify {
        order_id: "1001".into(),
        symbol: "RELIANCE".into(),
        exchange: Exchange::Nse,
        action: Action::Sell,
        product: Product::Cnc,
        pricetype: PriceType::Sl,
        quantity: 3,
        price: 100.5,
        trigger_price: 100.0,
        disclosed_quantity: 0,
        instrument: row("RELIANCE", "NSE", "72329"),
    };
    assert_eq!(
        modify_item(&m, 1001),
        json!({"orderId": 1001, "qty": 3, "deliveryType": "CNC", "priceType": "LIMIT",
               "validityType": "DAY", "executionMode": "ENTRY", "entryPrice": 10050,
               "entryConfig": {"triggers": {"ltp": {"atOrBelow": {"value": 10000}}}}})
    );
}

#[test]
fn exchange_folding() {
    assert_eq!(map_exchange("NSE", "OPT"), "NFO");
    assert_eq!(map_exchange("BSE", "FUT"), "BFO");
    assert_eq!(map_exchange("MCX", "FUT"), "MCX");
    assert_eq!(map_exchange("nse", "STOCK"), "NSE");
    assert_eq!(candidate_exchanges("NSE", ""), ["NFO", "NSE"]);
    assert_eq!(candidate_exchanges("NSE", "STOCK"), ["NSE"]);
    assert_eq!(candidate_exchanges("BSE", "OPT"), ["BFO"]);
    assert_eq!(candidate_exchanges("MCX", ""), ["MCX"]);
    assert!(candidate_exchanges("", "OPT").is_empty());
    let s = symbols();
    // ref id first, then broker symbol; NSE with no type probes NFO first.
    assert_eq!(
        resolve_instrument(&s, "NSE", "", "99999", ""),
        Some(("NIFTY27OCT2625000CE".into(), "NFO".into()))
    );
    assert_eq!(
        resolve_instrument(&s, "NSE", "STOCK", "", "RELIANCE"),
        Some(("RELIANCE".into(), "NSE".into()))
    );
    assert_eq!(resolve_instrument(&s, "NSE", "STOCK", "1", "NOPE"), None);
}

// ---------------------------------------------------------------------------
// Books
// ---------------------------------------------------------------------------

#[test]
fn order_book_is_normalised_from_buckets() {
    let book = order_book(&j(fixture!("orders.json")), &symbols());
    assert_eq!(book.len(), 6);
    let by = |id: &str| book.iter().find(|o| o.order_id == id).unwrap().clone();

    let o = by("1001");
    assert_eq!(
        (o.symbol.as_str(), o.exchange.as_str()),
        ("RELIANCE", "NSE")
    );
    assert_eq!(o.status, "open");
    assert_eq!(o.order_type, "LIMIT");
    assert_eq!(o.product, "MIS");
    assert_eq!(
        (o.quantity, o.filled_quantity, o.pending_quantity),
        (10, 4, 6)
    );
    assert_eq!(o.price, 1425.0);
    assert_eq!(o.average_price, 1424.5);
    assert_eq!(o.exchange_order_id.as_deref(), Some("1100000012345"));
    assert_eq!(o.order_timestamp, "2026-10-03 05:00:45");

    // Instrument on legs[0]; a working stop is "trigger pending".
    let o = by("1002");
    assert_eq!(
        (o.symbol.as_str(), o.exchange.as_str()),
        ("NIFTY27OCT2625000CE", "NFO")
    );
    assert_eq!(o.order_type, "SL-M");
    assert_eq!(o.status, "trigger pending");
    assert_eq!(o.trigger_price, 120.0);
    assert_eq!(o.side, "SELL");
    assert_eq!(o.order_timestamp, "2026-10-03 04:00:00");

    let o = by("1003");
    assert_eq!(
        (o.symbol.as_str(), o.exchange.as_str()),
        ("NIFTY27OCT26FUT", "NFO")
    );
    assert_eq!(o.status, "complete");
    assert_eq!(o.average_price, 25100.5);

    let o = by("1004");
    assert_eq!(
        (o.symbol.as_str(), o.exchange.as_str()),
        ("CRUDEOIL19OCT26FUT", "MCX")
    );
    assert_eq!(o.status, "rejected");

    // expired -> cancelled; unknown instrument keeps the broker symbol.
    let o = by("1005");
    assert_eq!(o.status, "cancelled");
    assert_eq!(
        (o.symbol.as_str(), o.exchange.as_str()),
        ("UNKNOWNCO", "NSE")
    );

    assert_eq!(by("1006").status, "open");
    assert!(order_book(&json!({"orders": {}}), &symbols()).is_empty());
    assert!(order_book(&json!({}), &symbols()).is_empty());
}

#[test]
fn trade_book_is_filled_orders() {
    let t = trade_book(&j(fixture!("orders.json")), &symbols());
    assert_eq!(t.len(), 2);
    let part = t.iter().find(|x| x.order_id == "1001").unwrap();
    assert_eq!(part.quantity, 4);
    assert_eq!(part.average_price, 1424.5);
    assert_eq!(part.trade_value, 5698.0);
    let full = t.iter().find(|x| x.order_id == "1003").unwrap();
    assert_eq!(
        (full.symbol.as_str(), full.product.as_str()),
        ("NIFTY27OCT26FUT", "CNC")
    );
    assert_eq!(full.timestamp, "2026-10-03 04:30:00");
}

#[test]
fn positions_use_live_and_documented_names() {
    let p = positions(&j(fixture!("positions.json")), &symbols());
    assert_eq!(p.len(), 3);
    assert_eq!(
        (p[0].symbol.as_str(), p[0].exchange.as_str()),
        ("RELIANCE", "NSE")
    );
    assert_eq!((p[0].quantity, p[0].product.as_str()), (10, "MIS"));
    assert_eq!(
        (p[0].average_price, p[0].ltp, p[0].pnl),
        (1424.5, 1426.5, 20.0)
    );
    assert_eq!(
        (p[1].symbol.as_str(), p[1].exchange.as_str(), p[1].quantity),
        ("NIFTY27OCT2625000CE", "NFO", -75)
    );
    assert_eq!(p[1].ltp, 110.0);
    assert_eq!(p[2].quantity, 0);
}

/// The second row is the web's own (`test_nubra_holdings.py`): the quantity
/// and the last price come from `qty` and `ltp`, the names Nubra sends.
#[test]
fn holdings_are_in_rupees() {
    let h = holdings(&j(fixture!("holdings.json")), &symbols());
    assert_eq!(h.len(), 2);
    assert_eq!(
        (h[0].symbol.as_str(), h[0].exchange.as_str()),
        ("RELIANCE", "NSE")
    );
    assert_eq!(h[0].product, "CNC");
    assert_eq!(
        (h[0].quantity, h[0].average_price, h[0].ltp),
        (5, 1200.0, 1426.5)
    );
    assert_eq!((h[0].pnl, h[0].pnl_percentage), (1132.5, 18.88));
    assert_eq!(h[0].close_price, 1430.1);

    let idea = &h[1];
    assert_eq!(
        (idea.quantity, idea.average_price, idea.ltp),
        (14, 13.76, 11.78)
    );
    assert_eq!(
        (idea.current_value, idea.pnl, idea.pnl_percentage),
        (164.92, -27.72, -14.39)
    );
    assert!(holdings(&json!({"portfolio": {}}), &symbols()).is_empty());
}

#[test]
fn funds_and_margin() {
    let f = mapping::funds(&j(fixture!("funds.json"))).unwrap();
    assert_eq!(f.available_cash, 100000.5);
    assert_eq!(f.collateral, 2000.0);
    assert_eq!(f.m2m_realized, -15.0);
    assert_eq!(f.m2m_unrealized, 12.5);
    assert_eq!(f.utilised_debits, 3500.0);
    assert!(mapping::funds(&json!({"message": "x"})).is_none());

    // Paise, like every other Nubra amount (web openalgo#2810).
    let m = mapping::margin(&j(fixture!("margin.json"))).unwrap();
    assert_eq!(m.total_margin_required, 1213.5);
    assert_eq!(m.span_margin, 1200.0);
    assert_eq!(m.exposure_margin, 0.0);
    let only_margin = mapping::margin(&json!({"marginInfo": {"totalMargin": 50}})).unwrap();
    assert_eq!(only_margin.total_margin_required, 0.5);
    assert_eq!(
        mapping::margin(&json!({"error": "Orders cannot be placed from this IP address"}))
            .unwrap_err(),
        "Orders cannot be placed from this IP address"
    );
}

#[test]
fn timestamps_format_like_the_web() {
    assert_eq!(
        format_timestamp(&json!("2026-06-22T05:00:45.054721358Z")),
        "2026-06-22 05:00:45"
    );
    assert_eq!(
        format_timestamp(&json!(1_000_000_000_000_000_000i64)),
        "2001-09-09 01:46:40"
    );
    assert_eq!(format_timestamp(&json!("garbage")), "garbage");
    assert_eq!(format_timestamp(&Value::Null), "");
}

// ---------------------------------------------------------------------------
// Master contract
// ---------------------------------------------------------------------------

#[test]
fn refdata_rows_follow_the_openalgo_format() {
    let s = symbols();
    let r = s.by_symbol("NSE", "RELIANCE").unwrap();
    assert_eq!(
        (r.token.as_str(), r.instrument_type.as_str()),
        ("72329", "EQ")
    );
    assert_eq!((r.expiry.as_str(), r.tick_size, r.lot_size), ("", 0.1, 1));

    let o = s.by_symbol("NFO", "NIFTY27OCT2625000CE").unwrap();
    assert_eq!(o.brsymbol, "NIFTY26OCT25000CE");
    assert_eq!((o.brexchange.as_str(), o.token.as_str()), ("NSE", "99999"));
    assert_eq!(
        (o.expiry.as_str(), o.strike, o.lot_size),
        ("27-OCT-26", 25000.0, 75)
    );
    assert_eq!(
        (o.name.as_str(), o.instrument_type.as_str()),
        ("NIFTY", "CE")
    );
    assert_eq!(o.tick_size, 0.05);

    // Fractional strike keeps its fraction.
    assert!(s.by_symbol("NFO", "NIFTY27OCT2625012.5PE").is_some());
    let f = s.by_symbol("NFO", "NIFTY27OCT26FUT").unwrap();
    assert_eq!((f.instrument_type.as_str(), f.strike), ("FUT", 0.0));
    // String expiry, BSE options fold to BFO.
    let b = s.by_symbol("BFO", "SENSEX30OCT2682000PE").unwrap();
    assert_eq!(b.brexchange, "BSE");
    assert!(s.by_symbol("BSE", "SBIN").is_some());
    let m = s.by_symbol("MCX", "CRUDEOIL19OCT26FUT").unwrap();
    assert_eq!(
        (m.exchange.as_str(), m.tick_size, m.lot_size),
        ("MCX", 1.0, 100)
    );
    assert_eq!(s.len(), 16);
}

#[test]
fn index_csv_is_renamed() {
    let rows = parse_indexes(fixture!("indexes.csv"));
    assert_eq!(rows.len(), 9);
    let find = |sym: &str| rows.iter().find(|r| r.symbol == sym).unwrap().clone();
    let n = find("NIFTY");
    assert_eq!(
        (n.exchange.as_str(), n.brexchange.as_str()),
        ("NSE_INDEX", "NSE")
    );
    assert_eq!((n.token.as_str(), n.brsymbol.as_str()), ("NIFTY", "NIFTY"));
    assert_eq!(
        (n.instrument_type.as_str(), n.tick_size, n.lot_size),
        ("EQ", 0.05, 0)
    );
    assert_eq!(find("INDIAVIX").brsymbol, "INDIA_VIX");
    // The token is the name Nubra lists, not the renamed symbol nor the feed
    // name (web openalgo#2928).
    let midcap = find("NIFTYMIDCAP100");
    assert_eq!(
        (midcap.token.as_str(), midcap.brsymbol.as_str()),
        ("NIFTYMIDCAP", "NIFTY MIDCAP 100")
    );
    assert_eq!(midcap.name, "Nifty Midcap 100");
    // Two indices, of which the web gives the second the first one's symbol.
    let listed = |symbol| (find(symbol).token, find(symbol).name);
    let low_volatility = ["NIFTY100LOWVOL30", "NIFTYLOWVOL50"].map(listed);
    assert_eq!(
        low_volatility,
        [
            ("NT100LOW30", "Nifty100 Low Volatility 30"),
            ("NIFTYLOWVOL", "Nifty Low Volatility 50"),
        ]
        .map(|(token, name)| (token.to_string(), name.to_string()))
    );
    assert_eq!(find("BSESENSEXNEXT50").exchange, "BSE_INDEX");
    assert_eq!(find("BSECAPITALGOODS").name, "BSE Capital Goods, Index");
    assert!(parse_indexes("A,B\n1,2\n").is_empty());
    assert!(parse_indexes("").is_empty());
}

/// Every renamed index is found by its OpenAlgo symbol, and only by the name it
/// is listed under.
#[test]
fn an_index_symbol_is_read_back_from_its_openalgo_symbol() {
    use super::market_data_v2::{identified, InstrumentId};
    use super::master_contract::INDEX_RENAMES;
    let names = |symbol: &str, token: &str| {
        let key = QuoteKey::new("NSE_INDEX", symbol);
        match identified(&key, token).unwrap().id {
            InstrumentId::Index(names) => names,
            other => panic!("not an index: {:?}", other),
        }
    };
    for (listed, symbol) in INDEX_RENAMES {
        let mut both = vec![*listed, *symbol];
        both.dedup();
        assert_eq!(names(symbol, listed), both);
    }
    assert_eq!(names("NIFTY", "NIFTY"), ["NIFTY"]);
    assert_eq!(names("NIFTY", ""), ["NIFTY"]);
    // The rows earlier versions stored for it are of the other index.
    for other in ["Nifty Low Vol 50", "NIFTYLOWVOL"] {
        assert_eq!(
            names("NIFTY100LOWVOL30", other),
            ["NT100LOW30", "NIFTY100LOWVOL30"]
        );
    }
}

// ---------------------------------------------------------------------------
// Identity and auth helpers
// ---------------------------------------------------------------------------

#[test]
fn totp_handling_matches_the_web() {
    assert_eq!(normalize_totp(" 12345 ").as_deref(), Some("012345"));
    assert_eq!(normalize_totp("123456").as_deref(), Some("123456"));
    assert_eq!(normalize_totp("1234567"), None);
    assert_eq!(normalize_totp("12a456"), None);
    assert_eq!(normalize_totp(""), None);
    assert_eq!(totp_candidates("123456"), [json!(123456)]);
    assert_eq!(totp_candidates("012345"), [json!(12345), json!("012345")]);
}

#[test]
fn phone_is_masked_like_the_web() {
    // web: f"{phone[:5]}***{phone[-2:]}" if len(phone) > 7 else "***"
    assert_eq!(mask_phone("9876543210"), "98765***10");
    assert_eq!(mask_phone("+919876543210"), "+9198***10");
    assert_eq!(mask_phone("12345678"), "12345***78");
    assert_eq!(mask_phone("1234567"), "***");
    assert_eq!(mask_phone(""), "***");
}

#[test]
fn identity_and_capabilities() {
    let b = NubraBroker::new(SymbolResolver::new());
    assert_eq!(b.id(), "nubra");
    assert_eq!(
        b.login_kind(),
        LoginKind::TwoStep {
            step1: &[],
            step2: &["otp"]
        }
    );
    assert!(!b.requires_totp());
    assert!(b.as_any().is_some_and(|a| a.is::<NubraBroker>()));
    assert!(!b.otp_pending());
    let c = b.capabilities();
    assert!(c.history && c.margin && c.streaming && !c.gtt);
    assert_eq!(c.depth_levels, &[5]);
    let keys: Vec<&str> = b.timeframe_map().iter().map(|(k, _)| *k).collect();
    assert_eq!(
        keys,
        ["1s", "1m", "2m", "3m", "5m", "15m", "30m", "1h", "D", "W", "M"]
    );
    assert_eq!(b.supported_exchanges().len(), 7);
    assert!(b.create_feed(&AuthToken::new("")).is_err());
    assert!(b.create_feed(&AuthToken::new("tok")).is_ok());
    assert!(b.create_order_feed(&AuthToken::new("")).is_err());
    assert!(b.create_order_feed(&AuthToken::new("tok")).is_ok());
}
