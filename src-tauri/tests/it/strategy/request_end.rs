//! A caller that leaves while its request is at work (`server::run_to_end`):
//! a page reloaded, a phone off the network, a client with a short timeout.
//! The HTTP library drops the handler then, so an order could reach the
//! broker and never be recorded. Every test here is a real connection to
//! the server as the app starts it.

use super::kill_switch::{kill, live_orders, live_straddle, straddle};
use super::*;
use axum::body::Body;
use axum::http::{Method, Request};
use http_body_util::BodyExt;
use openalgo_desktop_lib::brokers::mock::PlaceGate;
use openalgo_desktop_lib::server::ServerHandle;
use openalgo_desktop_lib::services::live_owner::LiveOwner;
use openalgo_desktop_lib::strategy::store::{ClaimOutcome, OrderRow};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

/// The app's own server on a free port.
async fn serve(a: &App) -> ServerHandle {
    a.ctx.pin_listener_ports(0, 0);
    openalgo_desktop_lib::server::start(a.ctx.clone())
        .await
        .unwrap_or_else(|s| panic!("the server did not start: {s:?}"))
}

/// Send `req` on a connection of its own, saying the body has `more` bytes
/// than it has.
async fn send_promising(s: &ServerHandle, req: Request<Body>, more: usize) -> TcpStream {
    let (head, body) = req.into_parts();
    let body = body.collect().await.unwrap().to_bytes();
    let mut text = format!(
        "{} {} HTTP/1.1\r\nhost: {}\r\nconnection: close\r\ncontent-length: {}\r\n",
        head.method,
        head.uri,
        s.addr,
        body.len() + more
    );
    for (name, value) in &head.headers {
        text.push_str(&format!("{}: {}\r\n", name, value.to_str().unwrap()));
    }
    text.push_str("\r\n");
    let mut c = TcpStream::connect(s.addr).await.unwrap();
    c.write_all(text.as_bytes()).await.unwrap();
    c.write_all(&body).await.unwrap();
    c
}

async fn send(s: &ServerHandle, req: Request<Body>) -> TcpStream {
    send_promising(s, req, 0).await
}

fn post(a: &App, path: &str, body: Value) -> Request<Body> {
    a.req(Method::POST, path, Some(body), true)
}

/// The caller closes its connection, and the server has had the time to
/// notice.
async fn leave(c: TcpStream) {
    drop(c);
    tokio::time::sleep(Duration::from_millis(400)).await;
}

async fn answer(mut c: TcpStream) -> String {
    let mut all = Vec::new();
    tokio::time::timeout(Duration::from_secs(20), c.read_to_end(&mut all))
        .await
        .expect("no answer")
        .unwrap();
    String::from_utf8(all).unwrap()
}

/// Hold every order at the broker from now on.
pub(super) fn hold_orders(a: &App) -> Arc<PlaceGate> {
    let gate = Arc::new(PlaceGate::default());
    *a.mock.place_gate.lock() = Some(gate.clone());
    gate
}

pub(super) async fn at_the_broker(gate: &PlaceGate) {
    tokio::time::timeout(Duration::from_secs(20), gate.entered.notified())
        .await
        .expect("no order reached the broker");
}

/// The broker answers the order it holds, and every later one at once.
pub(super) fn let_go(a: &App, gate: &PlaceGate) {
    *a.mock.place_gate.lock() = None;
    gate.release.notify_one();
}

/// Whether `f` holds within ten seconds.
async fn soon(mut f: impl FnMut() -> bool) -> bool {
    for _ in 0..1000 {
        if f() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    f()
}

/// A Live order of an API client.
fn order(a: &App) -> Request<Body> {
    a.ctx.sqlite.set_analyze_mode(false).unwrap();
    let body = json!({
        "apikey": a.key, "strategy": "alerts", "symbol": "SBIN", "exchange": "NSE",
        "action": "BUY", "pricetype": "MARKET", "product": "MIS", "quantity": "1",
    });
    Request::builder()
        .method(Method::POST)
        .uri("/api/v1/placeorder")
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

/// The order log's rows that name an order id the broker gave.
fn recorded(a: &App) -> usize {
    let rows = a.ctx.logs.recent_order_logs(50).unwrap();
    rows.iter().filter(|r| r.2.contains("MOCK-")).count()
}

/// Every order of the run has the broker's id and is working there.
pub(super) fn all_answered(orders: &[OrderRow]) -> bool {
    orders
        .iter()
        .all(|o| o.broker_order_id.is_some() && o.status == "open")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_order_is_recorded_when_its_caller_leaves_before_the_broker_answers() {
    let a = app();
    let s = serve(&a).await;
    let gate = hold_orders(&a);
    let caller = send(&s, order(&a)).await;
    at_the_broker(&gate).await;
    leave(caller).await;
    let_go(&a, &gate);
    assert!(
        soon(|| recorded(&a) == 1).await,
        "the broker has an order OpenAlgo never recorded: {:?}",
        a.ctx.logs.recent_order_logs(10)
    );
    assert_eq!(live_orders(&a).len(), 1);
}

/// Four legs, and the page is closed while the second is at the broker.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_start_goes_on_to_its_last_leg_when_its_page_is_closed() {
    let a = app();
    let m = a.ctx.strategy.clone();
    let mut legs = straddle();
    for id in [3, 4] {
        let mut leg = legs[id - 3].clone();
        leg["id"] = json!(id);
        leg["atm_offset"] = json!("OTM2");
        legs.as_array_mut().unwrap().push(leg);
    }
    let cfg = config("Four legs", legs, json!({}));
    let sid = m.store.create_strategy(USER, &cfg).unwrap().0.id;
    m.store.set_live_enabled(sid, USER, true).unwrap();
    a.ctx.sqlite.set_analyze_mode(false).unwrap();
    let s = serve(&a).await;
    let gate = hold_orders(&a);
    let start = format!("/strategy/api/strategies/{}/start", sid);
    let page = send(&s, post(&a, &start, json!({"mode": "live"}))).await;
    at_the_broker(&gate).await;
    gate.release.notify_one();
    at_the_broker(&gate).await;
    leave(page).await;
    let_go(&a, &gate);

    let run = m.store.get_strategy(sid, USER).unwrap().unwrap();
    let run = run.current_run_id.unwrap();
    let settled = || {
        let orders = m.store.list_orders(run).unwrap();
        orders.len() == 4 && all_answered(&orders)
    };
    assert!(
        soon(settled).await,
        "a leg was left without its answer: {:?}",
        m.store.list_orders(run).unwrap()
    );
    // The run in memory follows its rows a moment later.
    let legs = || m.state.snapshot(run).unwrap().legs;
    assert!(
        soon(|| legs().values().all(|l| l.entry_status == "open")).await,
        "{:?}",
        legs()
    );
}

/// A Stop whose first exit is at the broker when the page is closed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_sends_every_exit_when_its_page_is_closed() {
    let a = app();
    let (sid, _, run) = live_straddle(&a).await;
    let m = a.ctx.strategy.clone();
    let s = serve(&a).await;
    let gate = hold_orders(&a);
    let stop = format!("/strategy/api/strategies/{}/stop", sid);
    let page = send(&s, post(&a, &stop, json!({}))).await;
    at_the_broker(&gate).await;
    leave(page).await;
    let_go(&a, &gate);
    let exits = || -> Vec<OrderRow> {
        let orders = m.store.list_orders(run).unwrap();
        orders.into_iter().filter(|o| o.kind != "entry").collect()
    };
    assert!(
        soon(|| exits().len() == 2 && all_answered(&exits())).await,
        "a position is left without its exit: {:?}",
        exits()
    );
    assert_eq!(live_orders(&a).len(), 4, "two entries, one exit each");
}

/// The kill switch waits for the run of a start that is under way; the page
/// is closed meanwhile.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_kill_switch_stops_the_run_it_waits_for_when_its_page_is_closed() {
    let a = app();
    let m = a.ctx.strategy.clone();
    let cfg = config("Straddle", straddle(), json!({}));
    let row = m.store.create_strategy(USER, &cfg).unwrap().0;
    let s = serve(&a).await;
    let claim = openalgo_desktop_lib::strategy::store::StartClaim {
        revision: row.revision,
        live: false,
        webhook: false,
    };
    assert_eq!(
        m.store.claim_strategy_for_run(row.id, claim).unwrap(),
        ClaimOutcome::Claimed
    );
    let page = send(&s, post(&a, &kill(row.id), json!({}))).await;
    let locked = || {
        let row = m.store.get_strategy(row.id, USER).unwrap().unwrap();
        row.webhook_locked
    };
    assert!(soon(locked).await);
    leave(page).await;
    let owner = LiveOwner::new("sandbox", "");
    let run = m
        .store
        .create_run(row.id, "sandbox", &owner, "webhook", None, None)
        .unwrap();
    m.store
        .set_strategy_status(row.id, "running", Some(run))
        .unwrap();
    let asked = || {
        let run = m.store.get_run(run).unwrap().unwrap();
        run.stop_requested_reason.as_deref() == Some("manual")
    };
    assert!(
        soon(asked).await,
        "the webhook is locked and the run was left open"
    );
}

/// A caller that leaves before it has sent its whole body has asked for
/// nothing, even when what arrived is a whole order.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_caller_that_leaves_while_sending_places_nothing() {
    let a = app();
    let s = serve(&a).await;
    let caller = send_promising(&s, order(&a), 40).await;
    leave(caller).await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(live_orders(&a).is_empty(), "{:?}", live_orders(&a));
}

/// The handler fails after the order reached the broker: the caller is told
/// to look before it sends the order again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_failure_after_an_order_was_sent_is_answered() {
    let a = app();
    let s = serve(&a).await;
    *a.mock.panic_after_place.lock() = true;
    let r = answer(send(&s, order(&a)).await).await;
    assert!(r.starts_with("HTTP/1.1 500"), "{r:?}");
    assert!(
        r.contains("check the order book before sending it again"),
        "{r}"
    );
    assert!(r.contains("x-content-type-options: nosniff"), "{r}");
}

/// Quitting while an order is at the broker, its caller already gone: the
/// quit waits for the answer, and the order is recorded.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_quit_waits_for_an_order_on_its_way() {
    let a = app();
    let s = serve(&a).await;
    let gate = hold_orders(&a);
    let caller = send(&s, order(&a)).await;
    at_the_broker(&gate).await;
    leave(caller).await;
    let ctx = a.ctx.clone();
    let quit = tokio::spawn(async move {
        s.stop().await;
        ctx.shutdown().await;
    });
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert!(!quit.is_finished(), "the quit left an order on its way");
    let_go(&a, &gate);
    tokio::time::timeout(Duration::from_secs(30), quit)
        .await
        .expect("the quit never ended")
        .unwrap();
    assert_eq!(recorded(&a), 1, "the order was not recorded");
}

/// A caller still there when the app is quitting gets the broker's answer,
/// also when it comes after the five seconds the server itself waits.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_caller_waiting_at_a_quit_gets_its_answer() {
    let a = app();
    let s = serve(&a).await;
    let gate = hold_orders(&a);
    let caller = send(&s, order(&a)).await;
    at_the_broker(&gate).await;
    let ctx = a.ctx.clone();
    let quit = tokio::spawn(async move {
        s.stop().await;
        ctx.shutdown().await;
    });
    tokio::time::sleep(Duration::from_secs(6)).await;
    let_go(&a, &gate);
    let r = answer(caller).await;
    assert!(r.starts_with("HTTP/1.1 200"), "{r}");
    assert!(r.contains(r#""orderid":"MOCK-1""#), "{r}");
    tokio::time::timeout(Duration::from_secs(30), quit)
        .await
        .expect("the quit never ended")
        .unwrap();
}
