//! Web `test/test_fyers_lot_quantity.py` (openalgo#2929): Fyers counts
//! commodity (MCX) and currency (CDS) quantities in lots, OpenAlgo in
//! units. An order for one lot of CRUDEOIL, 100 units, was 100 lots at
//! Fyers. Every quantity is converted once on the way out and once on the
//! way in; prices, values and P&L are Fyers' own; the segments counted in
//! units go and come exactly as they did.

use super::*;
use crate::brokers::common::symbols::MasterStamp;

const CRUDE: &str = "CRUDEOIL19OCT26FUT";
const CRUDE_CALL: &str = "CRUDEOIL15OCT268650CE";
const USDINR: &str = "USDINR27OCT26FUT";

/// An order for `quantity` units, `disclosed` of them shown.
fn order(symbol: &str, exchange: &str, quantity: i32, disclosed: i32) -> ResolvedOrder {
    let req = OrderRequest {
        symbol: symbol.into(),
        exchange: exchange.into(),
        side: "BUY".into(),
        quantity,
        price: 9050.0,
        order_type: "LIMIT".into(),
        product: "NRML".into(),
        validity: "DAY".into(),
        trigger_price: None,
        disclosed_quantity: Some(disclosed),
        amo: false,
    };
    ResolvedOrder::resolve(&req, &master()).unwrap()
}

fn modify(symbol: &str, exchange: &str, quantity: i32) -> ResolvedModify {
    let m = ModifyOrderRequest {
        symbol: symbol.into(),
        exchange: exchange.into(),
        action: "BUY".into(),
        product: "NRML".into(),
        pricetype: "LIMIT".into(),
        quantity,
        price: 9050.0,
        trigger_price: 0.0,
        disclosed_quantity: 0,
    };
    ResolvedModify::resolve("26100300000003", &m, &master()).unwrap()
}

fn gtt_of(kind: GttTriggerType, symbol: &str, exchange: &str, quantity: i64) -> GttRequest {
    GttRequest {
        key: QuoteKey::new(exchange, symbol),
        product: Product::Nrml,
        quantity,
        ..gtt(kind, PriceType::Limit)
    }
}

fn margin_of(symbol: &str, exchange: &str, quantity: i64) -> Result<Option<Value>> {
    let leg = MarginLeg {
        key: QuoteKey::new(exchange, symbol),
        action: Action::Buy,
        quantity,
        product: Product::Nrml,
        pricetype: PriceType::Limit,
        price: 9050.0,
        trigger_price: 0.0,
    };
    margin_leg(&leg, &master())
}

fn row_of(symbol: &str, exchange: &str) -> SymToken {
    master().by_symbol(exchange, symbol).unwrap()
}

/// The master of `broker`, as a session loads it from disk.
fn stamped(broker: &str, rows: Vec<SymToken>) -> SymbolResolver {
    let r = SymbolResolver::new();
    r.load_master_if(
        MasterContract::new(rows),
        r.clear_generation(),
        MasterStamp {
            broker: broker.into(),
            stored_at: chrono::Utc::now(),
        },
    )
    .unwrap();
    r
}

/// The orders, modifies, GTT legs and margin legs of the contracts counted
/// in lots: `units` here, `lots` at Fyers.
#[test]
fn commodity_and_currency_quantities_go_out_in_lots() {
    for (symbol, exchange, units, lots) in [
        (CRUDE, "MCX", 100, 1),
        (CRUDE, "MCX", 300, 3),
        ("NATURALGAS27OCT26FUT", "MCX", 2500, 2),
        (CRUDE_CALL, "MCX", 200, 2),
        (USDINR, "CDS", 1000, 1),
        ("USDINR27OCT2683.25CE", "CDS", 5000, 5),
    ] {
        let what = format!("{} {} of {}", units, exchange, symbol);
        let sent = place_order_body(&order(symbol, exchange, units, units)).unwrap();
        assert_eq!(sent["qty"], lots, "{}", what);
        assert_eq!(sent["disclosedQty"], lots, "{}", what);
        // The price is per unit on both sides.
        assert_eq!(sent["limitPrice"], 9050.0, "{}", what);

        let sent = modify_order_body(&modify(symbol, exchange, units)).unwrap();
        assert_eq!(sent["qty"], lots, "modify: {}", what);

        let row = row_of(symbol, exchange);
        let single = gtt_of(GttTriggerType::Single, symbol, exchange, i64::from(units));
        let sent = place_body(&single, &row).unwrap();
        assert_eq!(sent["orderInfo"]["leg1"]["qty"], lots, "gtt: {}", what);
        let oco = gtt_of(GttTriggerType::Oco, symbol, exchange, i64::from(units));
        let sent = modify_body("25100300000001", &oco, &row).unwrap();
        assert_eq!(sent["orderInfo"]["leg1"]["qty"], lots, "oco: {}", what);
        assert_eq!(sent["orderInfo"]["leg2"]["qty"], lots, "oco: {}", what);

        let sent = margin_of(symbol, exchange, i64::from(units))
            .unwrap()
            .unwrap();
        assert_eq!(sent["qty"], lots, "margin: {}", what);
    }
}

/// A quantity that is whole lots is always units. A script that counted in
/// lots before gets no refusal for such a number: its 10 was ten lots of
/// CRUDEOILM, and is one now (docs/user/troubleshooting.md says so).
#[test]
fn an_old_count_of_lots_that_is_a_whole_lot_goes_out_as_one() {
    let mut o = order(CRUDE, "MCX", 10, 0);
    o.instrument.lot_size = 10;
    assert_eq!(place_order_body(&o).unwrap()["qty"], 1);
}

/// NSE, BSE, NFO and BFO go out as they are, whatever the lot size; a
/// quantity that is no whole lot is the exchange's to refuse, as before.
#[test]
fn the_other_segments_go_out_in_units_as_before() {
    for (symbol, exchange, units) in [
        ("SBIN", "NSE", 7),
        ("SBIN", "BSE", 7),
        ("NIFTY27OCT26FUT", "NFO", 65),
        ("NIFTY27OCT26FUT", "NFO", 70),
        ("SENSEX03NOV2682000CE", "BFO", 20),
    ] {
        let what = format!("{} {}", exchange, symbol);
        let sent = place_order_body(&order(symbol, exchange, units, 5)).unwrap();
        assert_eq!(
            (&sent["qty"], &sent["disclosedQty"]),
            (&json!(units), &json!(5)),
            "{}",
            what
        );
        let sent = modify_order_body(&modify(symbol, exchange, units)).unwrap();
        assert_eq!(sent["qty"], units, "modify: {}", what);
        let req = gtt_of(GttTriggerType::Oco, symbol, exchange, i64::from(units));
        let sent = place_body(&req, &row_of(symbol, exchange)).unwrap();
        assert_eq!(sent["orderInfo"]["leg2"]["qty"], units, "gtt: {}", what);
        let sent = margin_of(symbol, exchange, i64::from(units))
            .unwrap()
            .unwrap();
        assert_eq!(sent["qty"], units, "margin: {}", what);
    }
}

fn refusal<T: std::fmt::Debug>(r: Result<T>) -> String {
    match r {
        Err(AppError::Validation(m)) => m,
        other => panic!("must be refused before anything is sent: {:?}", other),
    }
}

#[test]
fn a_part_of_a_lot_is_refused_and_names_the_lot() {
    let said = refusal(place_order_body(&order(CRUDE, "MCX", 1, 0)));
    assert_eq!(
        said,
        "Quantity 1 is not a whole number of lots of CRUDEOIL19OCT26FUT. One lot is 100, so send 100 for one lot or 200 for two. This was not sent to Fyers."
    );
    let said = refusal(place_order_body(&order(CRUDE, "MCX", 200, 50)));
    assert!(
        said.starts_with("Disclosed quantity 50 is not a whole number of lots"),
        "{}",
        said
    );
    let said = refusal(modify_order_body(&modify(USDINR, "CDS", 1500)));
    assert!(said.contains("One lot is 1000,"), "{}", said);
    let row = row_of(CRUDE, "MCX");
    let req = gtt_of(GttTriggerType::Oco, CRUDE, "MCX", 150);
    refusal(place_body(&req, &row));
    refusal(modify_body("25100300000001", &req, &row));
    refusal(margin_of(CRUDE, "MCX", 150));
}

#[test]
fn an_order_whose_lot_size_is_not_known_is_refused() {
    let mut o = order(CRUDE, "MCX", 100, 0);
    for lot in [0, -1] {
        o.instrument.lot_size = lot;
        let said = refusal(place_order_body(&o));
        assert!(
            said.starts_with("The lot size of CRUDEOIL19OCT26FUT is not known"),
            "{}",
            said
        );
        assert!(said.contains("This was not sent to Fyers."), "{}", said);
        assert!(
            said.contains("Download the master contract again"),
            "{}",
            said
        );
    }
}

/// One lot of the order, trade, position and GTT books is the contract's
/// units; a fill reads like the order it belongs to.
#[test]
fn the_books_show_lots_as_units() {
    let r = master();
    let v = json!({"orderBook": [
        {"id": "1", "symbol": "MCX:CRUDEOIL26OCTFUT", "exchange": 11, "segment": 20, "side": 1,
         "type": 1, "status": 6, "qty": 5, "filledQty": 2, "remainingQuantity": 3,
         "limitPrice": 9050, "tradedPrice": 9049.5, "productType": "MARGIN"},
        {"id": "2", "symbol": "NSE:USDINR26OCTFUT", "exchange": 10, "segment": 12, "side": -1,
         "type": 2, "status": 2, "qty": 3, "filledQty": 3, "tradedPrice": 95.7425,
         "productType": "INTRADAY"},
        // Working, with nothing said of what remains.
        {"id": "3", "symbol": "MCX:CRUDEOIL26OCT8650CE", "exchange": 11, "segment": 20, "side": 1,
         "type": 4, "status": 4, "qty": 4, "filledQty": 1, "productType": "MARGIN"},
    ]});
    let o = map_orders(rows_of(&v, "orderBook"), &r).unwrap();
    let counts = |o: &Order| (o.quantity, o.filled_quantity, o.pending_quantity);
    assert_eq!(counts(&o[0]), (500, 200, 300));
    assert_eq!((o[0].price, o[0].average_price), (9050.0, 9049.5));
    assert_eq!(
        (o[1].symbol.as_str(), o[1].exchange.as_str()),
        (USDINR, "CDS")
    );
    assert_eq!(counts(&o[1]), (3000, 3000, 0));
    assert_eq!(o[1].average_price, 95.7425);
    assert_eq!(counts(&o[2]), (400, 100, 300));

    let v = json!({"tradeBook": [
        {"symbol": "MCX:CRUDEOIL26OCTFUT", "exchange": 11, "segment": 20, "side": 1,
         "tradedQty": 2, "tradePrice": 9049.5, "tradeValue": 1_809_900.0, "orderNumber": "1"},
        {"symbol": "NSE:USDINR26OCTFUT", "exchange": 10, "segment": 12, "side": -1,
         "tradedQty": 3, "tradePrice": 95.7425, "tradeValue": 287_227.5, "orderNumber": "2"},
    ]});
    let t = map_trades(rows_of(&v, "tradeBook"), &r).unwrap();
    let figures = |t: &Trade| (t.quantity, t.average_price, t.trade_value);
    assert_eq!(figures(&t[0]), (200, 9049.5, 1_809_900.0));
    assert_eq!(figures(&t[1]), (3000, 95.7425, 287_227.5));

    let v = json!({"orderBook": [
        {"id": "9", "symbol": "MCX:CRUDEOIL26OCTFUT", "exchange": 11, "segment": 20,
         "ord_status": 6, "tran_side": -1, "product_type": "MARGIN", "gtt_oco_ind": 2,
         "qty": 2, "price_limit": 9200, "price_trigger": 9190,
         "qty2": 1, "price2_limit": 8900, "price2_trigger": 8910},
    ]});
    let g = map_gtt_book(&v, &r).unwrap();
    // Fyers lists the target first; the book is low to high by trigger, each
    // leg with its own trigger, price and lots (openalgo#2940).
    let leg = |n: usize| {
        let leg = &g[0].legs[n];
        (g[0].trigger_prices[n], leg.price, leg.quantity)
    };
    assert_eq!(leg(0), (8910.0, 8900.0, 100));
    assert_eq!(leg(1), (9190.0, 9200.0, 200));
}

/// The sell side is a real position as Fyers reported it (thread 19390 of
/// its community forum, July 2023: a short lot of a NATURALGAS put); the
/// contract is one of the test master's, and the buy side, which was
/// garbage in that answer, is 0. The quantities are lots; the values and the
/// P&L are already in rupees for 1250 units and stay as they are.
#[test]
fn a_position_is_shown_in_units_with_fyers_own_values() {
    let v = json!({"netPositions": [
        {"symbol": "MCX:NATURALGAS26OCTFUT", "exchange": 11, "segment": 20,
         "productType": "MARGIN", "netQty": -1, "netAvg": 4.65, "ltp": 4.95,
         "buyQty": 0, "buyVal": 0, "sellQty": 1, "sellAvg": 4.65, "sellVal": 5812.5,
         "cfBuyQty": 0, "cfSellQty": 1, "qtyMulti_com": 1250,
         "realized_profit": 0, "unrealized_profit": -375.0, "pl": -375.0},
    ]});
    let raw: Vec<FyersPosition> = rows_of(&v, "netPositions");
    let p = &map_positions(raw.clone(), &master()).unwrap()[0];
    assert_eq!((p.quantity, p.overnight_quantity), (-1250, -1250));
    assert_eq!((p.buy_quantity, p.sell_quantity), (0, 1250));
    assert_eq!((p.average_price, p.ltp), (4.65, 4.95));
    assert_eq!(
        (p.pnl, p.unrealized_pnl, p.sell_value),
        (-375.0, -375.0, 5812.5)
    );
    // The units now explain Fyers' figures: price times quantity.
    assert!((f64::from(p.quantity) * (p.ltp - p.average_price) - p.pnl).abs() < 1e-6);
    assert!((f64::from(p.sell_quantity) * p.average_price - p.sell_value).abs() < 1e-6);
    // The funds page adds up the P&L as it comes.
    assert_eq!(m2m(&raw), (0.0, -375.0));
}

/// Books of the other segments read as they did.
#[test]
fn the_other_segments_come_back_as_they_are() {
    let r = master();
    let row = |symbol: &str, exchange: i64, segment: i64| {
        json!({"symbol": symbol, "exchange": exchange, "segment": segment, "side": 1, "status": 6,
               "qty": 130, "filledQty": 65, "remainingQuantity": 65,
               "tradedQty": 65, "netQty": 65, "buyQty": 130, "sellQty": 65})
    };
    let listed = json!([
        row("NSE:SBIN-EQ", 10, 10),
        row("BSE:SBIN-A", 12, 10),
        row("NSE:NIFTY26OCTFUT", 10, 11),
        row("BSE:SENSEX26N0382000CE", 12, 11),
    ]);
    let v = json!({"orderBook": listed, "tradeBook": listed, "netPositions": listed});
    for o in map_orders(rows_of(&v, "orderBook"), &r).unwrap() {
        let counts = (o.quantity, o.filled_quantity, o.pending_quantity);
        assert_eq!(counts, (130, 65, 65), "{}", o.exchange);
    }
    for t in map_trades(rows_of(&v, "tradeBook"), &r).unwrap() {
        assert_eq!(t.quantity, 65, "{}", t.exchange);
    }
    for p in map_positions(rows_of(&v, "netPositions"), &r).unwrap() {
        let counts = (p.quantity, p.buy_quantity, p.sell_quantity);
        assert_eq!(counts, (65, 130, 65), "{}", p.exchange);
    }
}

/// An order update on the socket counts like the order book.
#[test]
fn an_order_update_is_in_units() {
    let text = |symbol: &str, exchange: i64, segment: i64| {
        json!({"orders": {"id": "1", "symbol": symbol, "exchange": exchange, "segment": segment,
               "qty": 5, "qty_filled": 2, "ord_type": 1, "tran_side": 1, "org_ord_status": 6,
               "price_limit": 9050.0, "price_traded": 9049.5}, "s": "ok"})
        .to_string()
    };
    let counts = |symbol: &str, exchange: i64, segment: i64| {
        let u = parse_order_update(&text(symbol, exchange, segment), &master()).unwrap();
        assert_eq!((u.price, u.average_price), (9050.0, 9049.5));
        (u.quantity, u.filled_quantity, u.pending_quantity)
    };
    assert_eq!(counts("MCX:CRUDEOIL26OCTFUT", 11, 20), (500, 200, 300));
    assert_eq!(counts("NSE:USDINR26OCTFUT", 10, 12), (5000, 2000, 3000));
    assert_eq!(counts("NSE:NIFTY26OCTFUT", 10, 11), (5, 2, 3));
    assert_eq!(counts("NSE:SBIN-EQ", 10, 10), (5, 2, 3));
}

/// Fyers' documents do not say what a fill counts. Should it ever come in
/// units, one lot would be recorded as a hundred, and a strategy's exit
/// would sell a hundred lots to close one. A fill that is more than the
/// order and whole lots of it as units is therefore not read at all.
#[test]
fn a_fill_that_looks_like_units_is_not_counted_as_lots() {
    let r = master();
    let row = |symbol: &str, exchange: i64, segment: i64, (qty, filled): (i64, i64)| {
        json!({"id": "26100300000012", "symbol": symbol, "exchange": exchange,
               "segment": segment, "side": 1, "type": 2, "status": 2, "org_ord_status": 2,
               "qty": qty, "filledQty": filled, "productType": "MARGIN"})
    };
    let book = |o: &Value| {
        let v = json!({ "orderBook": [o] });
        map_orders(rows_of(&v, "orderBook"), &r)
    };
    let update = |o: &Value| parse_order_update(&json!({"orders": o, "s": "ok"}).to_string(), &r);

    let crude = "MCX:CRUDEOIL26OCTFUT";
    for (symbol, exchange, segment, sizes) in [
        (crude, 11, 20, (1, 100)),
        (crude, 11, 20, (5, 200)),
        ("NSE:USDINR26OCTFUT", 10, 12, (3, 3000)),
    ] {
        let o = row(symbol, exchange, segment, sizes);
        let said = book(&o).unwrap_err().client_message();
        assert!(
            said.starts_with("Fyers reports more filled on order 26100300000012 ("),
            "{}",
            said
        );
        assert!(said.contains("in the Fyers app"), "{}", said);
        assert!(update(&o).is_none(), "{} {:?}", symbol, sizes);
    }
    // Read as before: a full fill, a fill above "the original order qty" of
    // an order that was made larger, and the segments counted in units.
    for (symbol, exchange, segment, sizes, filled) in [
        (crude, 11, 20, (100, 100), 10_000),
        (crude, 11, 20, (1, 3), 300),
        // As units these would be two lots of an order for one.
        (crude, 11, 20, (1, 200), 20_000),
        ("NSE:NIFTY26OCTFUT", 10, 11, (65, 130), 130),
        ("NSE:SBIN-EQ", 10, 10, (1, 100), 100),
    ] {
        let o = row(symbol, exchange, segment, sizes);
        assert_eq!(book(&o).unwrap()[0].filled_quantity, filled, "{}", symbol);
        let u = update(&o).unwrap();
        assert_eq!(u.filled_quantity, i64::from(filled), "{}", symbol);
    }
}

/// One commodity and one share, as each book lists them.
fn mixed_book(commodity: &str) -> Value {
    json!({"orderBook": [
        {"id": "1", "symbol": commodity, "exchange": 11, "segment": 20, "side": 1, "status": 6,
         "qty": 2, "filledQty": 1, "ord_status": 6, "netQty": 2, "tradedQty": 2},
        {"id": "2", "symbol": "NSE:SBIN-EQ", "exchange": 10, "segment": 10, "side": 1, "status": 6,
         "qty": 7, "filledQty": 0, "ord_status": 6, "netQty": 7, "tradedQty": 7},
    ]})
}

/// As on the web: a contract Fyers' master does not list keeps the number
/// Fyers sent, beside the Fyers symbol, and the rest of the book is shown.
#[test]
fn a_contract_the_master_does_not_list_keeps_fyers_number() {
    let v = mixed_book("MCX:SILVER26DECFUT");
    for r in [master(), stamped("fyers", rows())] {
        let o = map_orders(rows_of(&v, "orderBook"), &r).unwrap();
        assert_eq!(
            (o[0].symbol.as_str(), o[0].quantity),
            ("MCX:SILVER26DECFUT", 2)
        );
        assert_eq!((o[1].symbol.as_str(), o[1].quantity), ("SBIN", 7));
    }
}

/// Before Fyers' symbols are loaded (a start, a change of broker) a book
/// with a commodity in it is not read at all: one lot would look like one
/// unit, and an order's fill would be recorded wrong. A book without one
/// is shown as before.
#[test]
fn before_the_master_is_loaded_a_lot_is_never_shown_as_a_unit() {
    let v = mixed_book("MCX:CRUDEOIL26OCTFUT");
    let update = json!({"orders": {"id": "1", "symbol": "MCX:CRUDEOIL26OCTFUT", "exchange": 11,
        "segment": 20, "qty": 2, "qty_filled": 2, "org_ord_status": 2}, "s": "ok"})
    .to_string();
    let other = stamped("zerodha", vec![row_of("SBIN", "NSE")]);
    for r in [SymbolResolver::new(), other] {
        let said = |e: AppError| {
            let m = e.client_message();
            assert!(m.contains("not loaded Fyers' symbol list yet"), "{}", m);
        };
        said(map_orders(rows_of(&v, "orderBook"), &r).unwrap_err());
        said(map_trades(rows_of(&v, "orderBook"), &r).unwrap_err());
        said(map_positions(rows_of(&v, "orderBook"), &r).unwrap_err());
        said(map_gtt_book(&v, &r).unwrap_err());
        assert!(parse_order_update(&update, &r).is_none());
        let mut shares = rows_of::<FyersOrder>(&v, "orderBook");
        shares.remove(0);
        assert_eq!(map_orders(shares, &r).unwrap()[0].quantity, 7);
    }
    let o = map_orders(rows_of(&v, "orderBook"), &stamped("fyers", rows())).unwrap();
    assert_eq!((o[0].quantity, o[0].filled_quantity), (200, 100));
    let u = parse_order_update(&update, &stamped("fyers", rows())).unwrap();
    assert_eq!(u.filled_quantity, 200);
}

/// The list can be loaded at any moment of a read. Whichever list the read
/// sees, one lot is a lot or not known: never one unit, which is what the
/// lot of the empty list beside the arrival of the new one gave.
#[test]
fn a_list_loaded_during_the_read_never_makes_a_lot_a_unit() {
    let r = SymbolResolver::new();
    let row = row_of(CRUDE, "MCX");
    let read_all = std::sync::atomic::AtomicBool::new(false);
    let wrong = std::thread::scope(|s| {
        s.spawn(|| {
            while !read_all.load(std::sync::atomic::Ordering::SeqCst) {
                r.clear();
                r.load(vec![row.clone()]);
            }
        });
        let wrong = (0..300_000)
            .map(|_| lots::units_each("MCX", "MCX:CRUDEOIL26OCTFUT", &r))
            .find(|units| !matches!(units, None | Some(100)));
        read_all.store(true, std::sync::atomic::Ordering::SeqCst);
        wrong
    });
    assert_eq!(wrong, None, "one lot of 100 was read as this many units");
}
