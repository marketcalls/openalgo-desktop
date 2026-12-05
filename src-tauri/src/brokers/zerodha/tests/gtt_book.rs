//! Web `test/test_zerodha_gtt_book.py` (openalgo#2511, `c60b2f21b`): a
//! caller following its GTTs through the book can follow a fired leg's
//! order and confirm a cancel.
//!
//! Kite's shapes are the web test's, from Kite's GTT docs and a live account
//! (26 Nov 2026): after `DELETE /gtt/triggers/{id}` the GTT is left out of
//! `GET /gtt/triggers`, but `GET /gtt/triggers/{id}` still answers with
//! `"status": "deleted"`. The cancels run through the adapter against a
//! local Kite; one case reads the book through `/api/v1/gttorderbook`'s
//! service for the keys a leg carries. The instrument is a NIFTY option of
//! the fixture master, so the book's symbol is the OpenAlgo one.

use super::*;
use crate::brokers::types::GttOrder;
use crate::brokers::{Broker, BrokerRegistry};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use parking_lot::Mutex;
use serde_json::json;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use tokio::sync::Notify;

/// Kite's tradingsymbol and the OpenAlgo symbol the master gives it.
const KITE_SYMBOL: &str = "NIFTY26O0622400CE";
const SYMBOL: &str = "NIFTY06OCT2622400CE";

/// Web `_kite_gtt`: a two-leg GTT, each leg's `result` when given.
fn kite_gtt(id: i64, status: &str, results: [Option<Value>; 2]) -> Value {
    let orders: Vec<Value> = [4.5, 1995.0]
        .into_iter()
        .zip(results)
        .map(|(price, result)| {
            let mut order = json!({
                "exchange": "NFO",
                "tradingsymbol": KITE_SYMBOL,
                "transaction_type": "SELL",
                "quantity": 65,
                "order_type": "LIMIT",
                "product": "NRML",
                "price": price,
            });
            if let Some(result) = result {
                order["result"] = result;
            }
            order
        })
        .collect();
    json!({
        "id": id,
        "type": "two-leg",
        "status": status,
        "condition": {
            "exchange": "NFO",
            "tradingsymbol": KITE_SYMBOL,
            "trigger_values": [5, 2000],
            "last_price": 284.25,
        },
        "orders": orders,
        "created_at": "2026-11-26 23:02:47",
        "updated_at": "2026-11-26 23:02:51",
        "expires_at": "2026-12-02 00:00:00",
    })
}

/// Web `_result`: Kite's report of the order a fired leg placed.
fn result(order_id: &str, status: &str, reason: &str) -> Value {
    json!({
        "exchange": "NFO",
        "tradingsymbol": KITE_SYMBOL,
        "order_type": "LIMIT",
        "transaction_type": "SELL",
        "quantity": 65,
        "timestamp": "2026-11-27 10:15:02",
        "triggered_at": 4.95,
        "order_result": {"status": status, "order_id": order_id, "rejection_reason": reason},
    })
}

/// One Kite GTT through the book's mapping, history included.
fn mapped(gtt: Value) -> GttOrder {
    let rows: Vec<KiteGtt> = serde_json::from_value(json!([gtt])).unwrap();
    let mut book = map_gtt_book(rows, &broker(), true);
    assert_eq!(book.len(), 1);
    book.remove(0)
}

fn order_ids(g: &GttOrder) -> Vec<Option<String>> {
    g.legs
        .iter()
        .map(|l| l.child_order.as_ref().unwrap().triggered_order_id.clone())
        .collect()
}

fn reasons(g: &GttOrder) -> Vec<Option<String>> {
    g.legs
        .iter()
        .map(|l| l.child_order.as_ref().unwrap().rejection_reason.clone())
        .collect()
}

// ---------------------------------------------------------------- fired legs

/// Web `test_the_leg_that_fired_carries_the_order_it_placed`.
#[test]
fn the_leg_that_fired_carries_the_order_it_placed() {
    let row = mapped(kite_gtt(
        1,
        "triggered",
        [Some(result("261127000123456", "success", "")), None],
    ));
    assert_eq!(row.status, "triggered");
    assert_eq!(order_ids(&row), [Some("261127000123456".to_string()), None]);
    assert_eq!(reasons(&row), [None, None]);
}

/// Web `test_a_target_leg_that_fired_is_the_second_leg`.
#[test]
fn a_target_leg_that_fired_is_the_second_leg() {
    let row = mapped(kite_gtt(
        1,
        "triggered",
        [None, Some(result("261127000999", "success", ""))],
    ));
    assert_eq!(order_ids(&row), [None, Some("261127000999".to_string())]);
}

/// Web `test_a_leg_whose_order_kite_could_not_place_carries_the_reason`.
#[test]
fn a_leg_whose_order_kite_could_not_place_carries_the_reason() {
    let reason = "Your order price is lower than the current lower circuit limit.";
    let failed = result("", "failed", reason);
    let row = mapped(kite_gtt(1, "triggered", [Some(failed), None]));
    assert_eq!(row.status, "triggered", "Kite's own status, passed through");
    assert_eq!(order_ids(&row), [None, None]);
    assert_eq!(reasons(&row), [Some(reason.to_string()), None]);
}

/// Web `test_an_active_gtt_is_unchanged`.
#[test]
fn an_active_gtt_is_unchanged() {
    let rows: Vec<KiteGtt> =
        serde_json::from_value(json!([kite_gtt(1, "active", [None, None])])).unwrap();
    let book = map_gtt_book(rows, &broker(), false);
    let row = &book[0];
    assert_eq!(
        (row.status.as_str(), row.symbol.as_str()),
        ("active", SYMBOL)
    );
    assert_eq!(row.trigger_prices, [5.0, 2000.0]);
    assert_eq!(
        row.legs.iter().map(|l| l.price).collect::<Vec<_>>(),
        [4.5, 1995.0]
    );
    assert_eq!(order_ids(row), [None, None]);
}

// ---------------------------------------------------------------- cancels

/// Web `FakeKite`: a list that leaves deleted GTTs out, and reads by id
/// that do not.
#[derive(Default)]
struct FakeKite {
    gtts: Mutex<Vec<Value>>,
    refuse_delete: AtomicBool,
    fail_read: AtomicBool,
    reads: AtomicUsize,
    /// A read by id says it was reached, then waits to be released.
    read_gate: Mutex<Option<(Arc<Notify>, Arc<Notify>)>>,
}

type Kite = Arc<FakeKite>;

fn kite_error(status: StatusCode, message: &str) -> (StatusCode, Json<Value>) {
    let body = json!({"status": "error", "message": message, "error_type": "InputException", "data": null});
    (status, Json(body))
}

async fn list(State(k): State<Kite>) -> Json<Value> {
    let listed: Vec<Value> = k
        .gtts
        .lock()
        .iter()
        .filter(|g| g["status"] != "deleted")
        .cloned()
        .collect();
    Json(json!({"status": "success", "data": listed}))
}

async fn read(State(k): State<Kite>, Path(id): Path<String>) -> (StatusCode, Json<Value>) {
    let gate = k.read_gate.lock().clone();
    if let Some((reached, release)) = gate {
        reached.notify_one();
        release.notified().await;
    }
    k.reads.fetch_add(1, Ordering::SeqCst);
    let found = k
        .gtts
        .lock()
        .iter()
        .find(|g| g["id"].as_i64() == id.parse().ok())
        .cloned();
    match found {
        Some(g) if !k.fail_read.load(Ordering::SeqCst) => (
            StatusCode::OK,
            Json(json!({"status": "success", "data": g})),
        ),
        _ => kite_error(StatusCode::NOT_FOUND, "Trigger not found"),
    }
}

async fn delete(State(k): State<Kite>, Path(id): Path<String>) -> (StatusCode, Json<Value>) {
    let mut gtts = k.gtts.lock();
    let gtt = gtts
        .iter_mut()
        .find(|g| g["id"].as_i64() == id.parse().ok());
    match gtt {
        Some(g) if !k.refuse_delete.load(Ordering::SeqCst) && g["status"] == "active" => {
            g["status"] = json!("deleted");
            let tid: i64 = id.parse().unwrap();
            (
                StatusCode::OK,
                Json(json!({"status": "success", "data": {"trigger_id": tid}})),
            )
        }
        _ => kite_error(StatusCode::BAD_REQUEST, "Trigger is not active"),
    }
}

/// Serve `k` on an ephemeral port; stopped with the runtime.
async fn serve(k: &Kite) -> String {
    let app = Router::new()
        .route("/gtt/triggers", get(list))
        .route("/gtt/triggers/{id}", get(read).delete(delete))
        .with_state(k.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    base
}

/// The fake Kite holding GTT 346576505, and an adapter on it.
async fn kite() -> (Kite, ZerodhaBroker) {
    let k: Kite = Arc::new(FakeKite::default());
    k.gtts
        .lock()
        .push(kite_gtt(346576505, "active", [None, None]));
    let base = serve(&k).await;
    (k, ZerodhaBroker::with_base_url(master(), base))
}

fn auth() -> AuthToken {
    AuthToken::new("kitekey:accesstok")
}

/// Web `_book`: the book by trigger id.
async fn book(b: &ZerodhaBroker, include_history: bool) -> HashMap<String, GttOrder> {
    b.get_gtt_book(&auth(), include_history)
        .await
        .unwrap()
        .into_iter()
        .map(|g| (g.trigger_id.clone(), g))
        .collect()
}

const TID: &str = "346576505";

/// Web `test_a_cancelled_gtt_stays_in_the_history_book_as_kite_reports_it`.
#[tokio::test]
async fn a_cancelled_gtt_stays_in_the_history_book_as_kite_reports_it() {
    let (_k, b) = kite().await;
    assert_eq!(book(&b, true).await[TID].status, "active");
    let r = b.cancel_gtt(&auth(), TID).await.unwrap();
    assert_eq!(r.trigger_id, TID);
    let row = &book(&b, true).await[TID];
    assert_eq!(row.status, "deleted");
    assert_eq!(
        (row.symbol.as_str(), &row.trigger_prices),
        (SYMBOL, &vec![5.0, 2000.0])
    );
}

/// Web `test_the_active_book_still_lists_only_gtts_that_can_fire`.
#[tokio::test]
async fn the_active_book_still_lists_only_gtts_that_can_fire() {
    let (_k, b) = kite().await;
    b.cancel_gtt(&auth(), TID).await.unwrap();
    assert!(book(&b, false).await.is_empty());
}

/// Web `test_a_cancelled_gtt_is_read_back_once_not_on_every_book`.
#[tokio::test]
async fn a_cancelled_gtt_is_read_back_once_not_on_every_book() {
    let (k, b) = kite().await;
    b.cancel_gtt(&auth(), TID).await.unwrap();
    let reads = k.reads.load(Ordering::SeqCst);
    for _ in 0..5 {
        assert_eq!(book(&b, true).await[TID].status, "deleted");
    }
    assert_eq!(k.reads.load(Ordering::SeqCst), reads);
}

/// Web `test_an_accepted_cancel_that_cannot_be_read_back_is_still_listed`.
#[tokio::test]
async fn an_accepted_cancel_that_cannot_be_read_back_is_still_listed() {
    let (k, b) = kite().await;
    k.fail_read.store(true, Ordering::SeqCst);
    b.cancel_gtt(&auth(), TID).await.unwrap();
    let row = &book(&b, true).await[TID];
    assert_eq!(row.status, "deleted");
    assert!(row.legs.is_empty());
}

/// Web `test_a_repeated_cancel_after_a_restart_lists_it_again`. What a
/// restart loses, a logout loses here too (`on_logout`).
#[tokio::test]
async fn a_repeated_cancel_after_a_restart_lists_it_again() {
    let (_k, b) = kite().await;
    b.cancel_gtt(&auth(), TID).await.unwrap();
    b.on_logout().await;
    assert!(!book(&b, true).await.contains_key(TID));
    // Kite refuses the repeat: the GTT is already cancelled.
    let e = b.cancel_gtt(&auth(), TID).await.unwrap_err();
    assert_eq!(e.client_message(), "Trigger is not active");
    assert_eq!(book(&b, true).await[TID].status, "deleted");
}

/// Web `test_a_refused_cancel_of_an_active_gtt_does_not_list_it_cancelled`.
/// Desktop addition: the refused cancel keeps nothing, so once the GTT
/// leaves Kite's list (cancelled in Kite's own app) the history book does
/// not bring back the copy read after the refusal.
#[tokio::test]
async fn a_refused_cancel_of_an_active_gtt_does_not_list_it_cancelled() {
    let (k, b) = kite().await;
    k.refuse_delete.store(true, Ordering::SeqCst);
    assert!(b.cancel_gtt(&auth(), TID).await.is_err());
    assert_eq!(book(&b, true).await[TID].status, "active");
    k.gtts.lock()[0]["status"] = json!("deleted");
    assert!(!book(&b, true).await.contains_key(TID));
}

/// Web `test_a_cancelled_gtt_kite_lists_again_is_not_duplicated`.
#[tokio::test]
async fn a_cancelled_gtt_kite_lists_again_is_not_duplicated() {
    let (k, b) = kite().await;
    b.cancel_gtt(&auth(), TID).await.unwrap();
    // A status Kite's list does show.
    k.gtts.lock()[0]["status"] = json!("cancelled");
    let rows = b.get_gtt_book(&auth(), true).await.unwrap();
    let ids: Vec<&str> = rows.iter().map(|g| g.trigger_id.as_str()).collect();
    assert_eq!(ids, [TID]);
    assert_eq!(rows[0].status, "cancelled");
}

/// The cache's race rule (`crate::cache::TtlCache`): a cancel whose read-back
/// answers after the session ended keeps nothing, so a cancelled GTT of an
/// ended session never reaches the next one's book.
#[tokio::test]
async fn a_cancel_read_back_after_the_session_ended_is_not_kept() {
    let (k, b) = kite().await;
    let (reached, release) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    *k.read_gate.lock() = Some((reached.clone(), release.clone()));
    let b = Arc::new(b);
    let cancelling = {
        let b = b.clone();
        tokio::spawn(async move { b.cancel_gtt(&auth(), TID).await })
    };
    reached.notified().await;
    b.on_logout().await;
    release.notify_one();
    cancelling.await.unwrap().unwrap();
    *k.read_gate.lock() = None;
    assert!(!book(&b, true).await.contains_key(TID));
}

/// The legs as `/api/v1/gttorderbook` sends them: `triggered_order_id` on
/// every Zerodha leg (`null` until it fires) and `rejection_reason` only on
/// the leg whose order Kite could not place.
#[tokio::test]
async fn the_book_sends_each_legs_order_and_reason() {
    let k: Kite = Arc::new(FakeKite::default());
    let reason = "Your order price is lower than the current lower circuit limit.";
    let failed = Some(result("", "failed", reason));
    let placed = Some(result("261127000999", "success", ""));
    k.gtts.lock().extend([
        kite_gtt(346576505, "triggered", [failed, None]),
        kite_gtt(346576506, "triggered", [None, placed]),
    ]);
    let base = serve(&k).await;
    let symbols = master();
    let zerodha = ZerodhaBroker::with_base_url(symbols.clone(), base);
    let t = crate::state::testing::build(
        BrokerRegistry::with_symbols(symbols, vec![Arc::new(zerodha) as Arc<dyn Broker>]),
        chrono::Utc::now(),
    );
    t.ctx.set_broker_session(Some(crate::state::BrokerSession {
        broker_id: "zerodha".into(),
        auth_token: crate::security::Secret::new("kitekey:accesstok"),
        feed_token: None,
        user_id: "<USER_ID>".into(),
        user_name: None,
        authenticated_at: t.ctx.now(),
    }));
    let reply = crate::services::gtt_service::gtt_orderbook(&t.ctx, "all").await;
    assert_eq!(reply.status, 200, "{}", reply.body);
    let rows = reply.body["data"].as_array().unwrap().clone();
    let legs = |tid: &str| rows.iter().find(|r| r["trigger_id"] == tid).unwrap()["legs"].clone();
    assert_eq!(
        legs("346576505"),
        json!([
            {"action": "SELL", "quantity": 65, "price": 4.5, "pricetype": "LIMIT",
             "product": "NRML", "triggered_order_id": null, "rejection_reason": reason},
            {"action": "SELL", "quantity": 65, "price": 1995.0, "pricetype": "LIMIT",
             "product": "NRML", "triggered_order_id": null},
        ])
    );
    let target = &legs("346576506")[1];
    assert_eq!(target["triggered_order_id"], "261127000999");
    assert!(target.get("rejection_reason").is_none());
}
