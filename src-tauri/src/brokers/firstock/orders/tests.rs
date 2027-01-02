//! What a trader reads about an order Firstock refuses (web
//! `test/test_firstock_order_refusal.py`, openalgo#3009).

use super::*;
use crate::brokers::common::outcome::{classify, placing, PlaceOutcome};
use crate::brokers::firstock::testkit::{auth, row, Fake, Reply};
use crate::brokers::Broker;

async fn place(status: u16, answer: Value) -> Result<OrderResponse> {
    let f = Fake::start(move |_, _| Reply::Json(status, answer.clone())).await;
    let b = f.broker(vec![row("NSE", "NHPC", "NHPC-EQ", "17400")]);
    let order = OrderRequest {
        symbol: "NHPC".into(),
        exchange: "NSE".into(),
        side: "BUY".into(),
        quantity: 1,
        price: 80.0,
        order_type: "LIMIT".into(),
        product: "CNC".into(),
        validity: "DAY".into(),
        trigger_price: None,
        disclosed_quantity: None,
        amo: false,
    };
    let order = ResolvedOrder::resolve(&order, &b.symbols)?;
    let placed = placing(b.place_order(&auth(), &order)).await;
    assert_eq!(f.sent("placeOrder").len(), 1, "an order is sent once");
    placed
}

/// web test_a_refused_order_carries_the_reason_and_is_never_a_success.
#[tokio::test]
async fn a_refused_order_carries_the_reason_and_is_never_a_success() {
    for status in [403, 400, 200] {
        let error = json!({"field": "ip", "message": "IP address not allowed"});
        let r = place(status, json!({"status": "failed", "error": error})).await;
        assert!(
            matches!(&r, Err(AppError::Refused(m)) if m == "IP address not allowed"),
            "{status}: {r:?}"
        );
        assert!(matches!(classify(&r), PlaceOutcome::Refused { .. }));
    }
}

/// Firstock states its reason in one of three places (web
/// `order_api.py`): inside `error`, as `error`, or as `message`.
#[tokio::test]
async fn the_reason_is_read_wherever_firstock_puts_it() {
    for answer in [
        json!({"status": "failed", "error": "IP address not allowed"}),
        json!({"status": "failed", "message": "IP address not allowed"}),
    ] {
        let r = place(400, answer).await;
        assert!(
            matches!(&r, Err(AppError::Refused(m)) if m == "IP address not allowed"),
            "{r:?}"
        );
    }
}

/// web test_an_accepted_order_returns_its_number.
#[tokio::test]
async fn an_accepted_order_returns_its_number() {
    let answer = json!({
        "status": "success", "message": "Order placed", "data": {"orderNumber": "77"},
    });
    assert_eq!(place(200, answer).await.unwrap().order_id, "77");
}
