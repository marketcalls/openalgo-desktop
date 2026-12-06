//! Web `test/test_zerodha_order_status_mapping.py` (openalgo#2506,
//! `c97b60188`): the order book and order status carry the fill Kite
//! confirmed as `filled_quantity`, in OpenAlgo units, so a cancelled partial
//! fill can be reconciled without inferring it from a position. A missing
//! or malformed count leaves the key out: it is not a zero.

use super::*;
use crate::brokers::{Broker, BrokerRegistry};
use crate::services::account_service::{order_row, order_status};
use crate::state::testing::build;
use crate::state::BrokerSession;
use axum::routing::get;
use axum::{Json, Router};
use serde_json::json;
use std::sync::Arc;

/// Web `_order("CANCELLED")` with `fields` over it.
fn kite_row(exchange: &str, symbol: &str, quantity: i64, fields: Value) -> Value {
    let mut row = json!({
        "order_id": "1",
        "status": "CANCELLED",
        "tradingsymbol": symbol,
        "exchange": exchange,
        "transaction_type": "BUY",
        "quantity": quantity,
        "order_type": "SL-M",
        "product": "MIS",
    });
    for (k, v) in fields.as_object().unwrap() {
        row[k] = v.clone();
    }
    row
}

/// One Kite row through the order book mapping to its `/api/v1` row (web
/// `transform_order_data(map_order_data(...))`).
fn public_row(row: Value) -> Value {
    let rows: Vec<KiteOrder> = serde_json::from_value(json!([row])).unwrap();
    let orders = map_orders(rows, &master());
    order_row(&orders[0])
}

/// Web `test_cancelled_order_preserves_verified_fill_in_position_units`.
#[test]
fn cancelled_order_preserves_verified_fill_in_position_units() {
    let opt = |fields: Value| public_row(kite_row("NFO", "OPT", 50, fields));
    assert_eq!(opt(json!({"filled_quantity": 20}))["filled_quantity"], 20);
    assert_eq!(opt(json!({"filled_quantity": 0}))["filled_quantity"], 0);
    // MCX: Kite counts contracts, OpenAlgo units (one CRUDEOIL contract is
    // 100), converted once.
    let crude = |fields: Value| public_row(kite_row("MCX", "CRUDEOIL26OCTFUT", 4, fields));
    let row = crude(json!({"filled_quantity": 2}));
    assert_eq!(
        (&row["quantity"], &row["filled_quantity"]),
        (&json!(400), &json!(200))
    );
    assert!(opt(json!({})).get("filled_quantity").is_none());
    for invalid in [
        json!(null),
        json!(true),
        json!(-1),
        json!(5),
        json!(1.5),
        json!("bad"),
    ] {
        let row = crude(json!({"filled_quantity": invalid}));
        assert!(row.get("filled_quantity").is_none(), "{invalid}");
    }
}

/// A Kite whose order book answers `rows`; stopped with the runtime.
async fn kite_with_orders(rows: Value) -> String {
    let app = Router::new().route(
        "/orders",
        get(move || {
            let rows = rows.clone();
            async move { Json(json!({"status": "success", "data": rows})) }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    base
}

/// Web `test_order_status_reports_cancelled_partial_fill_without_guessing_from_position`:
/// `/api/v1/orderstatus` of a cancelled order Kite filled 20 of 50.
#[tokio::test]
async fn order_status_reports_cancelled_partial_fill_without_guessing_from_position() {
    let mut row = kite_row("NSE", "SBIN", 50, json!({"filled_quantity": 20}));
    row["order_id"] = json!("partial");
    let base = kite_with_orders(json!([row])).await;
    let symbols = master();
    let zerodha = ZerodhaBroker::with_base_url(symbols.clone(), base);
    let t = build(
        BrokerRegistry::with_symbols(symbols, vec![Arc::new(zerodha) as Arc<dyn Broker>]),
        chrono::Utc::now(),
    );
    t.ctx.set_broker_session(Some(BrokerSession {
        broker_id: "zerodha".into(),
        auth_token: crate::security::Secret::new("kitekey:accesstok"),
        feed_token: None,
        user_id: "<USER_ID>".into(),
        user_name: None,
        authenticated_at: t.ctx.now(),
    }));
    let reply = order_status(&t.ctx, &json!({"orderid": "partial"})).await;
    assert_eq!(reply.status, 200, "{}", reply.body);
    let order = &reply.body["data"];
    assert_eq!(
        (
            &order["orderid"],
            &order["order_status"],
            &order["quantity"],
            &order["filled_quantity"]
        ),
        (
            &json!("partial"),
            &json!("cancelled"),
            &json!(50),
            &json!(20)
        )
    );
}
