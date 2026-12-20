//! Every catalogue broker's sign-in, end to end against a mock adapter,
//! started the way the broker page starts it: from the `sign_in` the server
//! reports for that broker (`catalog::sign_in`), never from a list kept in
//! the page.

use super::*;
use crate::brokers::catalog::{self, SignIn};
use crate::events::SessionEndReason;

const ACCOUNT: &str = "U1";

/// One mock per catalogue broker, each configured with keys that name the
/// account the way that broker's settings do: `U1:::appkey` (Dhan, the
/// Noren family), the Profile client id `U1` (Arrow, the HDFC pair,
/// AliceBlue), the mobile number as the key (Nubra).
fn every_broker() -> (TestCtx, Vec<Arc<MockBroker>>) {
    let mocks: Vec<Arc<MockBroker>> = catalog::ALL_BROKERS
        .iter()
        .map(|b| Arc::new(MockBroker::new(b)))
        .collect();
    for m in &mocks {
        *m.auth_user_id.lock() = ACCOUNT.into();
        // Only the brokers the page signs in from the saved keys accept a
        // sign-in with nothing typed.
        *m.saved_keys_sign_in.lock() = catalog::sign_in(m.id) == SignIn::SavedKeys;
    }
    // Dhan builds its consent address in `begin_login`.
    let dhan = catalog::ALL_BROKERS
        .iter()
        .position(|b| *b == "dhan")
        .unwrap();
    *mocks[dhan].login_url.lock() =
        Some("https://auth.dhan.co/login/consentApp-login?consentAppId=CA1".into());
    let t = build(
        BrokerRegistry::with(
            mocks
                .iter()
                .map(|m| m.clone() as Arc<dyn crate::brokers::Broker>)
                .collect(),
        ),
        ist(2026, 10, 5, 10, 0),
    );
    AuthService::setup(&t.ctx, USER, EMAIL, PASSWORD).unwrap();
    let conn = t.ctx.sqlite.conn().unwrap();
    for b in catalog::ALL_BROKERS {
        crate::db::sqlite::credentials::save(
            &conn,
            &t.ctx.security,
            b,
            crate::db::sqlite::credentials::CredentialUpdate {
                api_key: Some(if *b == "nubra" {
                    ACCOUNT.into()
                } else {
                    format!("{}:::appkey", ACCOUNT).into()
                }),
                api_secret: Some("appsecret".into()),
                client_id: catalog::CLIENT_ID_BROKERS
                    .contains(b)
                    .then(|| ACCOUNT.to_string()),
                ..Default::default()
            },
        )
        .unwrap();
    }
    drop(conn);
    (t, mocks)
}

fn activate(ctx: &AppState, broker: &str) {
    let conn = ctx.sqlite.conn().unwrap();
    crate::config::save(
        &conn,
        &crate::config::ServerConfigUpdate {
            active_broker: Some(broker.into()),
            ..Default::default()
        },
    )
    .unwrap();
    drop(conn);
    ctx.reload_config().unwrap();
}

/// A page navigation made from inside OpenAlgo.
fn navigate(path: &str, cookie: &str) -> Request<Body> {
    let mut r = with_session(get(path), cookie, None);
    r.headers_mut()
        .insert("sec-fetch-site", "same-origin".parse().unwrap());
    r
}

/// The broker's redirect back to `/<broker>/callback`, as the broker sends
/// it: the code under the broker's own parameter name, `state` only when
/// the broker returns it.
fn broker_redirect(broker: &str, authorize: &str, cookie: &str) -> Request<Body> {
    let mut q: Vec<(String, String)> = match broker {
        "zerodha" => vec![("request_token".into(), "c1".into())],
        "fyers" => vec![("auth_code".into(), "c1".into())],
        "dhan" => vec![
            ("tokenId".into(), "c1".into()),
            ("consentAppId".into(), "CA1".into()),
        ],
        "paytm" => vec![("requestToken".into(), "c1".into())],
        "arrow" | "hdfcsky" | "hdfcsecurities" => vec![("request-token".into(), "c1".into())],
        "iiflcapital" => vec![
            ("authCode".into(), "c1".into()),
            ("clientId".into(), ACCOUNT.into()),
        ],
        "aliceblue" => vec![
            ("authCode".into(), "c1".into()),
            ("userId".into(), ACCOUNT.into()),
        ],
        "compositedge" => vec![],
        "rupeezy" => vec![("auth".into(), "c1".into())],
        "nuvama" => vec![("request_id".into(), "c1".into())],
        _ => vec![("code".into(), "c1".into())],
    };
    if catalog::callback_carries_state(broker) {
        q.push(("state".into(), state_on(authorize)));
    }
    if catalog::posts_callback(broker) {
        // XTS third-party login: `session` in a cross-site form POST,
        // `state` on the return address's query.
        let qs = serde_urlencoded::to_string(&q).unwrap();
        return Request::builder()
            .method(Method::POST)
            .uri(format!("/{}/callback?{}", broker, qs))
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header(header::COOKIE, cookie)
            .header("sec-fetch-site", "cross-site")
            .body(Body::from("session=%7B%22token%22%3A%22t1%22%7D"))
            .unwrap();
    }
    let qs = serde_urlencoded::to_string(&q).unwrap();
    let mut r = with_session(get(&format!("/{}/callback?{}", broker, qs)), cookie, None);
    r.headers_mut()
        .insert("sec-fetch-site", "cross-site".parse().unwrap());
    r
}

/// What a trader types into the broker's in-app form (the page's generic
/// form when the catalogue lists no fields).
fn form_fields(broker: &str) -> Value {
    let fields = catalog::login_fields(broker);
    if fields.is_empty() {
        return json!({"userid": ACCOUNT, "password": "pin1", "totp": "123456"});
    }
    let mut o = serde_json::Map::new();
    for f in fields {
        let v = match f.name {
            "dob" => "01/01/1990",
            "userid" | "clientid" | "client_id" => ACCOUNT,
            _ => "123456",
        };
        o.insert(f.name.into(), json!(v));
    }
    Value::Object(o)
}

#[tokio::test]
async fn every_broker_signs_in_the_way_the_server_tells_the_broker_page() {
    let (t, mocks) = every_broker();
    let ctx = &t.ctx;
    let (cookie, csrf, _) = user_session(ctx);
    let base = std::time::Instant::now();
    assert_eq!(mocks.len(), catalog::ALL_BROKERS.len());
    let mut seen = std::collections::BTreeMap::<&str, Vec<&str>>::new();
    for (i, (broker, mock)) in catalog::ALL_BROKERS.iter().zip(&mocks).enumerate() {
        // A fresh sign-in attempt budget per broker: this drives 37.
        ctx.limiter.freeze(Some(
            base + std::time::Duration::from_secs(7_200 * i as u64),
        ));
        activate(ctx, broker);
        // The broker page reads the sign-in from the server.
        let (_, _, v) = send_to(
            ctx,
            with_session(get("/api/broker/configured"), &cookie, None),
        )
        .await;
        let entry = v["data"]["brokers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["name"] == *broker)
            .cloned()
            .unwrap_or_else(|| panic!("{} not listed: {}", broker, v));
        let kind = entry["sign_in"].clone();
        assert_eq!(kind, json!(catalog::sign_in(broker)), "{}", broker);
        let (_, _, cfg) =
            send_to(ctx, with_session(get("/auth/broker-config"), &cookie, None)).await;
        assert_eq!(cfg["sign_in"], kind, "{}", broker);
        match catalog::sign_in(broker) {
            SignIn::Redirect => {
                seen.entry("redirect").or_default().push(broker);
                // The callback opened with no answer from the broker (where
                // the page used to send four of these) starts the sign-in.
                let (_, h, _) =
                    send_to(ctx, navigate(&format!("/{}/callback", broker), &cookie)).await;
                assert_eq!(
                    location(&h),
                    format!("/{}/initiate-oauth", broker),
                    "{}",
                    broker
                );
                let (s, h, _) = send_to(
                    ctx,
                    navigate(&format!("/{}/initiate-oauth", broker), &cookie),
                )
                .await;
                assert_eq!(s, StatusCode::FOUND, "{}", broker);
                let authorize = location(&h);
                assert!(
                    authorize.starts_with("https://"),
                    "{}: {}",
                    broker,
                    authorize
                );
                let (_, h, v) = send_to(ctx, broker_redirect(broker, &authorize, &cookie)).await;
                assert_eq!(location(&h), "/dashboard", "{}: {}", broker, v);
                let a = mock.last_auth.lock().clone().unwrap();
                assert!(a.request_token.is_some(), "{}", broker);
            }
            SignIn::SavedKeys => {
                seen.entry("saved_keys").or_default().push(broker);
                // No form to fill: opening the callback or the sign-in start
                // goes back to the broker page, and signs in nothing.
                for path in [
                    format!("/{}/callback", broker),
                    format!("/{}/initiate-oauth", broker),
                ] {
                    let (_, h, _) = send_to(ctx, navigate(&path, &cookie)).await;
                    assert_eq!(location(&h), "/broker", "{} {}", broker, path);
                }
                assert!(mock.last_auth.lock().is_none(), "{}", broker);
                // The page's one action: the CSRF-checked POST, as the page
                // sends it (multipart, the token and no login fields).
                let (s, _, v) = send_to(
                    ctx,
                    with_session(
                        multipart(
                            &format!("/{}/callback", broker),
                            &[("csrf_token", csrf.as_str())],
                        ),
                        &cookie,
                        Some(&csrf),
                    ),
                )
                .await;
                assert_eq!(s, StatusCode::OK, "{}: {}", broker, v);
                assert_eq!(v["redirect"], "/dashboard", "{}", broker);
                let a = mock.last_auth.lock().clone().unwrap();
                assert_eq!(a.api_secret.as_deref(), Some("appsecret"), "{}", broker);
                assert!(
                    a.password.is_none() && a.totp.is_none() && a.request_token.is_none(),
                    "{}",
                    broker
                );
            }
            SignIn::Form => {
                seen.entry("form").or_default().push(broker);
                let (_, h, _) =
                    send_to(ctx, navigate(&format!("/{}/callback", broker), &cookie)).await;
                let page = if *broker == "samco" {
                    "/broker/samco/auth".to_string()
                } else {
                    format!("/broker/{}/totp", broker)
                };
                assert_eq!(location(&h), page, "{}", broker);
                let (s, _, v) = send_to(
                    ctx,
                    with_session(
                        post_json(&format!("/{}/callback", broker), form_fields(broker)),
                        &cookie,
                        Some(&csrf),
                    ),
                )
                .await;
                assert_eq!(s, StatusCode::OK, "{}: {}", broker, v);
                assert_eq!(v["redirect"], "/dashboard", "{}", broker);
            }
        }
        let session = ctx
            .get_broker_session()
            .unwrap_or_else(|| panic!("{} did not sign in", broker));
        assert_eq!(session.broker_id, *broker);
        assert_eq!(session.user_id, ACCOUNT, "{}", broker);
        BrokerAuthService::revoke(ctx, SessionEndReason::Logout)
            .await
            .unwrap();
        assert!(ctx.get_broker_session().is_none(), "{}", broker);
    }
    // The three whose Connect the release review found broken start at the
    // broker (RMoney signs in with saved keys since web #2849).
    for b in ["shoonya", "zebu", "tradesmart"] {
        assert!(seen["redirect"].contains(&b), "{}", b);
    }
    assert_eq!(
        seen["saved_keys"],
        [
            "coindcx",
            "deltaexchange",
            "dhan_sandbox",
            "fivepaisaxts",
            "ibulls",
            "iifl",
            "jainamxts",
            "rmoney",
            "wisdom"
        ]
    );
    // State-less redirects and client-id brokers are among those covered.
    for b in catalog::ALL_BROKERS
        .iter()
        .filter(|b| !catalog::callback_carries_state(b))
        .chain(catalog::CLIENT_ID_BROKERS)
    {
        assert!(seen["redirect"].contains(b), "{}", b);
    }
    assert_eq!(
        seen.values().map(Vec::len).sum::<usize>(),
        catalog::ALL_BROKERS.len()
    );
    ctx.runtime.teardown(ctx).await;
}

/// Web test/test_broker_keys.py
/// `test_sahi_logs_in_from_its_card_with_an_optional_code` (web #2441):
/// Sahi's callback opens its login card; the card's TOTP code reaches the
/// adapter for a TOTP key, and a blank one sends nothing for a Regular key,
/// whose saved key id and secret alone mint the token.
#[tokio::test]
async fn sahi_logs_in_from_its_card_with_an_optional_code() {
    let (t, mocks) = every_broker();
    let ctx = &t.ctx;
    ctx.limiter.freeze(Some(std::time::Instant::now()));
    let sahi = mocks.iter().find(|m| m.id == "sahi").unwrap();
    // A Regular key signs in from the saved keys with no code.
    *sahi.saved_keys_sign_in.lock() = true;
    activate(ctx, "sahi");
    let (cookie, csrf, _) = user_session(ctx);
    let (_, h, _) = send_to(ctx, navigate("/sahi/callback", &cookie)).await;
    assert_eq!(location(&h), "/broker/sahi/totp");
    for (typed, sent) in [("042917", Some("042917")), ("", None)] {
        let (s, _, v) = send_to(
            ctx,
            with_session(
                post_json("/sahi/callback", json!({ "totp": typed })),
                &cookie,
                Some(&csrf),
            ),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{:?}: {}", typed, v);
        assert_eq!(v["redirect"], "/dashboard", "{:?}", typed);
        let a = sahi.last_auth.lock().clone().unwrap();
        assert_eq!(a.totp.as_deref(), sent, "{:?}", typed);
        assert_eq!(a.api_secret.as_deref(), Some("appsecret"));
        assert_eq!(ctx.get_broker_session().unwrap().broker_id, "sahi");
        BrokerAuthService::revoke(ctx, SessionEndReason::Logout)
            .await
            .unwrap();
    }
    ctx.runtime.teardown(ctx).await;
}

fn pending(ctx: &AppState) -> i64 {
    crate::db::sqlite::oauth_state::count(&ctx.sqlite.conn().unwrap()).unwrap()
}

/// The same request opened from another site (cross-site top-level
/// navigations carry the `SameSite=Lax` session cookie).
fn from_another_site(path: &str, cookie: &str) -> Request<Body> {
    let mut r = with_session(get(path), cookie, None);
    r.headers_mut()
        .insert("sec-fetch-site", "cross-site".parse().unwrap());
    r
}

/// The broker page's Connect for a redirect broker, as it was before the
/// page read the sign-in from the server: a bare `GET /<broker>/callback`.
/// It used to be refused ("not started from OpenAlgo"); on a navigation
/// inside OpenAlgo it now starts the sign-in. Opened by another site, it
/// and the sign-in start record no pending sign-in (which a state-less
/// callback could complete) and use none up; the broker's own redirect
/// back, with its code, still completes the sign-in.
#[tokio::test]
async fn a_bare_callback_starts_a_sign_in_only_from_inside_openalgo() {
    let (t, mocks) = every_broker();
    let ctx = &t.ctx;
    ctx.limiter.freeze(Some(std::time::Instant::now()));
    let (cookie, _, _) = user_session(ctx);
    for b in ["shoonya", "zebu", "tradesmart"] {
        activate(ctx, b);
        let before = pending(ctx);
        // Another site: the broker page, nothing recorded.
        for path in [format!("/{}/callback", b), format!("/{}/initiate-oauth", b)] {
            let (_, h, _) = send_to(ctx, from_another_site(&path, &cookie)).await;
            assert_eq!(location(&h), "/broker", "{} {}", b, path);
        }
        // No evidence of where the navigation came from is not inside
        // OpenAlgo either; nor is a page on another host.
        let (_, h, _) = send_to(
            ctx,
            with_session(get(&format!("/{}/callback", b)), &cookie, None),
        )
        .await;
        assert_eq!(location(&h), "/broker", "{}", b);
        let mut r = with_session(get(&format!("/{}/initiate-oauth", b)), &cookie, None);
        r.headers_mut()
            .insert(header::REFERER, "https://evil.example/".parse().unwrap());
        let (_, h, _) = send_to(ctx, r).await;
        assert_eq!(location(&h), "/broker", "{}", b);
        // Without a signed-in trader: the broker page too, nothing recorded.
        let (_, h, _) = send_to(ctx, navigate(&format!("/{}/callback", b), "session=x")).await;
        assert_eq!(location(&h), "/broker", "{}", b);
        assert_eq!(
            pending(ctx),
            before,
            "{}: a pending sign-in was recorded",
            b
        );

        // Inside OpenAlgo: the bare callback goes to the sign-in start, which
        // records one pending sign-in and sends the browser to the broker.
        let (_, h, _) = send_to(ctx, navigate(&format!("/{}/callback", b), &cookie)).await;
        assert_eq!(location(&h), format!("/{}/initiate-oauth", b), "{}", b);
        let mut r = with_session(get(&format!("/{}/initiate-oauth", b)), &cookie, None);
        // An older webview sends no Sec-Fetch-Site; the app's own Referer
        // (Referrer-Policy: same-origin) shows where it came from.
        r.headers_mut().insert(
            header::REFERER,
            format!("http://127.0.0.1:{}/broker", ctx.listening_port())
                .parse()
                .unwrap(),
        );
        let (_, h, _) = send_to(ctx, r).await;
        let authorize = location(&h);
        assert!(authorize.starts_with("https://"), "{}: {}", b, authorize);
        assert_eq!(pending(ctx), before + 1, "{}", b);

        // The broker's own redirect back (cross-site, with its code) still
        // completes the sign-in.
        let (_, h, v) = send_to(ctx, broker_redirect(b, &authorize, &cookie)).await;
        assert_eq!(location(&h), "/dashboard", "{}: {}", b, v);
        assert_eq!(pending(ctx), before, "{}", b);
        BrokerAuthService::revoke(ctx, SessionEndReason::Logout)
            .await
            .unwrap();
    }
    assert_eq!(
        mocks
            .iter()
            .filter(|m| m.last_auth.lock().is_some())
            .count(),
        3
    );
    ctx.runtime.teardown(ctx).await;
}

/// Web login evals `xts-post-without-cookie-needs-its-state` and
/// `xts-login-for-another-account-refused`, on CompositEdge with the XTS
/// family as the RMoney key login left it (lane114/websync3). The broker's
/// form post arrives without OpenAlgo's cookie, so it signs in only with
/// the state of a login started here, once: a forged state and a replay
/// sign in nothing and never reach the broker. A post-back for another
/// account than the one this broker signed in as before gets no sign-in
/// either. (The XTS adapter's own refusal of a session whose market data
/// keys name another account is
/// `tests/it/brokers_xts.rs::compositedge_refuses_a_session_of_another_account_than_the_market_keys`.)
#[tokio::test]
async fn the_xts_post_back_needs_the_state_of_a_login_started_here() {
    let (t, mocks) = every_broker();
    let ctx = &t.ctx;
    let (cookie, _, _) = user_session(ctx);
    activate(ctx, "compositedge");
    let mock = mocks.iter().find(|m| m.id == "compositedge").unwrap();
    let post_back = |state: &str| {
        Request::builder()
            .method(Method::POST)
            .uri(format!("/compositedge/callback?state={}", state))
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header("sec-fetch-site", "cross-site")
            .body(Body::from("session=%7B%22token%22%3A%22t1%22%7D"))
            .unwrap()
    };
    let start = || async {
        let (s, h, _) = send_to(ctx, navigate("/compositedge/initiate-oauth", &cookie)).await;
        assert_eq!(s, StatusCode::FOUND);
        state_on(&location(&h))
    };
    let refused = |h: &axum::http::HeaderMap| location(h).starts_with("/broker?error=");

    // A state OpenAlgo never handed out.
    let (_, h, _) = send_to(ctx, post_back("forged-state")).await;
    assert!(refused(&h), "{}", location(&h));
    assert!(
        mock.last_auth.lock().is_none(),
        "a forged state reached the broker"
    );

    // The state of a login started here, without the cookie: signs in.
    let state = start().await;
    let (_, h, v) = send_to(ctx, post_back(&state)).await;
    assert_eq!(location(&h), "/dashboard", "{}", v);
    assert!(ctx.is_broker_connected());

    // The same post-back again: the state was spent.
    ctx.set_broker_session(None);
    *mock.last_auth.lock() = None;
    let (_, h, _) = send_to(ctx, post_back(&state)).await;
    assert!(refused(&h), "{}", location(&h));
    assert!(
        mock.last_auth.lock().is_none(),
        "a replay reached the broker"
    );
    assert!(!ctx.is_broker_connected());

    // A post-back whose session names another account than the one this
    // broker signed in as: no sign-in.
    *mock.auth_user_id.lock() = "XT0002".into();
    let state = start().await;
    let (_, h, _) = send_to(ctx, post_back(&state)).await;
    assert!(refused(&h), "{}", location(&h));
    assert!(!ctx.is_broker_connected());
}
