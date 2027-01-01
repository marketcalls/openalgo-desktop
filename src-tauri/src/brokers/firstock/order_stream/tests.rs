//! Order updates (web `test/test_firstock_order_adapter.py`, openalgo#3009).
//! The frames are the samples of Firstock's order-feed document, with the
//! Noren fill fields it does not list.

use super::*;
use crate::brokers::common::streaming::OrderFeed;
use crate::brokers::firstock::testkit::{auth, row, Fake, Reply};
use crate::brokers::Broker;
use serde_json::json;

const ORDER: &str = "25042400010260";

fn frame(changes: Value) -> Value {
    let mut f = json!({
        "tsym": "VIKASLIFE-EQ", "rejreason": " ", "prcftr": "1.000000", "pcode": "C",
        "trantype": "B", "token": "9931", "prctyp": "MKT", "ret": "DAY", "pp": "2",
        "ti": "0.01", "remarks": "", "norenordno": ORDER, "mult": "1", "uid": "AB1234",
        "exch": "NSE", "status": "ORDER ACK", "reporttype": "NewAck", "tm": "1745483337",
        "ls": "1", "actid": "AB1234", "qty": "1", "prc": "0.00",
    });
    for (k, v) in changes.as_object().unwrap() {
        f[k] = v.clone();
    }
    f
}

fn feed() -> FirstockOrderFeed {
    let symbols = SymbolResolver::new();
    symbols.load(vec![row("NSE", "VIKASLIFE", "VIKASLIFE-EQ", "9931")]);
    let b = FirstockBroker::with_urls(symbols, "http://127.0.0.1:1", "wss://firstock.test/V2/ws");
    FirstockOrderFeed::new(&b, &auth()).unwrap()
}

fn events(text: &str) -> Vec<FeedEvent> {
    feed().parse(&Message::Text(text.into()))
}

/// The update an order frame with these changes gives.
fn update(changes: Value) -> OrderUpdate {
    match events(&frame(changes).to_string()).as_slice() {
        [FeedEvent::OrderUpdate(u)] => u.clone(),
        other => panic!("no order update: {other:?}"),
    }
}

/// web test_doc_ack_frame_maps_to_openalgo_vocabulary and
/// test_fields_the_doc_does_not_list_are_left_out: the pushed frame carries 0
/// for what Firstock did not send, on the web too.
#[test]
fn the_documented_frame_maps_to_openalgo_words() {
    let expected = OrderUpdate {
        orderid: ORDER.into(),
        symbol: "VIKASLIFE".into(),
        exchange: "NSE".into(),
        action: "BUY".into(),
        pricetype: "MARKET".into(),
        product: "CNC".into(),
        order_status: "open".into(),
        quantity: 1,
        ..Default::default()
    };
    assert_eq!(update(json!({})), expected);
    let bytes = frame(json!({})).to_string().into_bytes();
    let binary = feed().parse(&Message::Binary(bytes));
    assert_eq!(binary, [FeedEvent::OrderUpdate(expected)]);
}

/// web test_noren_fill_fields_are_read_when_present.
#[test]
fn the_noren_fill_fields_are_read_when_present() {
    let u = update(json!({
        "status": "COMPLETE", "qty": "10", "fillshares": "4", "avgprc": "101.5",
        "prc": "102", "trgprc": "101",
    }));
    assert_eq!(u.order_status, "complete");
    let quantities = (u.quantity, u.filled_quantity, u.pending_quantity);
    assert_eq!(quantities, (10, 4, 6));
    let prices = (u.average_price, u.price, u.trigger_price);
    assert_eq!(prices, (101.5, 102.0, 101.0));
}

/// web test_an_unreadable_number_is_left_out_and_the_update_still_arrives.
#[test]
fn an_unreadable_number_does_not_lose_the_update() {
    for unread in [
        json!(""),
        json!("-"),
        json!("NaN"),
        json!("inf"),
        json!(null),
    ] {
        let u = update(json!({"qty": "10", "avgprc": unread, "fillshares": unread}));
        let read = (u.quantity, u.filled_quantity, u.pending_quantity);
        assert_eq!(read, (10, 0, 0), "{unread}");
        assert_eq!(u.average_price, 0.0, "{unread}");
    }
}

/// web test_status_mapping.
#[test]
fn statuses_are_openalgos() {
    for (raw, expected) in [
        ("ORDER ACK", "open"),
        ("ORDER PENDING", "open"),
        ("OPEN", "open"),
        ("PENDING", "open"),
        ("AMO OPEN", "open"),
        ("AMO MODIFIED", "open"),
        ("TRIGGER_PENDING", "trigger pending"),
        ("COMPLETE", "complete"),
        ("REJECTED", "rejected"),
        ("CANCELED", "cancelled"),
        ("CANCELLED", "cancelled"),
        ("AMO CANCELED", "cancelled"),
        ("SOMETHING NEW", "something new"),
    ] {
        assert_eq!(update(json!({"status": raw})).order_status, expected);
    }
}

/// web test_rejection_reason_only_on_rejected and
/// test_a_real_margin_rejection_carries_its_reason.
#[test]
fn only_a_rejected_order_has_a_reason() {
    let reason = "RED:Margin Shortfall:INR 14.74 Available:INR 1.00 [ONLINE]";
    let said = format!(" {reason} ");
    let rejected = update(json!({"status": "REJECTED", "prctyp": "LMT", "rejreason": said}));
    assert_eq!(rejected.rejection_reason, reason);
    let open = update(json!({"status": "OPEN", "rejreason": "x"}));
    assert_eq!(open.rejection_reason, "");
}

/// web test_product_mirrors_the_order_book, test_pricetype and test_sell_side.
#[test]
fn product_price_type_and_side_are_the_order_books() {
    for (code, exchange, expected) in [
        ("C", "NSE", "CNC"),
        ("I", "NFO", "MIS"),
        ("M", "NFO", "NRML"),
        ("M", "NSE", "M"),
    ] {
        let u = update(json!({"pcode": code, "exch": exchange}));
        assert_eq!(u.product, expected);
    }
    // The market's own Noren name, where Firstock sends that one.
    let u = update(json!({"pcode": "", "prd": "I"}));
    assert_eq!(u.product, "MIS");
    for (code, expected) in [
        ("LMT", "LIMIT"),
        ("MKT", "MARKET"),
        ("SL-LMT", "SL"),
        ("SL_MKT", "SL-M"),
    ] {
        assert_eq!(update(json!({"prctyp": code})).pricetype, expected);
    }
    assert_eq!(update(json!({"trantype": "S"})).action, "SELL");
}

/// web test_non_order_frames_are_ignored, test_garbage_is_ignored and
/// test_auth_failure_stands_the_adapter_down.
#[test]
fn only_a_refused_sign_in_ends_the_feed() {
    let accepted = r#"{"status":"success","message":"Authentication successful"}"#;
    assert_eq!(events(accepted), [FeedEvent::AuthOk]);
    for other in [
        r#"{"brkname":"FIRSTOCK","netqty":"1","child_orders":[]}"#,
        r#"{"NSE:26000":{"c_symbol":"26000","i_last_traded_price":1}}"#,
        "not json",
        "[1, 2]",
    ] {
        assert!(events(other).is_empty(), "{other}");
    }
    for refused in [
        r#"{"status":"failed","message":"unauthenticated"}"#,
        r#"{"message":"Unauthenticated"}"#,
        r#"{"status":"failed"}"#,
    ] {
        let said = events(refused);
        assert!(
            matches!(said.as_slice(), [FeedEvent::AuthFailed(m)] if m.contains("Log in to Firstock")),
            "{refused}: {said:?}"
        );
    }
}

/// web test_ws_url_carries_documented_query_and_fresh_token,
/// test_factory_returns_none_without_session and
/// test_the_order_service_starts_this_adapter_for_firstock.
#[test]
fn the_address_signs_in_and_nothing_is_sent() {
    let b = FirstockBroker::with_urls(
        SymbolResolver::new(),
        "http://127.0.0.1:1",
        "wss://firstock.test/V2/ws",
    );
    assert!(b.capabilities().order_feed);
    let Ok(OrderFeed::Socket(mut feed)) = b.create_order_feed(&auth()) else {
        panic!("no order socket");
    };
    assert_eq!(
        feed.ws_request().unwrap().uri().to_string(),
        "wss://firstock.test/V2/ws?userId=AB1234&jKey=jkey-abc&source=developer-api"
    );
    assert!(feed.awaits_auth_ack());
    assert!(feed.on_connected().is_empty());
    // The web's order sockets ping every 20 s.
    assert_eq!(feed.heartbeat().unwrap().0, Duration::from_secs(20));
    assert!(b.create_order_feed(&AuthToken::new("")).is_err());
}

fn booked(number: &str, average: &str) -> Value {
    json!({"orderNumber": number, "quantity": "1", "fillShares": "1", "averagePrice": average})
}

/// web test_a_fill_without_a_price_is_priced_from_the_order_book and
/// test_the_order_book_is_not_read_when_the_update_has_the_price.
#[tokio::test]
async fn a_fill_without_a_price_is_priced_from_the_order_book() {
    let rows = json!([booked("1", "5.00"), booked(ORDER, "76.95")]);
    let book = json!({"status": "success", "data": rows});
    let f = Fake::start(move |_, _| Reply::Json(200, book.clone())).await;
    let b = f.broker(Vec::new());
    for priced in [
        json!({"status": "COMPLETE", "avgprc": "101.5", "fillshares": "1"}),
        json!({"status": "REJECTED"}),
        json!({}),
    ] {
        let sent = update(priced);
        let kept = b.complete_order_update(&auth(), sent.clone()).await;
        assert_eq!(kept, sent);
    }
    assert!(f.sent("orderBook").is_empty());

    let u = update(json!({"status": "COMPLETE"}));
    let u = b.complete_order_update(&auth(), u).await;
    assert_eq!((u.average_price, u.filled_quantity), (76.95, 1));
    assert_eq!((u.quantity, u.pending_quantity), (1, 0));
    assert_eq!(f.sent("orderBook").len(), 1);
}

/// A book without the price, or that cannot be read, leaves the update as it
/// came: it is still published.
#[tokio::test]
async fn a_fill_the_book_cannot_price_is_still_an_update() {
    let sent = update(json!({"status": "COMPLETE"}));
    for reply in [
        Reply::Json(
            200,
            json!({"status": "success", "data": [booked(ORDER, "0.00")]}),
        ),
        Reply::Json(
            200,
            json!({"status": "failed", "error": {"message": "closed"}}),
        ),
        Reply::Cut,
    ] {
        let f = Fake::start(move |_, _| reply.clone()).await;
        let b = f.broker(Vec::new());
        assert_eq!(b.complete_order_update(&auth(), sent.clone()).await, sent);
    }
}
