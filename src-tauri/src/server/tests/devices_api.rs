//! `/devices/api/*` over the full router (`routes::devices::session_api`;
//! web test/test_devices_api.py, design 6.7).

use super::device_oauth::{fresh_session, from_device, on, signed_in, start, MOBILE};
use super::*;

/// Whether the session behind `cookie` still exists (not signed out).
fn has_session(h: &H, cookie: &str) -> bool {
    h.ctx()
        .sessions
        .get(cookie.trim_start_matches("session="), h.ctx().now())
        .is_some()
}

const PATHS: [(&str, &str); 8] = [
    ("GET", "/devices/api/catalogue"),
    ("POST", "/devices/api/request/lookup"),
    ("POST", "/devices/api/confirm-password"),
    ("POST", "/devices/api/request/approve"),
    ("POST", "/devices/api/request/deny"),
    ("GET", "/devices/api/list"),
    ("POST", "/devices/api/abc/sign-out"),
    ("POST", "/devices/api/sign-out-all"),
];

fn call(method: &str, path: &str, body: Value, cookie: &str, csrf: &str) -> Request<Body> {
    let r = if method == "GET" {
        get(path)
    } else {
        post_json(path, body)
    };
    with_session(r, cookie, Some(csrf))
}

/// Web ::test_every_route_needs_a_sign_in and ::test_every_answer_is_not_stored.
#[tokio::test]
async fn every_route_needs_a_sign_in_and_no_answer_is_stored() {
    let h = H::new();
    on(&h);
    let (anon, anon_csrf) = h.session(false);
    let (cookie, csrf) = h.session(true);
    for (method, path) in PATHS {
        let (s, _) = h
            .json(call(method, path, json!({}), &anon, &anon_csrf))
            .await;
        assert_eq!(s, StatusCode::UNAUTHORIZED, "{} {}", method, path);
        let (_, headers, _) = h.send(call(method, path, json!({}), &cookie, &csrf)).await;
        assert_eq!(
            headers[header::CACHE_CONTROL],
            "no-store",
            "{} {}",
            method,
            path
        );
    }
}

/// Web ::test_the_catalogue_lists_the_scopes_with_labels_and_default_ticks
/// and ::test_the_catalogue_says_when_there_is_no_api_key_or_the_check_is_stale.
#[tokio::test]
async fn the_catalogue_lists_the_scopes_and_what_the_page_must_ask() {
    let h = H::new();
    on(&h);
    let (cookie, csrf) = h.session(true);
    let (s, v) = h
        .json(call(
            "GET",
            "/devices/api/catalogue",
            json!({}),
            &cookie,
            &csrf,
        ))
        .await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert_eq!(v["status"], "success");
    let names: Vec<&str> = v["scopes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        ["read:market", "read:account", "write:orders", "read:charts"]
    );
    assert_eq!(v["scopes"][2]["default_ticked"], false);
    assert_eq!(
        v["scopes"][3]["grantable"].as_bool(),
        Some(crate::device_auth::charts::offered()),
        "Charts follows chart sync's one switch"
    );
    assert_eq!(v["has_api_key"], true);
    assert_eq!(v["password_fresh"], false);
    assert_eq!(v["password_needs_totp"], false);
    assert_eq!(v["approvals_locked"], false);
    assert_eq!(
        (
            v["device_auth_enabled"].as_bool(),
            v["write_enabled"].as_bool()
        ),
        (Some(true), Some(true))
    );
    let (fresh, fresh_csrf) = fresh_session(&h);
    let (_, v) = h
        .json(call(
            "GET",
            "/devices/api/catalogue",
            json!({}),
            &fresh,
            &fresh_csrf,
        ))
        .await;
    assert_eq!(v["password_fresh"], true);
}

/// Web ::test_lookup_on_the_same_network_shows_the_code,
/// ::test_lookup_on_a_different_network_leaves_the_code_out and
/// ::test_lookup_of_an_unknown_code_says_it_has_expired.
#[tokio::test]
async fn lookup_shows_the_code_on_the_same_network_only() {
    let h = H::new();
    on(&h);
    let started = start(&h).await;
    let code = started["user_code"].as_str().unwrap();
    let (cookie, csrf) = h.session(true);
    let lookup = |code: &str| {
        call(
            "POST",
            "/devices/api/request/lookup",
            json!({ "user_code": code }),
            &cookie,
            &csrf,
        )
    };
    let (s, v) = h.json(lookup(code)).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert_eq!(v["request"]["user_code"], code);
    assert_eq!(v["request"]["client_id"], MOBILE);
    assert_eq!(v["request"]["same_network"], true);
    let (s, v) = h.json(from_device(&h, lookup(code), "203.0.113.9")).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert!(v["request"].get("user_code").is_none(), "{}", v);
    assert_eq!(v["request"]["same_network"], false);
    let (s, v) = h.json(lookup("ZZZZ-ZZZZ")).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert_eq!(v["reason"], "gone");
    assert_eq!(
        v["message"],
        "This code has expired or was already used. Start the sign-in again on your device."
    );
}

/// Web ::test_a_wrong_password_is_refused_with_a_sentence and
/// ::test_five_wrong_passwords_lock_approvals (the lock is per source on
/// Desktop, design 2.9).
#[tokio::test]
async fn wrong_passwords_are_refused_and_five_lock_approvals() {
    let h = H::new();
    on(&h);
    let (cookie, csrf) = h.session(true);
    let confirm = |pw: &str| {
        call(
            "POST",
            "/devices/api/confirm-password",
            json!({ "password": pw }),
            &cookie,
            &csrf,
        )
    };
    let (s, v) = h.json(confirm("nope")).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(v["reason"], "wrong");
    assert_eq!(v["message"], "That password is not right. Try again.");
    for _ in 0..3 {
        let (_, v) = h.json(confirm("nope")).await;
        assert_eq!(v["reason"], "wrong");
    }
    // The confirmation's own limit is five a minute: the fifth wrong one
    // locks approvals.
    let (s, v) = h.json(confirm("nope")).await;
    assert_eq!(
        (s, v["reason"].as_str()),
        (StatusCode::FORBIDDEN, Some("locked"))
    );
    // Five wrong answers also spent that session's own budget, so it was
    // signed out (desktop, security audit 2026-12-21, M5); the trader's
    // other session on this computer sees approvals locked.
    assert!(!has_session(&h, &cookie));
    let (s, _) = h.json(confirm(PASSWORD)).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (other_cookie, other_csrf) = h.session(true);
    let (_, v) = h
        .json(call(
            "GET",
            "/devices/api/catalogue",
            json!({}),
            &other_cookie,
            &other_csrf,
        ))
        .await;
    assert_eq!(v["approvals_locked"], true);
}

/// Web ::test_a_sign_in_without_a_broker_login_can_look_up_confirm_and_approve:
/// the right password stamps the session and the approval goes through.
#[tokio::test]
async fn a_confirmed_password_approves_without_a_broker_login() {
    let h = H::new();
    on(&h);
    let started = start(&h).await;
    let (cookie, csrf) = h.session(true);
    let approve = || {
        call(
            "POST",
            "/devices/api/request/approve",
            json!({"user_code": started["user_code"], "scopes": ["read:market"]}),
            &cookie,
            &csrf,
        )
    };
    let (s, v) = h.json(approve()).await;
    assert_eq!(
        (s, v["reason"].as_str()),
        (StatusCode::FORBIDDEN, Some("not_fresh"))
    );
    let r = call(
        "POST",
        "/devices/api/confirm-password",
        json!({ "password": PASSWORD }),
        &cookie,
        &csrf,
    );
    let (s, v) = h.json(r).await;
    assert_eq!(
        (s, v),
        (
            StatusCode::OK,
            json!({"status": "success", "password_fresh": true})
        )
    );
    let (s, v) = h.json(approve()).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert_eq!(
        v["message"],
        "Done. Go back to your device; it signs in within a few seconds."
    );
}

/// Web ::test_while_off_no_request_is_looked_up_or_approved and
/// ::test_while_off_the_devices_are_listed_and_signed_out.
#[tokio::test]
async fn while_off_nothing_is_approved_but_devices_are_listed_and_signed_out() {
    let h = H::new();
    on(&h);
    let tokens = signed_in(&h, &["read:market"]).await;
    let started = start(&h).await;
    crate::device_auth::settings::change(h.ctx(), &json!({"enabled": false}), USER).unwrap();
    let (cookie, csrf) = fresh_session(&h);
    let body = json!({"user_code": started["user_code"], "scopes": ["read:market"]});
    for path in [
        "/devices/api/request/lookup",
        "/devices/api/request/approve",
    ] {
        let (s, v) = h
            .json(call("POST", path, body.clone(), &cookie, &csrf))
            .await;
        assert_eq!(
            (s, v["reason"].as_str()),
            (StatusCode::FORBIDDEN, Some("turned_off")),
            "{}",
            path
        );
    }
    let (s, v) = h
        .json(call("GET", "/devices/api/list", json!({}), &cookie, &csrf))
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["active"].as_array().unwrap().len(), 1, "{}", v);
    let path = format!(
        "/devices/api/{}/sign-out",
        tokens["device_id"].as_str().unwrap()
    );
    let (s, v) = h.json(call("POST", &path, json!({}), &cookie, &csrf)).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert_eq!(
        v["message"],
        "Signed out. That device has to sign in again to use OpenAlgo."
    );
    let (s, v) = h.json(call("POST", &path, json!({}), &cookie, &csrf)).await;
    assert_eq!(
        (s, v["reason"].as_str()),
        (StatusCode::NOT_FOUND, Some("unknown_device"))
    );
}

/// Web ::test_deny and ::test_deny_of_an_unknown_code_says_it_has_expired.
#[tokio::test]
async fn deny_ends_the_request_once() {
    let h = H::new();
    on(&h);
    let started = start(&h).await;
    let (cookie, csrf) = h.session(true);
    let deny = || {
        call(
            "POST",
            "/devices/api/request/deny",
            json!({"user_code": started["user_code"]}),
            &cookie,
            &csrf,
        )
    };
    let (s, v) = h.json(deny()).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert_eq!(
        v["message"],
        "Denied. That device cannot sign in with this code."
    );
    let (s, v) = h.json(deny()).await;
    assert_eq!(
        (s, v["reason"].as_str()),
        (StatusCode::NOT_FOUND, Some("gone"))
    );
}

/// Web ::test_sign_out_all and ::test_only_a_true_flag_replaces_the_signing_key.
#[tokio::test]
async fn sign_out_all_ends_every_device_and_replaces_the_key_only_when_asked() {
    let h = H::new();
    on(&h);
    signed_in(&h, &["read:market"]).await;
    let (cookie, csrf) = h.session(true);
    let r = call(
        "POST",
        "/devices/api/sign-out-all",
        json!({"replace_signing_key": "yes"}),
        &cookie,
        &csrf,
    );
    let (s, v) = h.json(r).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert_eq!(
        v,
        json!({"status": "success", "signed_out": 1, "signing_key_replaced": false})
    );
    let r = call(
        "POST",
        "/devices/api/sign-out-all",
        json!({"replace_signing_key": true}),
        &cookie,
        &csrf,
    );
    let (_, v) = h.json(r).await;
    assert_eq!(v["signing_key_replaced"], true);
}

/// Web ::test_the_confirmation_limit_is_five_a_minute and
/// ::test_two_sessions_of_one_user_share_the_lookup_limit: the limits are
/// per user, shared by the trader's sessions on one source; over one the
/// page reads `busy`.
#[tokio::test]
async fn the_lookup_limit_is_per_user_across_sessions() {
    let h = H::new();
    on(&h);
    let first = h.session(true);
    let second = h.session(true);
    for i in 0..10 {
        let (c, t) = if i % 2 == 0 { &first } else { &second };
        let r = call(
            "POST",
            "/devices/api/request/lookup",
            json!({"user_code": "ZZZZ-ZZZZ"}),
            c,
            t,
        );
        let (s, _) = h.json(r).await;
        assert_eq!(s, StatusCode::NOT_FOUND);
    }
    let r = call(
        "POST",
        "/devices/api/request/lookup",
        json!({"user_code": "ZZZZ-ZZZZ"}),
        &second.0,
        &second.1,
    );
    let (s, v) = h.json(r).await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(v["reason"], "busy");
    assert_eq!(
        v["message"],
        "Too many requests in a short time. Wait a minute and try again."
    );
}

/// Design 2.9 and guarantee G5: the approval steps' windows are the
/// user's on each source, as the approval lock is. A second session of the
/// trader on a network device that spends the lookup and decision windows
/// is told `busy` itself, and its fifth wrong password also spends that
/// session's own budget, which signs it out (security audit 2026-12-21,
/// M5); this computer's lookup, confirmation and approval still go
/// through.
#[tokio::test]
async fn another_source_never_makes_this_computers_approvals_busy() {
    let h = H::new();
    on(&h);
    let started = start(&h).await;
    let (cookie, csrf) = h.session(true);
    let (other_cookie, other_csrf) = h.session(true);
    let post = |path: &str, body: Value| call("POST", path, body, &cookie, &csrf);
    let elsewhere = |path: &str, body: Value| {
        let r = call("POST", path, body, &other_cookie, &other_csrf);
        in_app(from_device(&h, r, "192.168.1.40"))
    };
    let lookup = json!({"user_code": "ZZZZ-ZZZZ"});
    let wrong = json!({"password": "nope"});
    for (path, body, spend, then) in [
        (
            "/devices/api/request/lookup",
            &lookup,
            10,
            StatusCode::TOO_MANY_REQUESTS,
        ),
        (
            "/devices/api/request/deny",
            &lookup,
            10,
            StatusCode::TOO_MANY_REQUESTS,
        ),
        (
            "/devices/api/confirm-password",
            &wrong,
            5,
            StatusCode::BAD_REQUEST,
        ),
    ] {
        for _ in 0..spend {
            let (s, v) = h.json(elsewhere(path, body.clone())).await;
            assert_ne!(s, StatusCode::TOO_MANY_REQUESTS, "{}: {}", path, v);
        }
        let (s, v) = h.json(elsewhere(path, body.clone())).await;
        assert_eq!(s, then, "{} from the other source: {}", path, v);
        if then == StatusCode::TOO_MANY_REQUESTS {
            assert_eq!(v["reason"], "busy", "{}", path);
        }
    }
    assert!(!has_session(&h, &other_cookie), "signed out");
    let (s, v) = h.json(post("/devices/api/request/lookup", lookup)).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "this computer's lookup: {}", v);
    let (s, v) = h
        .json(post(
            "/devices/api/confirm-password",
            json!({ "password": PASSWORD }),
        ))
        .await;
    assert_eq!(s, StatusCode::OK, "this computer's confirmation: {}", v);
    let approve = json!({"user_code": started["user_code"], "scopes": ["read:market"]});
    let (s, v) = h.json(post("/devices/api/request/approve", approve)).await;
    assert_eq!(s, StatusCode::OK, "this computer's approval: {}", v);
}
