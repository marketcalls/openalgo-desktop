//! The API Key page's two POSTs (web `test/test_apikey_session_identity.py`,
//! openalgo#2699): Regenerate and the order mode change only the signed-in
//! account, the page posts `{}` and `{"mode": ...}`, and nothing a request
//! names picks the account. And what the page is told when the order mode
//! cannot be read (openalgo#2702).

use super::*;
use crate::db::sqlite::api_keys;
use crate::services::apikey_service::ApiKeyService;

const ANOTHER_ACCOUNT: &str =
    "This request names an account other than the one signed in. Reload the page and try again.";
const UNREADABLE_BODY: &str = "The request could not be read. Reload the page and try again.";
const INVALID_MODE: &str = "Invalid mode. Must be \"auto\" or \"semi_auto\"";

/// The stored key row: (key, order mode), to show a refusal changed
/// nothing.
fn row(h: &H) -> (String, Option<String>) {
    let key = ApiKeyService::current(h.ctx())
        .unwrap()
        .unwrap()
        .expose()
        .to_string();
    let mode = api_keys::get_order_mode(&h.ctx().sqlite.conn().unwrap()).unwrap();
    (key, mode)
}

/// A signed-in page posting `body` (raw bytes) as `content_type`.
async fn post_raw(
    h: &H,
    path: &str,
    content_type: &str,
    body: &str,
    session: &(String, String),
) -> (StatusCode, Value) {
    let r = Request::builder()
        .method(Method::POST)
        .uri(path)
        .header(header::CONTENT_TYPE, content_type)
        .body(Body::from(body.to_string()))
        .unwrap();
    h.json(with_session(r, &session.0, Some(&session.1))).await
}

async fn post(h: &H, path: &str, body: Value, session: &(String, String)) -> (StatusCode, Value) {
    post_raw(h, path, "application/json", &body.to_string(), session).await
}

/// Web `test_regenerating_for_another_account_is_refused_and_changes_no_key`,
/// `test_switching_another_accounts_order_mode_is_refused` and
/// `test_a_user_id_that_is_not_the_signed_in_account_is_refused`: any
/// `user_id` but the signed-in name, whatever its type or case, is refused
/// with 403 on both routes and nothing changes.
#[tokio::test]
async fn a_request_naming_another_account_is_refused_and_changes_nothing() {
    let h = H::new();
    h.setup();
    ApiKeyService::set_order_mode(h.ctx(), "semi_auto").unwrap();
    let session = h.session(true);
    let before = row(&h);
    for named in [
        json!("other"),
        json!("nobody-by-this-name"),
        Value::Null,
        json!(7),
        json!(["trader"]),
        json!({"name": "trader"}),
        json!("Trader"),
        json!(""),
    ] {
        let (s, v) = post(&h, "/apikey", json!({"user_id": named}), &session).await;
        assert_eq!(
            (s, &v),
            (StatusCode::FORBIDDEN, &json!({"error": ANOTHER_ACCOUNT})),
            "regenerate naming {named}"
        );
        let (s, v) = post(
            &h,
            "/apikey/mode",
            json!({"user_id": named, "mode": "auto"}),
            &session,
        )
        .await;
        assert_eq!(
            (s, &v),
            (StatusCode::FORBIDDEN, &json!({"error": ANOTHER_ACCOUNT})),
            "mode naming {named}"
        );
        assert_eq!(row(&h), before, "nothing changed for {named}");
    }
}

/// Web `test_a_body_that_is_not_a_json_object_is_refused`: a list, a
/// string, a number, `null`, malformed JSON, plain text and a form are
/// refused with 400 on both routes, and nothing changes.
#[tokio::test]
async fn a_body_that_is_not_a_json_object_is_refused() {
    let h = H::new();
    h.setup();
    let session = h.session(true);
    let before = row(&h);
    for path in ["/apikey", "/apikey/mode"] {
        for (content_type, body) in [
            ("application/json", "[]"),
            ("application/json", "\"auto\""),
            ("application/json", "5"),
            ("application/json", "null"),
            ("application/json", "{not json"),
            ("application/json", ""),
            ("text/plain", "mode=auto"),
            ("application/x-www-form-urlencoded", "mode=auto"),
        ] {
            let (s, v) = post_raw(&h, path, content_type, body, &session).await;
            assert_eq!(
                (s, &v),
                (StatusCode::BAD_REQUEST, &json!({"error": UNREADABLE_BODY})),
                "{path} {content_type} {body:?}"
            );
        }
        assert_eq!(row(&h), before, "{path}");
    }
}

/// Web `test_an_order_mode_that_is_not_auto_or_semi_auto_is_refused`:
/// nothing is coerced.
#[tokio::test]
async fn an_order_mode_that_is_not_exactly_auto_or_semi_auto_is_refused() {
    let h = H::new();
    h.setup();
    let session = h.session(true);
    let before = row(&h);
    let mut bodies = vec![json!({})];
    for mode in [
        json!(1),
        json!(true),
        json!(["semi_auto"]),
        json!({"mode": "semi_auto"}),
        Value::Null,
        json!(""),
        json!("SEMI_AUTO"),
        json!("semi-auto"),
        json!("semi_auto "),
        json!("manual"),
    ] {
        bodies.push(json!({ "mode": mode }));
    }
    for body in bodies {
        let (s, v) = post(&h, "/apikey/mode", body.clone(), &session).await;
        assert_eq!(
            (s, &v),
            (StatusCode::BAD_REQUEST, &json!({"error": INVALID_MODE})),
            "{body}"
        );
    }
    assert_eq!(row(&h), before);
}

/// Web `test_regenerating_changes_the_signed_in_accounts_key_only`,
/// `test_switching_order_mode_changes_the_signed_in_account_only` and
/// `test_a_body_naming_the_signed_in_account_is_accepted`: the page's own
/// bodies (`{}`, `{"mode"}`) work, and so does one naming the signed-in
/// account, as a page opened before the upgrade sends it.
#[tokio::test]
async fn the_pages_bodies_and_an_older_pages_own_name_are_accepted() {
    let h = H::new();
    let old = h.setup();
    let session = h.session(true);
    let (s, v) = post(&h, "/apikey", json!({}), &session).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let new = v["api_key"].as_str().unwrap().to_string();
    assert_eq!(new.len(), 64);
    assert_ne!(new, old);
    assert_eq!(row(&h).0, new);
    let (s, v) = post(&h, "/apikey/mode", json!({"mode": "semi_auto"}), &session).await;
    assert_eq!(
        (s, v),
        (
            StatusCode::OK,
            json!({"message": "Order mode updated to semi_auto", "mode": "semi_auto"})
        )
    );
    assert_eq!(row(&h).1.as_deref(), Some("semi_auto"));
    let (s, _) = post(&h, "/apikey/mode", json!({"mode": "auto"}), &session).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(row(&h).1.as_deref(), Some("auto"));

    let (s, v) = post(&h, "/apikey", json!({"user_id": USER}), &session).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(row(&h).0, v["api_key"].as_str().unwrap());
    let (s, _) = post(
        &h,
        "/apikey/mode",
        json!({"user_id": USER, "mode": "semi_auto"}),
        &session,
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(row(&h).1.as_deref(), Some("semi_auto"));
}

/// Web `test_a_request_with_no_signed_in_account_changes_nothing`: signed
/// out is 401 before the body is read (a malformed body still gets the
/// 401), and nothing changes. The desktop's sign-in layer answers it, with
/// the answer every signed-in route gives.
#[tokio::test]
async fn a_signed_out_request_is_refused_before_its_body_is_read() {
    let h = H::new();
    h.setup();
    let session = h.session(false);
    let before = row(&h);
    for (path, body) in [
        ("/apikey", "{}"),
        ("/apikey/mode", "{\"mode\": \"semi_auto\"}"),
        ("/apikey", "{not json"),
        ("/apikey/mode", "[]"),
    ] {
        let (s, v) = post_raw(&h, path, "application/json", body, &session).await;
        assert_eq!(s, StatusCode::UNAUTHORIZED, "{path} {body}: {v}");
    }
    assert_eq!(row(&h), before);
}

/// Web `test_a_change_without_the_csrf_token_is_refused`: with no token or
/// a forged one nothing changes; with the page's token it does.
#[tokio::test]
async fn a_change_without_the_csrf_token_is_refused() {
    let h = H::new();
    h.setup();
    let (cookie, csrf) = h.session(true);
    for (path, body) in [
        ("/apikey", json!({})),
        ("/apikey/mode", json!({"mode": "semi_auto"})),
    ] {
        let before = row(&h);
        for token in [None, Some("not-a-token")] {
            let (s, _) = h
                .json(with_session(post_json(path, body.clone()), &cookie, token))
                .await;
            assert_eq!(s, StatusCode::BAD_REQUEST, "{path} {token:?}");
            assert_eq!(row(&h), before, "{path} {token:?}");
        }
        let (s, v) = h
            .json(with_session(post_json(path, body), &cookie, Some(&csrf)))
            .await;
        assert_eq!(s, StatusCode::OK, "{path}: {v}");
        assert_ne!(row(&h), before, "{path}");
    }
}

/// openalgo#2702: the page is sent `order_mode: null` when the stored mode
/// cannot be read, never a guessed `auto`; a readable mode as stored.
#[tokio::test]
async fn the_page_is_sent_no_mode_when_it_cannot_be_read() {
    let h = H::new();
    h.setup();
    let (cookie, _) = h.session(true);
    let page = || {
        let mut r = with_session(get("/apikey"), &cookie, None);
        r.headers_mut()
            .insert(header::ACCEPT, "application/json".parse().unwrap());
        r
    };
    let set = |v: &str| {
        h.ctx()
            .sqlite
            .conn()
            .unwrap()
            .execute("UPDATE api_keys SET order_mode = ?1", [v])
            .unwrap();
        h.ctx().api_keys.clear();
    };
    set("semi_auto");
    let (s, v) = h.json(page()).await;
    assert_eq!((s, &v["order_mode"]), (StatusCode::OK, &json!("semi_auto")));
    set("SEMI_AUTO");
    let (s, v) = h.json(page()).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["order_mode"], Value::Null, "{v}");
    assert_eq!(v["has_api_key"], true);
}

/// Web `test_regenerating_moves_openalgos_own_connection_before_the_feed_closes_it`
/// (openalgo#3041): there OpenAlgo's own prices come over the live feed with
/// the API key, so a new key has to move that connection. Here stops,
/// strategies and resting Sandbox orders read the broker's feed in the
/// process and sign in nowhere: a new key leaves what they hold as it is,
/// and the next price reaches them.
#[tokio::test]
async fn a_new_key_takes_no_price_from_openalgo_itself() {
    use crate::brokers::common::streaming::{
        FeedEvent, FeedMode, FeedSubscription, NormalizedTick,
    };
    let h = H::new();
    h.setup();
    h.connect_broker();
    let feed = h.ctx().websocket.clone();
    let mut prices = feed.subscribe_ticks();
    feed.subscribe(vec![FeedSubscription {
        symbol: "SBIN".into(),
        exchange: "NSE".into(),
        token: "1".into(),
        brsymbol: "SBIN".into(),
        brexchange: "NSE".into(),
        mode: FeedMode::Ltp,
        depth: 5,
    }])
    .await
    .unwrap();
    let held = feed.subscriptions();
    let generation = h.ctx().bus.session_generation();

    let before = row(&h).0;
    let (s, _) = post(&h, "/apikey", json!({}), &h.session(true)).await;
    assert_eq!(s, StatusCode::OK);
    assert_ne!(row(&h).0, before, "the key was replaced");

    assert_eq!(held.len(), 1);
    assert_eq!(feed.subscriptions(), held);
    assert_eq!(h.ctx().bus.session_generation(), generation);
    feed.emit(Arc::new(FeedEvent::Tick(NormalizedTick {
        symbol: "SBIN".into(),
        exchange: "NSE".into(),
        mode: 1,
        ltp: 812.5,
        ..Default::default()
    })));
    let event = tokio::time::timeout(std::time::Duration::from_secs(5), prices.recv())
        .await
        .expect("the next price")
        .unwrap();
    assert!(matches!(&*event, FeedEvent::Tick(t) if t.ltp == 812.5));
}
