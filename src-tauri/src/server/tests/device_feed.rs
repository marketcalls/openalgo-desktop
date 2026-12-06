//! Signed-in devices on the live market data feed, through the real
//! `FeedService` and `AppAuth` (web test/test_websocket_device_auth.py and
//! test/test_websocket_device_lifetime.py; design 9; docs/mobile.md
//! section 5). The phone authenticates with `access_token`, its actions are
//! held to its scopes, and it is closed 4403 when it may no longer stream,
//! 4401 when its token lapses and 1012 when the broker session changes.

use super::*;
use crate::device_auth::socket as ds;
use crate::device_auth::testing::{signed_in_device, SignedInDevice};
use crate::device_auth::Scope;
use crate::feed::FeedService;
use futures_util::{SinkExt, StreamExt};
use std::time::Duration;
use tokio_tungstenite::tungstenite::Message;

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// The account, its key, a logged-in broker and the feed on an ephemeral
/// port: the harness, the feed (stop it at the end) and its address.
async fn feed() -> (H, String, std::sync::Arc<FeedService>, String) {
    let h = H::new();
    let key = h.setup();
    h.connect_broker();
    h.ctx()
        .pin_listener_ports(h.ctx().server_config().http_port, 0);
    h.ctx().reload_config().unwrap();
    let feed = FeedService::new(h.ctx().clone());
    assert!(matches!(
        feed.start().await,
        crate::state::ServerStatus::Running { .. }
    ));
    let url = format!("ws://{}", feed.local_addr().await.unwrap());
    (h, key, feed, url)
}

fn device(h: &H, scopes: &[Scope]) -> SignedInDevice {
    signed_in_device(h.ctx(), scopes).unwrap()
}

async fn connect(url: &str) -> Ws {
    tokio_tungstenite::connect_async(url).await.unwrap().0
}

/// The next JSON frame within five seconds; `None` on a close.
async fn recv(ws: &mut Ws) -> Option<Value> {
    loop {
        let msg = tokio::time::timeout(Duration::from_secs(5), ws.next())
            .await
            .ok()??
            .ok()?;
        match msg {
            Message::Text(t) => return serde_json::from_str(&t).ok(),
            Message::Close(_) => return None,
            _ => continue,
        }
    }
}

async fn request(ws: &mut Ws, v: Value) -> Value {
    ws.send(Message::Text(v.to_string())).await.unwrap();
    recv(ws).await.expect("a frame from the feed")
}

/// The close the server sends within `d`, skipping frames before it.
async fn closed(ws: &mut Ws, d: Duration) -> Option<(u16, String)> {
    let deadline = tokio::time::Instant::now() + d;
    loop {
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        match tokio::time::timeout(left, ws.next()).await {
            Err(_) => return None,
            Ok(Some(Ok(Message::Close(Some(f))))) => {
                return Some((u16::from(f.code), f.reason.to_string()))
            }
            Ok(Some(Ok(_))) => continue,
            Ok(_) => return Some((1006, String::new())),
        }
    }
}

fn close_of(c: (u16, &str)) -> Option<(u16, String)> {
    Some((c.0, c.1.to_string()))
}

async fn sign_in(url: &str, token: &str) -> (Ws, Value) {
    let mut ws = connect(url).await;
    let v = request(
        &mut ws,
        json!({"action": "authenticate", "access_token": token}),
    )
    .await;
    (ws, v)
}

/// Web ::test_an_access_token_authenticates_the_socket and
/// ::test_a_device_with_account_access_gets_order_updates; the review's
/// conformance case (docs/mobile.md section 5): the device frame, then the
/// actions its scopes allow.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_access_token_signs_the_socket_in_and_its_scopes_allow_streaming() {
    let (h, _key, feed, url) = feed().await;
    let phone = device(&h, &[Scope::ReadMarket, Scope::ReadAccount]);
    let mut ws = connect(&url).await;
    let auth = json!({"action": "authenticate", "access_token": phone.access_token});
    ws.send(Message::Text(auth.to_string())).await.unwrap();
    let frame = loop {
        match tokio::time::timeout(Duration::from_secs(5), ws.next()).await {
            Ok(Some(Ok(Message::Text(t)))) => break t.to_string(),
            Ok(Some(Ok(_))) => continue,
            other => panic!("no sign-in answer: {:?}", other.map(|m| m.is_some())),
        }
    };
    let v: Value = serde_json::from_str(&frame).unwrap();
    let exp = v["expires_at"].as_i64().unwrap();
    assert!(exp > h.ctx().now().timestamp(), "{}", frame);
    // The web's frame, in its key order (a dict sent as built).
    assert_eq!(
        frame,
        format!(
            "{{\"type\":\"auth\",\"status\":\"success\",\"message\":\"Authentication successful\",\
             \"broker\":\"zerodha\",\"user_id\":\"{}\",\"auth_method\":\"device\",\
             \"scopes\":[\"read:market\",\"read:account\"],\"expires_at\":{},\
             \"supported_features\":{{\"ltp\":true,\"quote\":true,\"depth\":true}}}}",
            USER, exp
        )
    );
    let v = request(
        &mut ws,
        json!({"action": "subscribe_orders", "request_id": 3}),
    )
    .await;
    assert_eq!(
        (&v["type"], &v["status"]),
        (&json!("subscribe_orders"), &json!("success"))
    );
    let v = request(
        &mut ws,
        json!({"action": "subscribe", "symbol": "SBIN", "exchange": "NSE", "mode": 1}),
    )
    .await;
    assert_eq!(
        v["type"], "subscribe",
        "held to the source, not refused: {}",
        v
    );
    let v = request(&mut ws, json!({"action": "ping"})).await;
    assert_eq!(v["type"], "pong");
    let v = request(&mut ws, json!({"action": "get_broker_info"})).await;
    assert_eq!(v["status"], "success", "{}", v);
    drop(ws);
    feed.stop().await;
}

/// Web ::test_a_device_without_market_data_cannot_subscribe,
/// ::test_the_type_alias_cannot_step_around_the_check and
/// ::test_an_action_outside_the_table_is_refused_for_device_sockets.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_device_is_held_to_its_scopes_and_the_action_table() {
    let (h, _key, feed, url) = feed().await;
    let phone = device(&h, &[Scope::ReadAccount]);
    let (mut ws, v) = sign_in(&url, &phone.access_token).await;
    assert_eq!(v["scopes"], json!(["read:account"]), "{}", v);
    let v = request(
        &mut ws,
        json!({"action": "subscribe", "symbol": "SBIN", "exchange": "NSE", "request_id": 9}),
    )
    .await;
    assert_eq!(
        v,
        json!({"status": "error", "code": "NOT_PERMITTED", "message": ds::NO_MARKET, "request_id": 9})
    );
    let v = request(&mut ws, json!({"type": "unsubscribe_all"})).await;
    assert_eq!(
        (&v["code"], &v["message"]),
        (&json!("NOT_PERMITTED"), &json!(ds::NO_MARKET))
    );
    let v = request(&mut ws, json!({"action": "placeorder"})).await;
    assert_eq!(
        (&v["code"], &v["message"]),
        (&json!("NOT_PERMITTED"), &json!(ds::NOT_FOR_DEVICES))
    );
    let v = request(&mut ws, json!({"action": "subscribe_orders"})).await;
    assert_eq!(v["status"], "success", "{}", v);
    drop(ws);
    feed.stop().await;
}

/// The review's release gate: a device signed out on Connected devices is
/// closed 4403 at once, an API-key client beside it is not touched, and a
/// device on a switch turned off is closed 4403 too (web
/// ::test_device_revoke_closes_every_socket_of_that_device_and_no_other,
/// ::test_turned_off_on_the_bus_closes_every_device_socket_and_no_api_key_socket).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sign_out_or_the_switch_turned_off_closes_the_device_4403() {
    let (h, key, feed, url) = feed().await;
    let first = device(&h, &[Scope::ReadMarket]);
    let second = device(&h, &[Scope::ReadMarket]);
    let (mut a, v) = sign_in(&url, &first.access_token).await;
    assert_eq!(v["auth_method"], "device", "{}", v);
    let (mut b, v) = sign_in(&url, &second.access_token).await;
    assert_eq!(v["auth_method"], "device", "{}", v);
    let mut keyed = connect(&url).await;
    let v = request(
        &mut keyed,
        json!({"action": "authenticate", "api_key": key}),
    )
    .await;
    assert_eq!(v["status"], "success", "{}", v);

    crate::device_auth::service::sign_out::sign_out(h.ctx(), &first.device_id, "signed_out")
        .unwrap();
    assert_eq!(
        closed(&mut a, Duration::from_secs(5)).await,
        close_of(ds::CLOSE_SIGNED_OUT)
    );
    let v = request(&mut b, json!({"action": "ping"})).await;
    assert_eq!(v["type"], "pong", "the other device stays: {}", v);

    crate::device_auth::settings::change(h.ctx(), &json!({"enabled": false}), USER).unwrap();
    assert_eq!(
        closed(&mut b, Duration::from_secs(5)).await,
        close_of(ds::CLOSE_TURNED_OFF)
    );
    let v = request(&mut keyed, json!({"action": "ping"})).await;
    assert_eq!(v["type"], "pong", "an API-key client stays: {}", v);
    feed.stop().await;
}

/// Design 9.4 and 9.5: a broker session change closes a device 1012 with
/// no error frame; a logout (OpenAlgo locked) closes it 4403, and a device
/// that connects while locked is told so and closed 4403 (design R6: the
/// app keeps its tokens).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_broker_change_closes_1012_and_a_lock_4403() {
    let (h, _key, feed, url) = feed().await;
    let phone = device(&h, &[Scope::ReadMarket]);
    let (mut ws, v) = sign_in(&url, &phone.access_token).await;
    assert_eq!(v["auth_method"], "device", "{}", v);
    h.connect_broker();
    assert_eq!(
        closed(&mut ws, Duration::from_secs(5)).await,
        close_of(ds::CLOSE_BROKER_CHANGED)
    );

    let (mut ws, v) = sign_in(&url, &phone.access_token).await;
    assert_eq!(v["auth_method"], "device", "after the new session: {}", v);
    AuthService::lock_everything(h.ctx()).await;
    assert_eq!(
        closed(&mut ws, Duration::from_secs(5)).await,
        close_of(ds::CLOSE_LOCKED)
    );

    let (mut ws, v) = sign_in(&url, &phone.access_token).await;
    assert_eq!(
        (&v["code"], &v["message"]),
        (
            &json!("AUTHENTICATION_ERROR"),
            &json!(crate::device_auth::service::NOT_READY_LOCKED)
        )
    );
    assert_eq!(
        closed(&mut ws, Duration::from_secs(5)).await,
        close_of(ds::CLOSE_LOCKED)
    );
    feed.stop().await;
}

/// Web ::test_a_device_socket_cannot_switch_to_the_api_key,
/// ::test_an_api_key_socket_cannot_switch_to_a_token and
/// ::test_the_third_failure_closes_the_socket.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_socket_never_switches_method_and_the_third_refusal_closes_it() {
    let (h, key, feed, url) = feed().await;
    let phone = device(&h, &[Scope::ReadMarket]);
    let (mut ws, _) = sign_in(&url, &phone.access_token).await;
    let v = request(&mut ws, json!({"action": "authenticate", "api_key": key})).await;
    assert_eq!(v["message"], ds::OTHER_WAY, "{}", v);
    let mut keyed = connect(&url).await;
    request(
        &mut keyed,
        json!({"action": "authenticate", "api_key": key}),
    )
    .await;
    let v = request(
        &mut keyed,
        json!({"action": "authenticate", "access_token": phone.access_token}),
    )
    .await;
    assert_eq!(v["message"], ds::OTHER_WAY, "{}", v);

    let mut junk = connect(&url).await;
    for i in 0..3 {
        let v = request(
            &mut junk,
            json!({"action": "authenticate", "access_token": format!("e30.e30.junk{}", i)}),
        )
        .await;
        assert_eq!(
            (&v["code"], &v["message"]),
            (
                &json!("AUTHENTICATION_ERROR"),
                &json!(crate::device_auth::guard::NOT_VALID)
            )
        );
    }
    assert_eq!(
        closed(&mut junk, Duration::from_secs(5)).await,
        close_of(ds::CLOSE_FAILED)
    );
    feed.stop().await;
}

/// Web ::test_reauthenticating_with_the_same_device_renews_the_socket and
/// ::test_a_device_socket_past_its_expiry_is_refused_before_the_sweep; a
/// wake makes a lapsed socket close 4401 at once (its timer runs on the
/// monotonic clock, which a sleep held back).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_renewal_keeps_the_socket_and_a_lapsed_one_is_closed_after_a_wake() {
    let (h, _key, feed, url) = feed().await;
    let phone = device(&h, &[Scope::ReadMarket, Scope::ReadAccount]);
    let (mut ws, _) = sign_in(&url, &phone.access_token).await;
    h.t.clock.advance(chrono::Duration::seconds(300));
    let (s, tokens) = super::device_oauth::refresh(&h, &phone.refresh_token).await;
    assert_eq!(s, StatusCode::OK, "{}", tokens);
    let v = request(
        &mut ws,
        json!({"action": "authenticate", "access_token": tokens["access_token"]}),
    )
    .await;
    assert_eq!(v["message"], "Sign-in renewed", "{}", v);
    assert_eq!(v["reauthenticated"], true);
    assert_eq!(v["auth_method"], "device");
    assert!(v.get("dropped").is_none(), "nothing was dropped: {}", v);

    h.t.clock.advance(chrono::Duration::seconds(
        crate::device_auth::tokens::ACCESS_TTL + ds::EXPIRY_GRACE + 1,
    ));
    let v = request(&mut ws, json!({"action": "subscribe_orders"})).await;
    assert_eq!(
        (&v["code"], &v["message"]),
        (&json!("AUTHENTICATION_ERROR"), &json!(ds::LAPSED))
    );
    crate::services::lifecycle::wake::woke(h.ctx(), Duration::from_secs(3600)).await;
    assert_eq!(
        closed(&mut ws, Duration::from_secs(5)).await,
        close_of(ds::CLOSE_EXPIRED)
    );
    feed.stop().await;
}

/// Design 9.4: a device socket is closed 4401 `sign-in expired` once its
/// token's expiry and the grace have passed, so the app refreshes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_expiry_timer_closes_the_device_4401() {
    let (h, _key, feed, url) = feed().await;
    let phone = device(&h, &[Scope::ReadMarket]);
    // One second of grace left when it signs in.
    h.t.clock.advance(chrono::Duration::seconds(
        crate::device_auth::tokens::ACCESS_TTL + ds::EXPIRY_GRACE - 1,
    ));
    let (mut ws, v) = sign_in(&url, &phone.access_token).await;
    assert_eq!(v["auth_method"], "device", "{}", v);
    assert_eq!(
        closed(&mut ws, Duration::from_secs(5)).await,
        close_of(ds::CLOSE_EXPIRED)
    );
    feed.stop().await;
}

/// Security review of the guard fix (6b9b5efdd): over a spent resource
/// guard only a valid token keeps a socket. A genuine token's refusal (here
/// a signed-out device's) closes it at once, as junk does, not after the
/// third. A thread keeps the loopback caller's guard spent meanwhile, so the
/// one-second window cannot roll over under the test.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn over_a_spent_guard_any_refused_sign_in_closes_the_socket() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let (h, _key, feed, url) = feed().await;
    let phone = device(&h, &[Scope::ReadMarket]);
    crate::device_auth::service::sign_out::sign_out(h.ctx(), &phone.device_id, "signed_out")
        .unwrap();
    let mut ws = connect(&url).await;
    let stop = std::sync::Arc::new(AtomicBool::new(false));
    let spender = {
        let (ctx, stop) = (h.ctx().clone(), stop.clone());
        std::thread::spawn(move || {
            let me: std::net::IpAddr = "127.0.0.1".parse().unwrap();
            while !stop.load(Ordering::Relaxed) {
                for _ in 0..2000 {
                    crate::server::middleware::within_guard(&ctx, me);
                }
                std::thread::sleep(Duration::from_millis(1));
            }
        })
    };
    ws.send(Message::Text(
        json!({"action": "authenticate", "access_token": phone.access_token}).to_string(),
    ))
    .await
    .unwrap();
    let close = closed(&mut ws, Duration::from_secs(5)).await;
    stop.store(true, Ordering::Relaxed);
    spender.join().unwrap();
    assert_eq!(close, close_of(ds::CLOSE_FAILED));
    feed.stop().await;
}
