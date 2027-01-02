//! A sandbox-only request on every order and account endpoint, with
//! OpenAlgo Live, in Auto and in Semi-Auto: the sandbox answers, and the
//! broker is asked for prices only.

use super::*;
use crate::agent::tools::testkit::{map, Kit};
use crate::brokers::mock::MockCall;
use crate::mcp::dispatch::{post_request, run_as, Transport, SDK_TIMEOUT};
use crate::services::apikey_service::ApiKeyService;
use crate::services::core::analyze_mode;
use crate::services::order_service::{route_to_pending, Route};
use serde_json::{json, Value};
use std::net::{IpAddr, Ipv6Addr};
use std::sync::atomic::{AtomicU16, Ordering};

/// An address of its own for each request, so the order rate limit never
/// answers one of these.
fn caller() -> IpAddr {
    static NEXT: AtomicU16 = AtomicU16::new(1);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    IpAddr::V6(Ipv6Addr::new(0x100, 0, 0, 0, 0, 0, 1, n))
}

/// A Live OpenAlgo with prices.
fn live(order_mode: &str) -> Kit {
    let kit = Kit::new();
    kit.analyzer(false);
    ApiKeyService::set_order_mode(kit.app(), order_mode).unwrap();
    kit.price("SBIN", "NSE", 800.0);
    kit.price("NIFTY", "NSE_INDEX", 24_500.0);
    for strike in (24_000..=25_000).step_by(100) {
        for right in ["CE", "PE"] {
            kit.price(&format!("NIFTY13OCT26{}{}", strike, right), "NFO", 100.0);
        }
    }
    kit
}

async fn asked(kit: &Kit, endpoint: &str, body: Value, marked: bool) -> Result<Value, Transport> {
    let mut req = post_request(&kit.key, endpoint, map(body))?;
    if marked {
        req.extensions_mut().insert(SandboxOnly);
    }
    let raw = run_as(kit.app(), caller(), req, SDK_TIMEOUT).await?;
    let mut reply: Value = serde_json::from_str(&raw.text).unwrap_or_default();
    reply["http"] = json!(raw.status);
    Ok(reply)
}

/// The answer of a sandbox-only request, which the sandbox has to have given.
async fn in_sandbox(kit: &Kit, endpoint: &str, body: Value) -> Value {
    let reply = asked(kit, endpoint, body, true).await.unwrap();
    assert_eq!(
        (reply["http"].as_u64(), reply["mode"].as_str()),
        (Some(200), Some("analyze")),
        "{}: {}",
        endpoint,
        reply
    );
    // A basket answers 200 even when each of its legs was refused.
    for leg in reply["results"].as_array().into_iter().flatten() {
        assert_eq!(leg["status"], "success", "{}: {}", endpoint, reply);
    }
    reply
}

fn order(price: f64) -> Value {
    json!({"strategy": "t", "symbol": "SBIN", "exchange": "NSE", "action": "BUY",
        "quantity": 10, "product": "MIS", "pricetype": "LIMIT", "price": price})
}

/// Waits for SBIN to fall to 700, so it is still there to change and cancel.
fn gtt() -> Value {
    json!({"strategy": "t", "trigger_type": "SINGLE", "exchange": "NSE", "symbol": "SBIN",
        "action": "BUY", "product": "CNC", "quantity": 1, "price": 705, "triggerprice_sl": 700})
}

/// Every order endpoint, each with a body the sandbox accepts.
async fn every_order_path(kit: &Kit) {
    let id = |reply: &Value, key: &str| reply[key].as_str().unwrap_or_default().to_string();
    let resting = in_sandbox(kit, "placeorder", order(700.0)).await;
    let orderid = id(&resting, "orderid");
    let mut changed = order(710.0);
    changed["orderid"] = json!(orderid);
    changed["disclosed_quantity"] = json!(0);
    changed["trigger_price"] = json!(0);
    in_sandbox(kit, "modifyorder", changed).await;
    in_sandbox(
        kit,
        "cancelorder",
        json!({"strategy": "t", "orderid": orderid}),
    )
    .await;
    in_sandbox(kit, "placeorder", order(700.0)).await;
    in_sandbox(kit, "cancelallorder", json!({"strategy": "t"})).await;

    let mut smart = order(0.0);
    smart["pricetype"] = json!("MARKET");
    smart["position_size"] = json!(10);
    in_sandbox(kit, "placesmartorder", smart).await;
    in_sandbox(kit, "closeposition", json!({"strategy": "t"})).await;

    let leg = json!({"symbol": "SBIN", "exchange": "NSE", "action": "BUY",
        "quantity": 10, "product": "MIS", "pricetype": "MARKET"});
    in_sandbox(
        kit,
        "basketorder",
        json!({"strategy": "t", "orders": [leg.clone(), leg.clone()]}),
    )
    .await;
    let mut split = leg;
    split["strategy"] = json!("t");
    split["splitsize"] = json!(4);
    in_sandbox(kit, "splitorder", split).await;

    let option = json!({"strategy": "t", "underlying": "NIFTY", "exchange": "NSE_INDEX",
        "expiry_date": "13OCT26", "offset": "ATM", "option_type": "CE", "action": "BUY",
        "quantity": 75, "product": "NRML"});
    in_sandbox(kit, "optionsorder", option.clone()).await;
    let mut halves = option;
    halves["quantity"] = json!(150);
    halves["splitsize"] = json!(75);
    in_sandbox(kit, "optionsorder", halves).await;
    in_sandbox(
        kit,
        "optionsmultiorder",
        json!({"strategy": "t", "underlying": "NIFTY", "exchange": "NSE_INDEX",
            "expiry_date": "13OCT26", "legs": [
                {"offset": "ATM", "option_type": "CE", "action": "BUY", "quantity": 75},
                {"offset": "OTM2", "option_type": "CE", "action": "SELL", "quantity": 75}]}),
    )
    .await;

    let trigger = id(&in_sandbox(kit, "placegttorder", gtt()).await, "trigger_id");
    let mut moved = gtt();
    moved["trigger_id"] = json!(trigger);
    moved["price"] = json!(710);
    in_sandbox(kit, "modifygttorder", moved).await;
    in_sandbox(
        kit,
        "cancelgttorder",
        json!({"strategy": "t", "trigger_id": trigger}),
    )
    .await;
}

#[tokio::test]
async fn every_order_goes_to_the_sandbox_while_openalgo_is_live() {
    for order_mode in ["auto", "semi_auto"] {
        let kit = live(order_mode);
        every_order_path(&kit).await;
        assert_eq!(kit.account_calls(), [], "{}", order_mode);
        let waiting = crate::db::sqlite::action_center::list(
            &kit.app().sqlite.conn().unwrap(),
            "trader",
            None,
        );
        assert!(waiting.unwrap().is_empty(), "nothing waits for approval");
    }
}

#[tokio::test]
async fn every_account_read_is_the_sandboxs_while_openalgo_is_live() {
    let kit = live("auto");
    let placed = in_sandbox(&kit, "placeorder", order(700.0)).await;
    for (endpoint, body) in [
        ("funds", json!({})),
        ("orderbook", json!({})),
        ("tradebook", json!({})),
        ("positionbook", json!({})),
        ("holdings", json!({})),
        ("gttorderbook", json!({})),
        ("pnl/symbols", json!({})),
        (
            "orderstatus",
            json!({"strategy": "t", "orderid": placed["orderid"]}),
        ),
        (
            "openposition",
            json!({"strategy": "t", "symbol": "SBIN", "exchange": "NSE", "product": "MIS"}),
        ),
    ] {
        in_sandbox(&kit, endpoint, body).await;
    }
    assert_eq!(kit.account_calls(), []);
}

/// The same bodies without the mark reach the broker: what the tests above
/// do not see is not hidden by the setup.
#[tokio::test]
async fn an_unmarked_order_still_goes_by_the_platforms_mode() {
    let kit = live("auto");
    let reply = asked(&kit, "placeorder", order(700.0), false)
        .await
        .unwrap();
    assert!(reply.get("mode").is_none(), "{}", reply);
    assert!(matches!(
        kit.account_calls().as_slice(),
        [MockCall::PlaceOrder(_)]
    ));
}

#[tokio::test]
async fn an_endpoint_outside_the_list_is_not_sent() {
    let kit = live("auto");
    let sent = asked(&kit, "analyzer/toggle", json!({"mode": true}), true).await;
    assert_eq!(sent, Err(Transport::NotSent));
    assert!(!kit.app().sqlite.get_analyze_mode().unwrap());
}

/// Inside, every route answers the sandbox, one that decided Live too, and
/// Semi-Auto queues nothing; outside and beside it nothing changed.
#[tokio::test]
async fn only_the_work_inside_is_sent_to_the_sandbox() {
    let kit = live("semi_auto");
    let app = kit.app().clone();
    let order = json!({"symbol": "SBIN"});
    within(true, async {
        assert!(applies());
        assert_eq!(analyze_mode(&app), Ok(true));
        for route in [Route::API, Route::LIVE, Route::INTERNAL] {
            assert_eq!(route.analyze(&app), Ok(true), "{:?}", route);
        }
        assert_eq!(
            route_to_pending(&app, "placeorder", &order, Route::API),
            None
        );
        let beside = tokio::spawn(async { applies() }).await.unwrap();
        assert!(!beside, "another task's work is its own");
    })
    .await;
    within(false, async { assert!(!applies()) }).await;
    assert!(!applies());
    assert_eq!(analyze_mode(&app), Ok(false));
    assert!(route_to_pending(&app, "placeorder", &order, Route::API).is_some());
}

#[test]
fn what_changes_or_speaks_for_the_account_elsewhere_is_not_on_the_list() {
    assert!(may_call("/api/v1/placeorder") && may_call("/api/v1/pnl/symbols"));
    for path in [
        "/api/v1/analyzer/toggle",
        "/api/v1/strategy/start",
        "/api/v1/strategy/close_all",
        "/api/v1/margin",
        "/api/v1/telegram/notify",
        "/api/v1/placeorder/",
        "/placeorder",
    ] {
        assert!(!may_call(path), "{}", path);
    }
}
