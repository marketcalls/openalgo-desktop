//! An order, a change and a cancel go out once at Paytm Money and IIFL
//! Capital, whatever is answered, and an answer that leaves open whether it
//! was taken says so: check the order book before sending it again (web
//! openalgo#2910; CoinDCX has the same in `broker_coindcx`). "Try again
//! shortly" would send a second order beside the first.

use crate::broker_support::{fake, symbols, Fake};
use openalgo_desktop_lib::brokers::common::outcome::{classify, placing, PlaceOutcome};
use openalgo_desktop_lib::brokers::types::*;
use openalgo_desktop_lib::brokers::Broker;

const PAGE: &str = "<!DOCTYPE html><html><body>Bad gateway</body></html>";

/// Answers that say nothing about what the broker did with the request.
const UNCLEAR: [(u16, &str); 6] = [
    (503, r#"{"status":"error","message":"Service unavailable"}"#),
    (502, PAGE),
    (403, PAGE),
    (200, PAGE),
    (200, ""),
    (408, r#"{"status":"error","message":"Request timeout"}"#),
];

/// The broker's own refusal, and its words.
const REFUSED: (u16, &str) = (400, r#"{"status":"error","message":"RMS:Margin Exceeds"}"#);

fn order() -> ResolvedOrder {
    let request = OrderRequest {
        symbol: "SBIN".into(),
        exchange: "NSE".into(),
        side: "BUY".into(),
        quantity: 1,
        price: 800.0,
        order_type: "LIMIT".into(),
        product: "MIS".into(),
        validity: "DAY".into(),
        trigger_price: None,
        disclosed_quantity: None,
        amo: false,
    };
    ResolvedOrder::resolve(&request, &symbols()).unwrap()
}

fn change() -> ResolvedModify {
    let m = ModifyOrderRequest {
        symbol: "SBIN".into(),
        exchange: "NSE".into(),
        action: "BUY".into(),
        product: "MIS".into(),
        pricetype: "LIMIT".into(),
        quantity: 1,
        price: 801.0,
        trigger_price: 0.0,
        disclosed_quantity: 0,
    };
    ResolvedModify::resolve("9001", &m, &symbols()).unwrap()
}

/// Every write of `b` against each answer. `book` is the path of its order
/// book, which a change or a cancel may read first.
async fn check(b: &dyn Broker, auth: &AuthToken, f: &Fake, book: &str) {
    let writes = || {
        let calls = f.calls.lock();
        calls.iter().filter(|c| !c.contains(book)).count()
    };
    let mut wrong = Vec::new();
    for (status, body) in UNCLEAR.iter().chain([&REFUSED]) {
        f.reply(*status, body);
        let unclear = (*status, *body) != REFUSED;
        let mut judge = |what: &str, sent: usize, told: &str| {
            let advice = told.contains("Check the order book") && !told.contains("ry again");
            let right = if unclear {
                advice
            } else {
                told == "RMS:Margin Exceeds"
            };
            if sent != 1 || !right {
                wrong.push(format!("{what}, {status} {body}: sent {sent}, {told}"));
            }
        };
        let before = writes();
        let r = classify(&placing(b.place_order(auth, &order())).await);
        let told = match &r {
            PlaceOutcome::Uncertain { reason, .. } if unclear => reason.as_str(),
            PlaceOutcome::Refused { reason } if !unclear => reason.as_str(),
            _ => "the wrong outcome",
        };
        judge("place", writes() - before, told);
        let before = writes();
        let e = b.modify_order(auth, &change()).await.unwrap_err();
        judge("modify", writes() - before, &e.client_message());
        let before = writes();
        let e = b.cancel_order(auth, "9001").await.unwrap_err();
        judge("cancel", writes() - before, &e.client_message());
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Close all with every exit answered so: nothing reads as closed.
async fn check_close_all(b: &dyn Broker, auth: &AuthToken, f: &Fake) {
    for (status, body) in UNCLEAR.iter().chain([&REFUSED]) {
        f.reply(*status, body);
        let r = b.close_all_positions(auth).await.unwrap();
        assert!(r.placed.is_empty(), "{status} {body}: {:?}", r.placed);
        assert!(!r.failed.is_empty(), "{status} {body}");
        let unclear = (*status, *body) != REFUSED;
        let in_doubt = if unclear { r.failed.len() } else { 0 };
        assert_eq!(r.uncertain.len(), in_doubt, "{status} {body}");
        let advice = r.message().contains("Check the order book");
        assert_eq!(advice, unclear, "{status} {body}: {}", r.message());
    }
}

#[tokio::test]
async fn paytm() {
    use openalgo_desktop_lib::brokers::paytm::PaytmBroker;
    let f = fake().await;
    let b = PaytmBroker::with_base_url(
        symbols(),
        &f.base,
        format!("{}/master.csv", f.base),
        "ws://127.0.0.1:1",
    );
    let auth = AuthToken::new("acc-1");
    f.route(
        "/user/orders",
        200,
        r#"{"status":"success","data":[{"order_no":"9001","exchange":"NSE","segment":"E","security_id":"3045","txn_type":"B","quantity":1,"price":800.0,"order_type":"LMT","product":"I","validity":"DAY","status":"Pending"}]}"#,
    );
    check(&b, &auth, &f, "/user/orders").await;
    let held = include_str!("../fixtures/brokers/paytm/positions.json");
    f.route("/orders/v1/position", 200, held);
    check_close_all(&b, &auth, &f).await;
}

#[tokio::test]
async fn iiflcapital() {
    use openalgo_desktop_lib::brokers::iiflcapital::IiflCapitalBroker;
    let f = fake().await;
    let b = IiflCapitalBroker::with_base_url(symbols(), &f.base);
    let auth = AuthToken::new("eyJhbGciOiJIUzI1NiJ9.e30.sig");
    check(&b, &auth, &f, "no order book is read").await;
    let held = include_str!("../fixtures/brokers/iiflcapital/positions.json");
    f.route("/positions", 200, held);
    check_close_all(&b, &auth, &f).await;
}
