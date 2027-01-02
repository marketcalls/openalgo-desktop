//! OCO orders behind the GTT endpoints (web `test/test_firstock_gtt.py`,
//! openalgo#3009).

use super::*;
use crate::brokers::common::mapping::Product;
use crate::brokers::firstock::testkit::{auth, row, Fake, Reply};
use crate::brokers::types::QuoteKey;
use crate::brokers::{Broker, BrokerRegistry};
use crate::services::apikey_service::ApiKeyService;
use crate::services::gtt_service;
use std::sync::Arc;

fn order() -> GttRequest {
    GttRequest {
        key: QuoteKey::new("NSE", "VIKASECO"),
        trigger_type: GttTriggerType::Oco,
        action: Action::Sell,
        product: Product::Cnc,
        quantity: 1,
        pricetype: PriceType::Limit,
        price: 0.0,
        trigger_price: 0.0,
        triggerprice_sl: 0.95,
        stoploss: 0.94,
        triggerprice_tg: 1.1,
        target: 1.11,
        last_price: None,
        expires_at: None,
        strategy: None,
    }
}

fn master() -> Vec<SymToken> {
    let mut share = row("NSE", "VIKASECO", "VIKASECO-EQ", "25756");
    share.tick_size = 0.01;
    let mut unpriced = row("NSE", "M&M", "M&M-EQ", "2031");
    unpriced.tick_size = 0.0;
    vec![share, unpriced]
}

/// A Firstock that gives every request this answer, and an adapter on it.
async fn firstock(reply: Reply) -> (Fake, FirstockBroker) {
    let f = Fake::start(move |_, _| reply.clone()).await;
    let b = f.broker(master());
    (f, b)
}

fn accepted() -> Reply {
    Reply::Json(200, json!({"status": "success", "data": {"OCOid": "26"}}))
}

fn refusal(status: u16, error: Value) -> Reply {
    Reply::Json(status, json!({"status": "failed", "error": error}))
}

/// What a trader reads when it was refused; anything else fails.
fn why(r: Result<GttResponse>) -> String {
    match r {
        Err(AppError::Refused(m)) => m,
        other => panic!("not a refusal: {other:?}"),
    }
}

/// web test_place_sends_the_documented_body.
#[tokio::test]
async fn place_sends_the_documented_body() {
    let (f, b) = firstock(accepted()).await;
    let placed = b.place_gtt(&auth(), &order()).await.unwrap();
    assert_eq!(placed.trigger_id, "26");
    assert_eq!(
        f.sent("placeOcoOrder"),
        [json!({
            "userId": "AB1234", "jKey": "jkey-abc",
            "exchange": "NSE", "tradingSymbol": "VIKASECO-EQ", "validity": "GTT",
            "OrderParamsLeg1": {
                "transactionType": "S", "priceType": "LMT", "product": "C",
                "retention": "DAY", "quantity": "1", "triggerPrice": "0.95", "price": "0.94",
            },
            "OrderParamsLeg2": {
                "transactionType": "S", "priceType": "LMT", "product": "C",
                "retention": "DAY", "quantity": "1", "triggerPrice": "1.1",
                "targetPrice": "1.11",
            },
        })]
    );
}

/// web test_modify_names_the_order_and_replaces_both_legs and
/// test_cancel_sends_the_order_id.
#[tokio::test]
async fn a_change_names_the_order_and_a_cancel_sends_only_its_id() {
    // An answer without the id is about the order it was asked for.
    let (f, b) = firstock(Reply::Json(200, json!({"status": "success"}))).await;
    let mut changed = order();
    changed.target = 1.2;
    let r = b.modify_gtt(&auth(), "26", &changed).await.unwrap();
    assert_eq!(r.trigger_id, "26");
    let sent = &f.sent("modifyOcoOrder")[0];
    assert_eq!(sent["OCOid"], "26");
    assert_eq!(sent["OrderParamsLeg1"]["price"], "0.94");
    assert_eq!(sent["OrderParamsLeg2"]["targetPrice"], "1.2");

    let r = b.cancel_gtt(&auth(), "26").await.unwrap();
    assert_eq!(r.trigger_id, "26");
    assert_eq!(
        f.sent("cancelOcoOrder"),
        [json!({"userId": "AB1234", "jKey": "jkey-abc", "OCOid": "26"})]
    );
}

/// web test_a_single_trigger_is_refused_before_anything_is_sent,
/// test_a_market_oco_without_a_tick_size_is_refused and
/// test_an_unknown_symbol_is_refused.
#[tokio::test]
async fn what_firstock_cannot_take_is_refused_before_anything_is_sent() {
    let (f, b) = firstock(accepted()).await;
    let mut single = order();
    single.trigger_type = GttTriggerType::Single;
    let mut unpriced = order();
    unpriced.key.symbol = "M&M".into();
    unpriced.pricetype = PriceType::Market;
    let mut unknown = order();
    unknown.key.symbol = "NOSUCH".into();
    for (request, said) in [
        (single, "only OCO"),
        (unpriced, "tick size of M&M"),
        (unknown, "NOSUCH was not found on NSE"),
    ] {
        let placed = why(b.place_gtt(&auth(), &request).await);
        assert!(placed.contains(said), "{placed}");
        assert_eq!(why(b.modify_gtt(&auth(), "26", &request).await), placed);
    }
    assert!(f.sent("placeOcoOrder").is_empty() && f.sent("modifyOcoOrder").is_empty());
}

/// web test_market_legs_become_limits_past_their_own_trigger.
#[tokio::test]
async fn market_legs_become_limits_past_their_own_trigger() {
    let (f, b) = firstock(accepted()).await;
    let mut market = order();
    market.pricetype = PriceType::Market;
    (market.triggerprice_sl, market.triggerprice_tg) = (100.0, 200.0);
    b.place_gtt(&auth(), &market).await.unwrap();
    let sent = &f.sent("placeOcoOrder")[0];
    let limit = |leg: &str, key: &str| -> f64 { text(&sent[leg], key).parse().unwrap() };
    let stop = limit("OrderParamsLeg1", "price");
    let target = limit("OrderParamsLeg2", "targetPrice");
    assert!(90.0 < stop && stop < 100.0, "{stop}");
    assert!(190.0 < target && target < 200.0, "{target}");
}

/// web test_firstocks_reason_reaches_the_trader and
/// test_a_failure_sent_as_http_200_is_not_a_success.
#[tokio::test]
async fn firstocks_reason_reaches_the_trader() {
    let reason = "One leg trigger price must be above LTP and the other below LTP";
    let of = |said: &str| format!("Firstock refused the OCO order: {said}");
    for (reply, said) in [
        (
            refusal(400, json!({"field": "triggerPrice", "message": reason})),
            of(reason),
        ),
        (refusal(200, json!({"message": "no"})), of("no")),
        (refusal(403, json!("closed")), of("closed")),
        (Reply::Json(400, json!({})), of("no reason was given")),
    ] {
        let (_f, b) = firstock(reply).await;
        assert_eq!(why(b.place_gtt(&auth(), &order()).await), said);
        assert_eq!(why(b.cancel_gtt(&auth(), "26").await), said);
    }
}

/// web test_an_unclear_answer_is_sent_once_and_says_to_check. `{}` with HTTP
/// 200 is one more: it says neither that the order is there nor that it is
/// not.
#[tokio::test]
async fn an_unclear_answer_is_sent_once_and_says_to_check() {
    let unclear = [
        Reply::Cut,
        Reply::Text(200, "not JSON"),
        Reply::Text(429, "Rate limit exceeded"),
        Reply::Json(200, json!(["unexpected"])),
        Reply::Json(200, json!({})),
        refusal(500, json!({"message": "boom"})),
        Reply::Json(502, json!({"status": "success", "data": {"OCOid": "26"}})),
    ];
    for reply in unclear {
        let (f, b) = firstock(reply.clone()).await;
        let (a, o) = (auth(), order());
        for (path, done, r) in [
            ("placeOcoOrder", "placed", b.place_gtt(&a, &o).await),
            (
                "modifyOcoOrder",
                "changed",
                b.modify_gtt(&a, "26", &o).await,
            ),
            ("cancelOcoOrder", "cancelled", b.cancel_gtt(&a, "26").await),
        ] {
            let Err(AppError::Uncertain(u)) = r else {
                panic!("{reply:?} {path}: {r:?}");
            };
            let said = format!("may or may not have been {done}. Check it in the Firstock app");
            assert!(u.message.contains(&said), "{}", u.message);
            assert_eq!(f.sent(path).len(), 1, "{reply:?} {path}");
        }
    }
    // Accepted, and no id to change or cancel it by.
    let (f, b) = firstock(Reply::Json(200, json!({"status": "success", "data": {}}))).await;
    let r = b.place_gtt(&auth(), &order()).await;
    assert!(matches!(r, Err(AppError::Uncertain(_))), "{r:?}");
    assert_eq!(f.sent("placeOcoOrder").len(), 1);
}

/// Desktop: a request that never left is known not to be done.
#[tokio::test]
async fn an_order_that_never_left_is_refused() {
    let (f, mut b) = firstock(accepted()).await;
    b.base_url = "http://127.0.0.1:1".into();
    let said = why(b.place_gtt(&auth(), &order()).await);
    assert!(said.contains("the OCO order was not placed"), "{said}");
    assert!(f.sent("placeOcoOrder").is_empty());
}

/// web test_the_book_says_it_is_unavailable_rather_than_empty, as
/// `/api/v1/gttorderbook` answers it. A placement, change or cancel that gets
/// no clear answer is the web's 502 on the same path: sent once, and told as
/// one that may have been done.
#[tokio::test]
async fn the_service_answers_501_for_the_book_and_502_for_an_unclear_order() {
    let (f, b) = firstock(Reply::Text(504, "gateway")).await;
    let symbols = b.symbols.clone();
    let t = crate::state::testing::build(
        BrokerRegistry::with_symbols(symbols, vec![Arc::new(b) as Arc<dyn Broker>]),
        chrono::Utc::now(),
    );
    // The order mode, Auto here, is stored with the API key: without one,
    // nothing is sent to any broker.
    ApiKeyService::regenerate(&t.ctx, "trader").unwrap();
    t.ctx.set_broker_session(Some(crate::state::BrokerSession {
        broker_id: "firstock".into(),
        auth_token: crate::security::Secret::new("AB1234:::jkey-abc"),
        feed_token: None,
        user_id: "AB1234".into(),
        user_name: None,
        authenticated_at: t.ctx.now(),
    }));
    let book = gtt_service::gtt_orderbook(&t.ctx, "all").await;
    assert_eq!(book.status, 501);
    assert_eq!(book.body, json!({"status": "error", "message": NO_BOOK}));

    let request = json!({
        "trigger_id": "26", "trigger_type": "OCO", "symbol": "VIKASECO", "exchange": "NSE",
        "action": "SELL", "product": "CNC", "quantity": 1, "pricetype": "LIMIT", "price": 0.0,
        "triggerprice_sl": 0.95, "stoploss": 0.94, "triggerprice_tg": 1.1, "target": 1.11,
        "strategy": "s",
    });
    let placed = gtt_service::place_gtt(&t.ctx, &request).await;
    assert!(placed.is_uncertain());
    let changed = gtt_service::modify_gtt(&t.ctx, &request).await;
    let cancelled = gtt_service::cancel_gtt(&t.ctx, &request).await;
    for (path, done, reply) in [
        ("placeOcoOrder", "placed", placed),
        ("modifyOcoOrder", "changed", changed),
        ("cancelOcoOrder", "cancelled", cancelled),
    ] {
        let said = reply.message();
        assert_eq!(reply.status, 502, "{path}: {said}");
        let maybe = format!("may or may not have been {done}");
        assert!(said.contains(&maybe), "{path}: {said}");
        assert_eq!(f.sent(path).len(), 1, "{path}");
    }
}
