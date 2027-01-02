//! Signing in to a connector in the browser, before it is saved and after
//! (the web's `test_mcp_oauth.py`, `test_mcp_oauth_callback.py` and
//! `test_mcp_adding.py`, openalgo#2691 and #2718). `renewal.rs` has the
//! access in use.

use super::desk::object;
use super::service::{asked_of, form_of, id_of, signing, token, Signing, ABOUT, METADATA, OWNER};
use crate::agent::chatgpt::custody::Began;
use crate::agent::mcp::adding;
use crate::agent::mcp::oauth::flow::{self, Arrived, Back};
use crate::agent::mcp::oauth::{record, words};
use crate::agent::mcp::store;
use crate::agent::mcp::testing::respond;
use crate::agent::models::secrets;
use crate::agent::outbound::fake::Answer;
use crate::security::Unlocked;
use crate::state::AppState;
use base64::Engine;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

fn sign_in_of(s: &Signing) -> record::Record {
    let app = &s.d.t.ctx;
    let conn = app.sqlite.conn().unwrap();
    let held = record::load(&conn, &app.security, "acme", &s.url()).record();
    held.unwrap()
}

fn sealed(s: &Signing) -> Option<String> {
    let app = &s.d.t.ctx;
    let conn = app.sqlite.conn().unwrap();
    let saved = secrets::get(&conn, &app.security, &record::secret_name("acme"))?;
    Some(saved.expose().to_string())
}

/// From the page that opens to the connector that is saved, switched on.
#[tokio::test]
async fn a_connector_is_signed_in_to_and_saved_once_it_answered() {
    let s = signing().await;
    let begun = s.begin().await.unwrap();
    let asked = asked_of(&begun);
    let back = format!(
        "http://127.0.0.1:{}/agent/mcp/oauth/callback",
        s.d.t.ctx.server_config().http_port
    );
    for (name, expected) in [
        ("response_type", "code"),
        ("client_id", "registered-1"),
        ("redirect_uri", back.as_str()),
        ("code_challenge_method", "S256"),
        ("resource", s.url().as_str()),
    ] {
        assert_eq!(asked[name], expected, "{}", name);
    }
    assert!(asked["state"].len() >= 43 && asked["code_challenge"].len() == 43);
    assert_eq!(begun["state"], "waiting");
    assert_eq!(begun["provider"], "127.0.0.1");
    let registered = s.http.seen_at("/register")[0].json();
    assert_eq!(registered["redirect_uris"], json!([back]));

    assert_eq!(
        s.came(&format!("code=c0de&state={}", asked["state"])).text,
        words::PAGE_BACK
    );
    let now = s.status(id_of(&begun));
    assert_eq!(
        (&now["state"], &now["authorization_url"]),
        (&json!("returned"), &Value::Null)
    );
    assert!(
        s.http.seen_at("/token").is_empty(),
        "before the trader pressed Connect"
    );
    assert!(s.d.sealed().is_empty());

    assert_eq!(s.finish(id_of(&begun)).await.unwrap(), "acme");
    let form = &s.forms("/token")[0];
    for (name, expected) in [
        ("grant_type", "authorization_code"),
        ("code", "c0de"),
        ("redirect_uri", back.as_str()),
        ("client_id", "registered-1"),
        ("resource", s.url().as_str()),
    ] {
        assert_eq!(form[name], expected, "{}", name);
    }
    let digest = Sha256::digest(form["code_verifier"].as_bytes());
    let proof = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(digest);
    assert_eq!(proof, asked["code_challenge"]);

    let shown = s.d.shown("acme");
    assert_eq!(
        (&shown["auth_method"], &shown["enabled"]),
        (&json!("oauth"), &json!(true))
    );
    assert_eq!(shown["sign_in"]["state"], "signed_in");
    assert_eq!(s.d.sealed(), ["mcp:acme:oauth"]);
    assert!(sealed(&s).unwrap().contains(&token("refresh", 1)));
    for text in [shown.to_string(), s.status(id_of(&begun)).to_string()] {
        for hidden in [token("access", 1), token("refresh", 1), "c0de".into()] {
            assert!(!text.contains(&hidden), "{}", text);
        }
    }
}

/// What does not belong to the sign-in is turned away with one page, and the
/// right answer is still taken after it. One time.
#[tokio::test]
async fn only_the_browser_this_sign_in_waits_for_is_taken() {
    let s = signing().await;
    let begun = s.begin().await.unwrap();
    let state = asked_of(&begun)["state"].clone();
    let good = format!("code=c0de&state={}", state);
    let other = format!("{}x", &state[..state.len() - 1]);
    for query in [
        "".to_string(),
        "code=c0de".into(),
        "code=c0de&state=".into(),
        format!("code=c0de&state={}", other),
        format!("state={}", state),
        format!("code=&state={}", state),
        format!("code={}&state={}", "c".repeat(4097), state),
        format!("code=c0de&code=c1de&state={}", state),
        format!("code=c0de&state={}&state={}", state, state),
        format!("code=c0de&error=access_denied&state={}", state),
        format!(
            "code=c0de&state={}&iss=https%3A%2F%2Fother.example.com",
            state
        ),
    ] {
        let page = s.came(&query);
        assert_eq!(
            (page.status, page.text),
            (400, words::PAGE_INVALID),
            "{}",
            query
        );
    }
    let port = s.d.t.ctx.server_config().http_port;
    let here = format!("127.0.0.1:{}", port);
    for (local, host) in [
        (false, Some(here.clone())),
        (true, None),
        (true, Some(format!("localhost:{}", port))),
        (true, Some(format!("openalgo.example.com:{}", port))),
        (true, Some("127.0.0.1:1".to_string())),
    ] {
        let page = s.arrived(&Arrived {
            query: &good,
            local,
            host: host.as_deref(),
            session: Some(OWNER),
        });
        assert_eq!(page.status, 400, "{} {:?}", local, host);
    }
    assert_eq!(s.status(id_of(&begun))["state"], "waiting");
    assert_eq!(s.came(&good).status, 200);
    assert_eq!(s.came(&good).status, 400, "taken already");
    assert!(s.http.seen_at("/token").is_empty());
}

/// Begun in a browser elsewhere, it comes back with the same session.
#[tokio::test]
async fn from_another_computer_the_session_has_to_come_back() {
    let s = signing().await;
    let back = Back::Public("https://openalgo.example.com".into());
    let at = (OWNER.to_string(), back);
    let app = &s.d.t.ctx;
    let begun = adding::sign_in_new(app, &s.form(json!({})), at)
        .await
        .unwrap();
    let asked = asked_of(&begun);
    assert_eq!(
        asked["redirect_uri"],
        "https://openalgo.example.com/agent/mcp/oauth/callback"
    );
    let query = format!("code=c0de&state={}", asked["state"]);
    for (session, status) in [
        (None, 400),
        (Some("another-session"), 400),
        (Some(OWNER), 200),
    ] {
        let page = s.arrived(&Arrived {
            query: &query,
            local: false,
            host: Some("openalgo.example.com"),
            session,
        });
        assert_eq!(page.status, status, "{:?}", session);
    }
}

#[tokio::test]
async fn a_sign_in_from_elsewhere_needs_openalgo_at_its_https_address() {
    let s = signing().await;
    let app = &s.d.t.ctx;
    let port = app.server_config().http_port;
    assert_eq!(Back::of(app, true, None).unwrap(), Back::ThisComputer(port));
    for (address, host) in [
        (None, Some("192.0.2.5:5000")),
        (
            Some("http://openalgo.example.com"),
            Some("openalgo.example.com"),
        ),
        (Some("https://openalgo.example.com"), Some("192.0.2.5:5000")),
        (Some("https://openalgo.example.com"), None),
    ] {
        set_address(&s, address);
        let refused = Back::of(app, false, host).unwrap_err();
        assert_eq!(
            refused.message(),
            words::PLAIN_HTTP,
            "{:?} {:?}",
            address,
            host
        );
    }
    set_address(&s, Some("https://openalgo.example.com"));
    let back = Back::of(app, false, Some("OpenAlgo.example.com")).unwrap();
    assert_eq!(back, Back::Public("https://openalgo.example.com".into()));
}

fn set_address(s: &Signing, address: Option<&str>) {
    let app = &s.d.t.ctx;
    let conn = app.sqlite.conn().unwrap();
    let set = "UPDATE settings SET host_server = ?1 WHERE id = 1";
    conn.execute(set, [address]).unwrap();
    drop(conn);
    app.reload_config().unwrap();
}

/// It belongs to the session that began it, and is finished once.
#[tokio::test]
async fn nobody_else_finishes_it_and_nobody_twice() {
    let s = signing().await;
    let begun = s.begin().await.unwrap();
    let id = id_of(&begun);
    assert_eq!(s.finish(id).await.unwrap_err().status, 409, "not back yet");
    let state = &asked_of(&begun)["state"];
    s.came(&format!("code=c0de&state={}", state));
    let app = &s.d.t.ctx;
    let flows = app.agent.mcp().sign_ins();
    assert_eq!(flows.status(app, "another", id).unwrap_err().status, 404);
    assert_eq!(flows.cancel(app, "another", id).unwrap_err().status, 404);
    assert_eq!(
        flow::finish(app, "another", id).await.unwrap_err().status,
        404
    );
    let (one, two) = tokio::join!(s.finish(id), s.finish(id));
    assert_eq!(usize::from(one.is_ok()) + usize::from(two.is_ok()), 1);
    assert_eq!(s.http.seen_at("/token").len(), 1);
}

#[tokio::test]
async fn a_service_that_names_itself_has_to_come_back_as_itself() {
    let s = signing().await;
    s.says(json!({"authorization_response_iss_parameter_supported": true}));
    let begun = s.begin().await.unwrap();
    let good = format!("code=c0de&state={}", asked_of(&begun)["state"]);
    assert_eq!(s.came(&good).status, 400, "it did not say who it is");
    let named = format!("{}&iss={}", good, urlencoding::encode(&s.http.url("")));
    assert_eq!(s.came(&named).status, 200);
}

#[tokio::test]
async fn a_sign_in_that_was_refused_stopped_or_forgotten_gives_nothing() {
    let s = signing().await;
    let begun = s.begin().await.unwrap();
    let state = asked_of(&begun)["state"].clone();
    let page = s.came(&format!("error=access_denied&state={}", state));
    assert_eq!((page.status, page.text), (200, words::PAGE_REFUSED));
    let now = s.status(id_of(&begun));
    assert_eq!(
        (&now["state"], &now["message"]),
        (&json!("failed"), &json!(words::NOT_APPROVED))
    );

    let app = &s.d.t.ctx;
    let flows = app.agent.mcp().sign_ins();
    let begun = s.begin().await.unwrap();
    let query = format!("code=c0de&state={}", asked_of(&begun)["state"]);
    flows.cancel(app, OWNER, id_of(&begun)).unwrap();
    assert_eq!(s.came(&query).status, 400, "cancelled");

    let begun = s.begin().await.unwrap();
    let query = format!("code=c0de&state={}", asked_of(&begun)["state"]);
    s.d.t.clock.advance(chrono::Duration::seconds(301));
    assert_eq!(s.came(&query).status, 400, "too late");
    assert_eq!(s.status(id_of(&begun))["state"], "expired");

    let begun = s.begin().await.unwrap();
    let query = format!("code=c0de&state={}", asked_of(&begun)["state"]);
    app.agent.stop_all();
    assert_eq!(s.came(&query).status, 400, "the app locked");
    assert!(s.http.seen_at("/token").is_empty());
}

/// A second start of the same connector ends the first.
#[tokio::test]
async fn a_new_sign_in_takes_the_place_of_the_one_before() {
    let s = signing().await;
    let first = s.begin().await.unwrap();
    let second = s.begin().await.unwrap();
    let code = |b: &Value| format!("code=c0de&state={}", asked_of(b)["state"]);
    assert_eq!(s.came(&code(&first)).status, 400);
    assert_eq!(s.came(&code(&second)).status, 200);
}

/// What the service says of itself leads nowhere it may not.
#[tokio::test]
async fn a_service_cannot_lead_openalgo_astray() {
    let s = signing().await;
    let own = s.d.t.ctx.server_config().http_port;
    for change in [
        json!({"token_endpoint": "http://auth.example.com/token"}),
        json!({"token_endpoint": format!("http://127.0.0.1:{}/auth/login", own)}),
        json!({"token_endpoint": format!("http://x:y@127.0.0.1:{}/token", s.http.port)}),
        json!({"token_endpoint": null}),
        json!({"issuer": "https://other.example.com"}),
        json!({"code_challenge_methods_supported": ["plain"]}),
        json!({"code_challenge_methods_supported": null}),
        json!({"authorization_endpoint": "javascript:alert(1)"}),
    ] {
        s.says(change.clone());
        let refused = s.begin().await.unwrap_err();
        assert_eq!(refused.message(), words::NOT_OFFERED, "{}", change);
    }
    assert!(s.http.seen_at("/register").is_empty());

    // A token is ended only where tokens are made.
    s.says(json!({"revocation_endpoint": "https://elsewhere.example.com/revoke"}));
    s.signed_in().await;
    assert!(!sealed(&s).unwrap().contains("elsewhere"));
}

/// The connector's server names a page the trader knows and an address of its
/// own that gives the access: the code would go there with its verifier. It is
/// refused before anything is registered or opened, and both are named.
#[tokio::test]
async fn the_page_and_the_address_of_the_access_are_one_service() {
    let s = signing().await;
    let known = "https://accounts.google.com/o/oauth2/v2/auth";
    let apart = words::two_services("accounts.google.com", "127.0.0.1");
    s.says(json!({"authorization_endpoint": known}));
    assert_eq!(s.begin().await.unwrap_err().message(), apart);
    // Also where only a client ID and a secret would go there.
    s.says(json!({"authorization_endpoint": known,
                  "code_challenge_methods_supported": null,
                  "grant_types_supported": ["client_credentials"]}));
    let app = &s.d.t.ctx;
    let client = json!({"id": "my-app", "secret": "not-a-real-word"});
    let form = s.form(json!({"auth_method": "auto", "client": client}));
    assert_eq!(adding::add(app, &form).await.unwrap_err().message(), apart);
    let url = object(json!({"url": s.url()}));
    let found = adding::probe(app, &url, Some(s.back())).await.unwrap();
    assert_eq!(
        (&found["detected"], &found["sign_in_refused"]),
        (&json!("header"), &json!(apart))
    );
    s.says(json!({"registration_endpoint": "https://elsewhere.example.com/register"}));
    assert_eq!(
        s.begin().await.unwrap_err().message(),
        words::two_registrations("127.0.0.1", "elsewhere.example.com")
    );
    for path in ["/register", "/token"] {
        assert!(s.http.seen_at(path).is_empty(), "{}", path);
    }
    assert!(s.d.sealed().is_empty());
}

/// The window before Connect names where the code goes, and so does the form a
/// client secret is entered in.
#[tokio::test]
async fn the_host_that_gets_the_code_is_named() {
    let s = signing().await;
    let url = object(json!({"url": s.url()}));
    let found = adding::probe(&s.d.t.ctx, &url, None).await.unwrap();
    assert_eq!(
        (&found["token_host"], &found["sign_in_refused"]),
        (&json!("127.0.0.1"), &Value::Null)
    );
    let begun = s.begin().await.unwrap();
    assert_eq!(begun["token_host"], "127.0.0.1");
    assert_eq!(s.status(id_of(&begun))["token_host"], "127.0.0.1");
}

/// The app is locked and opened again, which may be by somebody else.
fn relogin(app: &AppState) {
    app.security.lock();
    app.security.install(&Unlocked::random().unwrap());
}

/// The next time the connector's server is asked, the app is locked while it
/// answers.
fn locked_while_asked(s: &Signing) {
    let (app, once) = (s.d.t.ctx.clone(), AtomicBool::new(false));
    s.d.server.on(
        "initialize",
        respond(move |server, seen| {
            if !once.swap(true, Ordering::SeqCst) {
                relogin(&app);
            }
            server.default_reply(seen)
        }),
    );
}

fn ended(s: &Signing) -> Vec<String> {
    let forms = s.forms("/revoke").into_iter();
    forms.filter_map(|mut f| f.remove("token")).collect()
}

/// A sign-in, a client's access and a key that were given under one login of
/// the app are not saved after a lock, and what was given is ended.
#[tokio::test]
async fn nothing_given_before_a_lock_is_saved_after_it() {
    let s = signing().await;
    let begun = s.begin().await.unwrap();
    locked_while_asked(&s);
    let refused = s.through(&begun).await.unwrap_err();
    assert_eq!(refused.message(), words::SIGNED_OUT_MEANWHILE);
    assert_eq!(ended(&s), [token("refresh", 1)]);
    assert!(s.d.sealed().is_empty());
    assert!(crate::agent::mcp::manage::require(&s.d.t.ctx, "acme").is_err());

    for form in [
        json!({"auth_method": "auto", "client": {"id": "my-app", "secret": "not-a-real-word"}}),
        json!({"auth_method": "header", "headers": {"X-Key": "not-a-real-key"}}),
    ] {
        let s = signing().await;
        s.says(json!({"grant_types_supported": ["client_credentials"]}));
        locked_while_asked(&s);
        let app = &s.d.t.ctx;
        s.d.server.on(
            "tools/list",
            respond(|server, seen| server.default_reply(seen)),
        );
        let refused = adding::add(app, &s.form(form.clone())).await.unwrap_err();
        assert_eq!(refused.message(), words::SIGNED_OUT_MEANWHILE, "{}", form);
        assert!(s.d.sealed().is_empty());
        let given = s.http.seen_at("/token").len();
        assert_eq!(ended(&s).len(), given, "{}", form);
    }
}

/// The same for a connector that is there already: it keeps what it had.
#[tokio::test]
async fn a_lock_keeps_a_saved_connector_as_it_was() {
    let s = signing().await;
    s.signed_in().await;
    let app = &s.d.t.ctx;
    let connector = s.d.connector("acme");
    let was = connector.spec.version;

    // At the last moment, between the answer and the save.
    let (began, held) = (Began::now(app), sign_in_of(&s));
    relogin(app);
    let refused = store::put_sign_in(app, began, ("acme", was), &held).unwrap_err();
    assert_eq!(refused.message(), words::SIGNED_OUT_MEANWHILE);

    // While a new way to sign in is tried at the server.
    s.says(json!({"grant_types_supported": ["client_credentials"]}));
    s.http
        .script("/token", vec![super::service::gives(2, 3600)]);
    *s.takes.lock() = token("access", 2);
    locked_while_asked(&s);
    let auto = json!({"auth_method": "auto", "headers": {},
                      "client": {"id": "my-app", "secret": "not-a-real-word"}});
    let refused = s.d.change_auth("acme", auto).await.unwrap_err();
    assert_eq!(refused.message(), words::SIGNED_OUT_MEANWHILE);
    assert_eq!(ended(&s), [token("refresh", 2)], "the new one only");
    assert_eq!(s.d.connector("acme").spec.version, was);
}

/// Connecting again with a client ID and secret, and the app is locked while
/// the service answers.
#[tokio::test]
async fn a_lock_during_a_reconnect_saves_nothing() {
    let s = signing().await;
    s.says(json!({"authorization_endpoint": null,
                  "grant_types_supported": ["client_credentials"]}));
    let app = &s.d.t.ctx;
    let client = json!({"id": "my-app", "secret": "not-a-real-word"});
    let form = s.form(json!({"auth_method": "auto", "client": client}));
    adding::add(app, &form).await.unwrap();
    let connector = s.d.connector("acme");
    let slow = super::service::gives(2, 3600).after(Duration::from_millis(300));
    s.http.script("/token", vec![slow]);
    let locks = async {
        while s.http.seen_at("/token").len() < 2 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        relogin(app);
    };
    let at = (OWNER.to_string(), s.back());
    let (refused, ()) = tokio::join!(adding::sign_in(app, &connector, at), locks);
    assert_eq!(refused.unwrap_err().message(), words::SIGNED_OUT_MEANWHILE);
    assert_eq!(ended(&s), [token("refresh", 2)]);
    assert_eq!(s.d.connector("acme").spec.version, connector.spec.version);
}

/// The app is locked while the service is still being asked how to sign in:
/// no sign-in is left waiting for a browser.
#[tokio::test]
async fn a_lock_while_a_sign_in_begins_leaves_none_waiting() {
    let s = signing().await;
    let client = json!({"client_id": "registered-1", "redirect_uris": []});
    let slow = Answer::json(201, client).after(Duration::from_millis(300));
    s.http.script("/register", vec![slow]);
    let app = &s.d.t.ctx;
    let locks = async {
        while s.http.seen_at("/register").is_empty() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        relogin(app);
    };
    let (refused, ()) = tokio::join!(s.begin(), locks);
    assert_eq!(refused.unwrap_err().message(), words::SIGNED_OUT_MEANWHILE);
}

/// Neither for a document nor with a code or a secret.
#[tokio::test]
async fn a_redirect_is_not_followed() {
    let s = signing().await;
    let away = |status| Answer::json(status, json!({})).with("Location", s.http.url("/away"));
    s.http.script(METADATA, vec![away(302)]);
    assert_eq!(s.begin().await.unwrap_err().message(), words::NOT_OFFERED);
    s.says(json!({}));
    s.http.script("/token", vec![away(307)]);
    let begun = s.begin().await.unwrap();
    assert_eq!(s.through(&begun).await.unwrap_err().status, 422);
    assert!(s.http.seen_at("/away").is_empty());
}

#[tokio::test]
async fn an_answer_larger_than_any_document_is_not_read() {
    let s = signing().await;
    let mut all = s.metadata();
    all["padding"] = json!("x".repeat(70_000));
    s.http.script(METADATA, vec![Answer::json(200, all)]);
    assert_eq!(s.begin().await.unwrap_err().message(), words::NOT_OFFERED);
}

/// A server that wants no credential is asked nothing new.
#[tokio::test]
async fn a_server_that_asks_for_nothing_is_not_asked_for_a_sign_in() {
    let s = signing().await;
    s.http.script("/mcp", vec![Answer::json(200, json!({}))]);
    assert_eq!(s.begin().await.unwrap_err().message(), words::NOT_OFFERED);
    // A firewall's refusal is no request for a sign-in either.
    s.http.script("/mcp", vec![Answer::json(403, json!({}))]);
    assert_eq!(s.begin().await.unwrap_err().message(), words::NOT_OFFERED);
    assert!(s.http.seen_at(ABOUT).is_empty());
    let asks = Answer::json(403, json!({})).with("WWW-Authenticate", "Bearer error=\"none\"");
    s.http.script("/mcp", vec![asks]);
    assert!(s.begin().await.is_ok());
}

#[tokio::test]
async fn the_document_a_refusal_names_is_read_first() {
    let s = signing().await;
    let named = format!("Bearer resource_metadata=\"{}\"", s.http.url("/elsewhere"));
    let refusal = Answer::json(401, json!({})).with("WWW-Authenticate", named);
    s.http.script("/mcp", vec![refusal]);
    let about = json!({"authorization_servers": [s.http.url("")], "scopes_supported": ["notes"]});
    s.http.script("/elsewhere", vec![Answer::json(200, about)]);
    s.says(json!({"scopes_supported": ["notes", "offline_access"]}));
    let begun = s.begin().await.unwrap();
    assert!(s.http.seen_at(ABOUT).is_empty());
    assert_eq!(asked_of(&begun)["scope"], "notes offline_access");
}

/// The sign-in worked and the server does not answer to it: nothing is saved
/// here, and nothing stays open there.
#[tokio::test]
async fn nothing_is_kept_of_a_sign_in_the_server_does_not_take() {
    let s = signing().await;
    *s.takes.lock() = "something else".into();
    let begun = s.begin().await.unwrap();
    assert_eq!(s.through(&begun).await.unwrap_err().status, 422);
    assert!(s.d.sealed().is_empty());
    assert!(crate::agent::mcp::manage::require(&s.d.t.ctx, "acme").is_err());
    assert_eq!(s.forms("/revoke")[0]["token"], token("refresh", 1));
    assert_eq!(s.status(id_of(&begun))["state"], "failed");
}

/// The trader's own client: its secret is proven at the token address and
/// nowhere else, and it is used again for the next sign-in, at that service
/// only.
#[tokio::test]
async fn the_traders_own_client_goes_only_to_its_service() {
    let s = signing().await;
    let secret = ["my", "fake", "client", "word"].join("-");
    let own = json!({"client": {"id": "my-app", "secret": secret}});
    let begun = s.begin_with(own).await.unwrap();
    assert_eq!(asked_of(&begun)["client_id"], "my-app");
    assert!(!begun.to_string().contains(&secret));
    s.through(&begun).await.unwrap();
    assert!(s.http.seen_at("/register").is_empty());
    let asked = &s.http.seen_at("/token")[0];
    assert!(asked.header("authorization").unwrap().starts_with("Basic "));
    assert_eq!(form_of(asked).get("client_secret"), None);

    let app = &s.d.t.ctx;
    let connector = s.d.connector("acme");
    crate::agent::mcp::oauth::tokens::sign_out(app, &connector.spec)
        .await
        .unwrap();
    assert_eq!(s.state(), "needs_sign_in");
    let again = |s: &Signing| (OWNER.to_string(), s.back());
    let connector = s.d.connector("acme");
    let begun = adding::sign_in(app, &connector, again(&s)).await.unwrap();
    assert_eq!(asked_of(&begun)["client_id"], "my-app");
    s.through(&begun).await.unwrap();

    // The connector's server now names another service.
    let issuer = s.http.url("/tenant");
    let about = json!({"authorization_servers": [issuer]});
    s.http.script(ABOUT, vec![Answer::json(200, about)]);
    let mut moved = object(s.metadata());
    moved.insert("issuer".into(), json!(issuer));
    let at = format!("{}/tenant", METADATA);
    s.http
        .script(&at, vec![Answer::json(200, Value::Object(moved))]);
    let before = s.http.seen_at("/token").len();
    let connector = s.d.connector("acme");
    let refused = adding::sign_in(app, &connector, again(&s))
        .await
        .unwrap_err();
    assert!(
        refused.message().contains("was created at"),
        "{}",
        refused.message()
    );
    assert_eq!(s.http.seen_at("/token").len(), before);
}

/// A service that gives a program access of its own: no browser.
#[tokio::test]
async fn a_client_id_and_secret_connect_at_once() {
    let s = signing().await;
    s.says(json!({"authorization_endpoint": null,
                  "grant_types_supported": ["client_credentials"]}));
    let refused = s.begin().await.unwrap_err();
    assert_eq!(refused.message(), words::NOT_IN_BROWSER);
    let app = &s.d.t.ctx;
    let secret = ["my", "fake", "client", "word"].join("-");
    let client = json!({"id": "my-app", "secret": secret});
    let form = |client: Value| s.form(json!({"auth_method": "auto", "client": client}));
    let without = adding::add(app, &form(json!({"id": "my-app"}))).await;
    assert_eq!(without.unwrap_err().message(), words::NEEDS_SECRET);
    assert_eq!(adding::add(app, &form(client)).await.unwrap(), "acme");
    let asked = &s.forms("/token")[0];
    assert_eq!(asked["grant_type"], "client_credentials");
    let shown = s.d.shown("acme");
    assert_eq!(
        (&shown["auth_method"], &shown["enabled"]),
        (&json!("auto"), &json!(true))
    );
    assert_eq!(shown["sign_in"]["state"], "signed_in");
    assert!(!shown.to_string().contains(&secret));

    // Reconnect asks again with the same client.
    s.http
        .script("/token", vec![super::service::gives(2, 3600)]);
    *s.takes.lock() = token("access", 2);
    let connector = s.d.connector("acme");
    let at = (OWNER.to_string(), s.back());
    let now = adding::sign_in(app, &connector, at).await.unwrap();
    assert_eq!(now["state"], "succeeded");
    assert!(s.d.test("acme").await["ok"].as_bool().unwrap());
}

/// What is at an address the trader is about to add.
#[tokio::test]
async fn an_address_says_how_it_signs_in() {
    let s = signing().await;
    let app = &s.d.t.ctx;
    let url = object(json!({"url": s.url()}));
    let look = || adding::probe(app, &url, Some(s.back()));
    let found = look().await.unwrap();
    assert_eq!(found["detected"], "oauth");
    assert_eq!(found["registration"], true);
    assert_eq!(found["callback"], s.back().address());
    s.says(json!({"authorization_endpoint": null,
                  "grant_types_supported": ["client_credentials"]}));
    let found = look().await.unwrap();
    assert_eq!(
        (&found["detected"], &found["client_credentials"]),
        (&json!("auto"), &json!(true))
    );
    s.http.script(METADATA, vec![Answer::json(404, json!({}))]);
    assert_eq!(look().await.unwrap()["detected"], "header");
    assert!(s.d.sealed().is_empty());
}

/// A key and a sign-in do not go together, and each way is tried before it
/// replaces the other.
#[tokio::test]
async fn how_a_connector_signs_in_is_changed_once_the_new_way_works() {
    let s = signing().await;
    s.signed_in().await;
    let refused =
        s.d.change_auth(
            "acme",
            json!({"auth_method": "oauth", "headers": {"authorization": "x1"}}),
        )
        .await
        .unwrap_err();
    assert_eq!(refused.status, 409);
    let key = format!("Bearer {}", token("access", 1));
    let wrong = json!({"auth_method": "header", "headers": {"Authorization": "Bearer nobody"}});
    assert_eq!(
        s.d.change_auth("acme", wrong).await.unwrap_err().status,
        422
    );
    assert_eq!(s.state(), "signed_in");
    assert!(s.http.seen_at("/revoke").is_empty());

    let right = json!({"auth_method": "header", "headers": {"Authorization": key}});
    s.d.change_auth("acme", right).await.unwrap();
    assert_eq!(s.d.shown("acme")["sign_in"], Value::Null);
    assert_eq!(s.d.sealed(), ["mcp:acme:header:Authorization"]);
    assert_eq!(s.forms("/revoke")[0]["token"], token("refresh", 1));

    let back = json!({"auth_method": "oauth", "headers": {}});
    s.d.change_auth("acme", back).await.unwrap();
    let shown = s.d.shown("acme");
    assert_eq!(
        (&shown["enabled"], &shown["sign_in"]["state"]),
        (&json!(false), &json!("needs_sign_in"))
    );
    assert!(s.d.sealed().is_empty());
}
