//! Web `test/test_zerodha_modify_market_protection.py` (openalgo#2706,
//! `fe64a4dfbe`): Kite refuses a MARKET or SL-M order sent through the API
//! without `market_protection` ("Market orders without market protection
//! are not allowed via API"). New orders already sent `-1`; the modify PUT
//! did not, so changing a pending order to MARKET or SL-M, or moving an
//! SL-M order's trigger, was refused. LIMIT and SL carry no such key.

use super::*;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::put;
use axum::{Json, Router};
use parking_lot::Mutex;
use serde_json::json;
use std::sync::Arc;

const KITE_REFUSAL: &str = "Market orders without market protection are not allowed via API";

/// Web `_modify(pricetype, **over)`: SBIN on NSE, MIS, 10 shares.
fn modify(pricetype: &str, price: f64, trigger_price: f64, quantity: i32) -> ResolvedModify {
    let m = ModifyOrderRequest {
        symbol: "SBIN".into(),
        exchange: "NSE".into(),
        action: "BUY".into(),
        product: "MIS".into(),
        pricetype: pricetype.into(),
        quantity,
        price,
        trigger_price,
        disclosed_quantity: 0,
    };
    ResolvedModify::resolve("250101000123456", &m, &master()).unwrap()
}

fn form(m: &ResolvedModify) -> HashMap<&'static str, String> {
    modify_order_form(m).unwrap().into_iter().collect()
}

/// Web `test_transform_adds_market_protection_only_for_market_types`.
#[test]
fn the_form_adds_market_protection_only_for_market_types() {
    for (pricetype, expected) in [
        ("MARKET", Some("-1")),
        ("SL-M", Some("-1")),
        ("LIMIT", None),
        ("SL", None),
    ] {
        let f = form(&modify(pricetype, 100.0, 99.0, 10));
        assert_eq!(f["order_type"], pricetype);
        assert_eq!(
            f.get("market_protection").map(String::as_str),
            expected,
            "{pricetype}"
        );
    }
}

/// One PUT the fake Kite received: the path's order id and the form.
type Put = (String, HashMap<String, String>);

/// What the fake Kite saw: one entry per PUT.
#[derive(Clone, Default)]
struct Kite {
    puts: Arc<Mutex<Vec<Put>>>,
    reply: Arc<Mutex<Option<(StatusCode, Value)>>>,
}

async fn modify_put(
    State(k): State<Kite>,
    Path(id): Path<String>,
    body: String,
) -> (StatusCode, Json<Value>) {
    let form: HashMap<String, String> = url::form_urlencoded::parse(body.as_bytes())
        .into_owned()
        .collect();
    k.puts.lock().push((id, form));
    let reply = k.reply.lock().clone();
    let (status, body) = reply.unwrap_or_else(|| {
        (
            StatusCode::OK,
            json!({"status": "success", "data": {"order_id": "1"}}),
        )
    });
    (status, Json(body))
}

async fn fake_kite() -> (ZerodhaBroker, Kite) {
    let kite = Kite::default();
    let app = Router::new()
        .route("/orders/regular/{id}", put(modify_put))
        .with_state(kite.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let b = ZerodhaBroker::with_base_url(master(), format!("http://{addr}"));
    (b, kite)
}

/// The one form the fake Kite was sent.
fn sent(kite: &Kite) -> (String, HashMap<String, String>) {
    let puts = kite.puts.lock();
    assert_eq!(puts.len(), 1, "one PUT reaches Kite");
    puts[0].clone()
}

fn auth() -> AuthToken {
    AuthToken::new("kitekey:accesstok")
}

/// Web `test_modify_to_market_sends_market_protection`, and the SL-M cases
/// (`test_modify_to_slm_sends_market_protection_and_trigger`,
/// `test_slm_order_modified_as_slm_still_sends_market_protection`) and
/// `test_limit_and_sl_modify_send_no_market_protection`, on the wire.
#[tokio::test]
async fn a_modify_to_market_or_slm_puts_market_protection_on_the_wire() {
    let (b, kite) = fake_kite().await;
    let r = b
        .modify_order(&auth(), &modify("MARKET", 0.0, 0.0, 10))
        .await
        .unwrap();
    assert_eq!(r.order_id, "1");
    let (id, body) = sent(&kite);
    assert_eq!(id, "250101000123456");
    assert_eq!(body["market_protection"], "-1");
    assert_eq!(body["order_type"], "MARKET");

    for (pricetype, price, trigger, quantity, protected) in [
        ("SL-M", 0.0, "101.5", 10, true),
        // Moving the trigger of an SL-M order keeps it SL-M: Kite still asks.
        ("SL-M", 0.0, "99", 20, true),
        ("LIMIT", 100.5, "0", 10, false),
        ("SL", 100.5, "100", 10, false),
    ] {
        kite.puts.lock().clear();
        let trigger_price: f64 = trigger.parse().unwrap();
        b.modify_order(&auth(), &modify(pricetype, price, trigger_price, quantity))
            .await
            .unwrap();
        let (_, body) = sent(&kite);
        assert_eq!(body["order_type"], pricetype);
        assert_eq!(body["quantity"], quantity.to_string());
        assert_eq!(
            body.get("market_protection").map(String::as_str),
            protected.then_some("-1"),
            "{pricetype} trigger {trigger}"
        );
        if trigger_price != 0.0 {
            assert_eq!(body["trigger_price"], trigger);
        }
    }
}

/// Web `test_kite_refusal_is_returned_as_an_error`: Kite's 400 reaches the
/// caller as its own message, a definite refusal.
#[tokio::test]
async fn a_kite_refusal_of_the_modify_comes_back_as_an_error() {
    let (b, kite) = fake_kite().await;
    *kite.reply.lock() = Some((
        StatusCode::BAD_REQUEST,
        json!({"status": "error", "message": KITE_REFUSAL, "error_type": "InputException"}),
    ));
    let e = b
        .modify_order(&auth(), &modify("MARKET", 0.0, 0.0, 10))
        .await
        .unwrap_err();
    assert_eq!(e.client_message(), KITE_REFUSAL);
    assert_eq!(kite.puts.lock().len(), 1);
}
