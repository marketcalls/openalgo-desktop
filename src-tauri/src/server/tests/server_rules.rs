//! docs/server-build.md W3 and W6 over HTTP: the app opened with the
//! server's keystore (it holds nothing; the keys come from the vault with
//! a sign-in) and the server's account rules: the account is created in a
//! browser from the setup form, as on the web, or only with the one-time
//! setup link on an instance that asks for one; two-factor sign-in is off
//! until the trader turns it on, and Profile shows a new authenticator
//! only after the password, never the stored seed.

use super::evals_security::folder_text;
use super::*;
use crate::security::account_rules::SETUP_NEEDS_LINK;
use crate::security::keystore::NoKeyStore;
use crate::security::totp;
use crate::server::ratelimit::SignInSource;
use crate::services::setup_link;

/// The app as `openalgo-server serve` opens it: no keychain, locked, the
/// server's rules.
pub(super) fn server_app(dir: &std::path::Path) -> Arc<AppState> {
    let ctx = AppState::open(
        dir,
        crate::state::OpenOptions {
            keystore: Arc::new(NoKeyStore),
            clock: Arc::new(crate::clock::SystemClock),
            brokers: Arc::new(BrokerRegistry::with(vec![
                Arc::new(MockBroker::new("zerodha")) as Arc<dyn crate::brokers::Broker>,
            ])),
        },
    )
    .unwrap();
    ctx.account_rules.use_server_rules();
    ctx
}

pub(super) async fn close(ctx: Arc<AppState>) {
    ctx.shutdown().await;
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
    while Arc::strong_count(&ctx) > 1 && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    drop(ctx);
}

/// A password sign-in from a browser: status, body, the session cookie.
async fn sign_in(ctx: &Arc<AppState>, password: &str) -> (StatusCode, Value, Option<String>) {
    let (s, h, v) = send_to(
        ctx,
        multipart("/auth/login", &[("username", USER), ("password", password)]),
    )
    .await;
    (s, v, cookie_from(&h))
}

fn csrf_of(ctx: &AppState, cookie: &str) -> String {
    ctx.sessions
        .get(cookie.trim_start_matches("session="), ctx.now())
        .unwrap()
        .csrf_token
}

async fn post_code(
    ctx: &Arc<AppState>,
    path: &str,
    cookie: &str,
    code: &str,
) -> (StatusCode, Value) {
    let csrf = csrf_of(ctx, cookie);
    let (s, _, v) = send_to(
        ctx,
        with_session(
            post_json(path, json!({"totp_code": code})),
            cookie,
            Some(&csrf),
        ),
    )
    .await;
    (s, v)
}

async fn get_with(ctx: &Arc<AppState>, path: &str, cookie: &str) -> (StatusCode, Value) {
    let (s, _, v) = send_to(ctx, with_session(get(path), cookie, None)).await;
    (s, v)
}

fn code_now(ctx: &AppState, secret: &str) -> String {
    totp::generate(secret, ctx.now().timestamp() as u64).unwrap()
}

/// The code of the next time step: accepted (a step either side is), and
/// not the step a code just spent (each step signs in once).
fn next_code(ctx: &AppState, secret: &str) -> String {
    totp::generate(secret, ctx.now().timestamp() as u64 + 30).unwrap()
}

/// A wrong code for `secret` now (and for the steps either side).
fn wrong_code(ctx: &AppState, secret: &str) -> String {
    let now = ctx.now().timestamp() as u64;
    (0..1_000_000u32)
        .map(|n| format!("{:06}", n))
        .find(|c| totp::verify(secret, c, now).is_none())
        .unwrap()
}

/// The limiter's clock six minutes on: the sign-in page's per-minute
/// limit and any sign-in wait are behind, the session's hour is not.
fn later(ctx: &AppState) {
    let now = ctx.limiter.now();
    ctx.limiter
        .freeze(Some(now + std::time::Duration::from_secs(6 * 60)));
}

/// A signed-in session's POST of `body` to `path`.
async fn post_signed_in(
    ctx: &Arc<AppState>,
    path: &str,
    cookie: &str,
    body: Value,
) -> (StatusCode, axum::http::HeaderMap, Value) {
    later(ctx);
    let csrf = csrf_of(ctx, cookie);
    send_to(
        ctx,
        with_session(post_json(path, body), cookie, Some(&csrf)),
    )
    .await
}

/// The setup page's POST with the link's `token`.
async fn set_up_with(ctx: &Arc<AppState>, token: &str) -> (StatusCode, Value) {
    later(ctx);
    let (_, h, v) = send_to(ctx, get("/auth/csrf-token")).await;
    let cookie = cookie_from(&h).unwrap();
    let csrf = v["csrf_token"].as_str().unwrap().to_string();
    let fields = [
        ("username", USER),
        ("email", EMAIL),
        ("password", PASSWORD),
        ("confirm_password", PASSWORD),
        ("setup_token", token),
    ];
    let (s, _, v) = send_to(
        ctx,
        in_app(with_session(form("/setup", &fields), &cookie, Some(&csrf))),
    )
    .await;
    (s, v)
}

/// The API answer of a locked app: the web's 503 envelope.
pub(super) async fn api_is_locked(ctx: &Arc<AppState>) -> bool {
    let (s, _, v) = send_to(
        ctx,
        post_json(
            "/api/v1/market/holidays",
            json!({"apikey": "not-a-real-key"}),
        ),
    )
    .await;
    s == StatusCode::SERVICE_UNAVAILABLE
        && v == json!({"status": "error", "message": crate::services::core::API_LOCKED})
}

/// The setup page's POST from a visitor at `peer` (a device on the
/// internet, as nginx would name it), from the form alone.
async fn set_up_from(ctx: &Arc<AppState>, peer: &str, username: &str) -> (StatusCode, Value) {
    later(ctx);
    let (_, h, v) = send_to(ctx, get("/auth/csrf-token")).await;
    let cookie = cookie_from(&h).unwrap();
    let csrf = v["csrf_token"].as_str().unwrap().to_string();
    let fields = [
        ("username", username),
        ("email", EMAIL),
        ("password", PASSWORD),
        ("confirm_password", PASSWORD),
    ];
    let r = with_session(form("/setup", &fields), &cookie, Some(&csrf));
    let mut r = super::security::from_peer(in_app(r), peer);
    let own = format!("http://127.0.0.1:{}", ctx.server_config().http_port);
    r.headers_mut().insert(header::ORIGIN, own.parse().unwrap());
    let (s, _, v) = send_to(ctx, r).await;
    (s, v)
}

fn account_name(ctx: &AppState) -> Option<String> {
    let conn = ctx.sqlite.conn().unwrap();
    crate::db::sqlite::user::find_first(&conn)
        .unwrap()
        .map(|u| u.username)
}

/// W6 (maintainer, 2026-12-22: "cant we have the setup like openalgo
/// web"): while no account exists, the first visitor from any address
/// creates it with the setup form alone. Then setup is closed for good: a
/// second visitor's form is refused, spends that visitor's sign-in budget
/// and changes nothing. No route starts fresh over HTTP.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_fresh_server_is_set_up_from_the_form_like_the_web() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = server_app(dir.path());
    ctx.limiter.freeze(Some(std::time::Instant::now()));
    let (s, _, v) = send_to(&ctx, get("/auth/check-setup")).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        v,
        json!({"status": "success", "needs_setup": true, "needs_setup_link": false})
    );

    let (s, v) = set_up_from(&ctx, "203.0.113.7", USER).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert_eq!(v["redirect"], "/login");
    assert!(!AuthService::needs_setup(&ctx).unwrap());
    assert!(!ctx.security.is_unlocked());
    let (_, _, v) = send_to(&ctx, get("/auth/check-setup")).await;
    assert_eq!(
        v,
        json!({"status": "success", "needs_setup": false, "needs_setup_link": false})
    );

    let stranger: std::net::IpAddr = "203.0.113.8".parse().unwrap();
    let (s, v) = set_up_from(&ctx, "203.0.113.8", "intruder").await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{}", v);
    assert_eq!(v["redirect"], "/login");
    assert!(v["message"]
        .as_str()
        .unwrap()
        .starts_with("An account already exists"));
    assert_eq!(
        ctx.limiter
            .backoff
            .failures(SignInSource::Network(stranger)),
        1
    );
    assert_eq!(account_name(&ctx).as_deref(), Some(USER));
    for r in routes::table() {
        let p = r.path.to_ascii_lowercase();
        // An Agent chat begun afresh, which changes no account.
        const CHAT: &str = "/agent/api/conversations/{id}/fresh-start";
        if p.strip_prefix(CHAT)
            .is_some_and(|rest| ["", "/undo"].contains(&rest))
        {
            continue;
        }
        assert!(
            !p.contains("fresh") && !p.contains("reset-account"),
            "{} {}",
            r.method,
            r.path
        );
    }
    close(ctx).await;
}

/// Two first visitors at once create one account: the check that none
/// exists and the creation are one transaction.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_first_visitors_create_one_account() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = server_app(dir.path());
    ctx.limiter.freeze(Some(std::time::Instant::now()));
    let (a, b) = tokio::join!(
        set_up_from(&ctx, "203.0.113.7", "first"),
        set_up_from(&ctx, "203.0.113.8", "second"),
    );
    let mut codes = [a.0, b.0];
    codes.sort();
    assert_eq!(
        codes,
        [StatusCode::OK, StatusCode::BAD_REQUEST],
        "{} {}",
        a.1,
        b.1
    );
    let conn = ctx.sqlite.conn().unwrap();
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))
        .unwrap();
    assert_eq!(count, 1);
    drop(conn);
    close(ctx).await;
}

/// W6, opt-in: an instance that asks for its setup link (`setup-link`
/// issued) is set up only with it. Without a token, with a wrong, replaced
/// or expired one (even from the desktop window's proof), `POST /setup` is
/// refused and each wrong token spends the source's sign-in budget; the
/// link's token creates the account once, then the link is gone and setup
/// is closed. The token reaches no file in the data folder.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_instance_that_asks_for_its_link_is_set_up_only_with_it() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = server_app(dir.path());
    ctx.limiter.freeze(Some(std::time::Instant::now()));
    let first = setup_link::issue(dir.path(), ctx.now()).unwrap();
    let (_, _, v) = send_to(&ctx, get("/auth/check-setup")).await;
    assert_eq!(
        v,
        json!({"status": "success", "needs_setup": true, "needs_setup_link": true})
    );
    for token in ["", "not-the-link"] {
        let (s, v) = set_up_with(&ctx, token).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{}", v);
        assert_eq!(v["message"], SETUP_NEEDS_LINK);
    }
    assert!(SETUP_NEEDS_LINK.contains("sudo openalgo-ctl setup-link"));
    assert_eq!(ctx.limiter.backoff.failures(SignInSource::Local), 2);
    let (s, _) = set_up_from(&ctx, "203.0.113.7", USER).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "the form alone from a visitor");

    // A link issued 8 days ago has expired.
    let old = setup_link::issue(
        dir.path(),
        ctx.now() - chrono::Duration::days(setup_link::VALID_FOR_DAYS + 1),
    )
    .unwrap();
    let (s, v) = set_up_with(&ctx, old.expose()).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{}", v);
    assert_eq!(v["message"], setup_link::LINK_EXPIRED);
    assert!(AuthService::needs_setup(&ctx).unwrap());

    let token = setup_link::issue(dir.path(), ctx.now()).unwrap();
    for replaced in [&first, &old] {
        let (s, v) = set_up_with(&ctx, replaced.expose()).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "a replaced link: {}", v);
    }
    let (s, v) = set_up_with(&ctx, token.expose()).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert_eq!(v["redirect"], "/login");
    assert!(!AuthService::needs_setup(&ctx).unwrap());
    assert!(!dir.path().join(setup_link::FILE).exists());
    let (s, v) = set_up_with(&ctx, token.expose()).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "the link again: {}", v);
    assert_eq!(v["redirect"], "/login");
    for (file, text) in folder_text(dir.path()) {
        assert!(!text.contains(token.expose()), "{} holds the token", file);
    }
    close(ctx).await;
}

/// The account from the setup page signs in with its password alone (two-factor
/// sign-in is off by default), from a browser: the keys open and the API
/// answers. Until then, after every start, everything stays locked.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_password_alone_signs_in_while_two_factor_is_off() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = server_app(dir.path());
    ctx.limiter.freeze(Some(std::time::Instant::now()));
    let (s, v) = set_up_from(&ctx, "203.0.113.7", USER).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert!(!ctx.security.is_unlocked());
    assert!(api_is_locked(&ctx).await);
    later(&ctx);
    let (s, v, cookie) = sign_in(&ctx, PASSWORD).await;
    assert_eq!(
        (s, v["status"].as_str()),
        (StatusCode::OK, Some("success")),
        "{}",
        v
    );
    assert!(ctx.security.is_unlocked());
    assert!(!api_is_locked(&ctx).await);
    let (_, v) = get_with(&ctx, "/auth/session-status", &cookie.unwrap()).await;
    assert_eq!(v["authenticated"], true, "{}", v);
    close(ctx).await;
}

/// Profile turns two-factor sign-in on only with the password entered
/// again in that request: the answer carries a new key and QR code, never
/// cached, and a new one each time (an abandoned one is never used); the
/// seed stored at setup never leaves the server; only a code from the new
/// app turns it on, after which a sign-in asks for the code. Turning it off
/// needs the password and a current code. The web's `/auth/2fa/configure`
/// is refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn profile_turns_two_factor_on_with_the_password_and_a_code() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = server_app(dir.path());
    ctx.limiter.freeze(Some(std::time::Instant::now()));
    AuthService::setup(&ctx, USER, EMAIL, PASSWORD).unwrap();
    let (_, _, cookie) = sign_in(&ctx, PASSWORD).await;
    let cookie = cookie.unwrap();
    let (_, v) = get_with(&ctx, "/auth/profile-data", &cookie).await;
    assert_eq!(v["data"]["totp_secret"], Value::Null, "{}", v);
    assert_eq!(v["data"]["qr_code"], Value::Null, "{}", v);

    let (s, _, v) = post_signed_in(
        &ctx,
        "/auth/2fa/configure",
        &cookie,
        json!({"totp_code": "123456", "totp_enabled": true}),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{}", v);

    let (s, _, v) = post_signed_in(&ctx, "/auth/2fa/enroll", &cookie, json!({})).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "no password: {}", v);
    assert_eq!(v["totp_secret"], Value::Null);
    let (s, _, v) = post_signed_in(
        &ctx,
        "/auth/2fa/enroll",
        &cookie,
        json!({"password": "Wrong@1234"}),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{}", v);

    let (s, h, first) = post_signed_in(
        &ctx,
        "/auth/2fa/enroll",
        &cookie,
        json!({"password": PASSWORD}),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{}", first);
    assert!(h["cache-control"].to_str().unwrap().starts_with("no-store"));
    let first = first["totp_secret"].as_str().unwrap().to_string();
    let (_, _, second) = post_signed_in(
        &ctx,
        "/auth/2fa/enroll",
        &cookie,
        json!({"password": PASSWORD}),
    )
    .await;
    assert!(second["qr_code"].as_str().is_some_and(|q| !q.is_empty()));
    let second = second["totp_secret"].as_str().unwrap().to_string();
    assert_ne!(first, second, "an enrollment's key was used again");

    // The abandoned key's code does not turn it on (unless it happens to
    // be the new key's too).
    let stale = code_now(&ctx, &first);
    if totp::verify(&second, &stale, ctx.now().timestamp() as u64).is_none() {
        let (s, _, v) = post_signed_in(
            &ctx,
            "/auth/2fa/enroll/confirm",
            &cookie,
            json!({"totp_code": stale}),
        )
        .await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{}", v);
    }
    let (s, _, v) = post_signed_in(
        &ctx,
        "/auth/2fa/enroll/confirm",
        &cookie,
        json!({"totp_code": code_now(&ctx, &second)}),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    let (_, v) = get_with(&ctx, "/auth/2fa/status", &cookie).await;
    assert_eq!(v["totp_required_for_login"], true, "{}", v);
    let (s, _, _) = post_signed_in(
        &ctx,
        "/auth/2fa/enroll",
        &cookie,
        json!({"password": PASSWORD}),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "a second app over the first");
    let (_, v) = get_with(&ctx, "/auth/profile-data", &cookie).await;
    assert!(!v.to_string().contains(&second), "{}", v);

    later(&ctx);
    let (s, v, _) = sign_in(&ctx, PASSWORD).await;
    assert_eq!(
        (s, v["status"].as_str()),
        (StatusCode::OK, Some("totp_required"))
    );

    // Off: the password and a current code.
    let (s, _, v) = post_signed_in(
        &ctx,
        "/auth/2fa/off",
        &cookie,
        json!({"password": PASSWORD, "totp_code": wrong_code(&ctx, &second)}),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{}", v);
    let (s, _, v) = post_signed_in(
        &ctx,
        "/auth/2fa/off",
        &cookie,
        json!({"password": PASSWORD, "totp_code": next_code(&ctx, &second)}),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    later(&ctx);
    let (s, v, _) = sign_in(&ctx, PASSWORD).await;
    assert_eq!(
        (s, v["status"].as_str()),
        (StatusCode::OK, Some("success")),
        "{}",
        v
    );
    close(ctx).await;
}

/// Wrong passwords and codes on Profile spend the session's own budget: each
/// is told on the page (400, which keeps it), and the fifth signs the
/// session out (401, the cookie cleared); the source's sign-in budget
/// counts them too.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn wrong_answers_on_profile_sign_the_session_out() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = server_app(dir.path());
    ctx.limiter.freeze(Some(std::time::Instant::now()));
    AuthService::setup(&ctx, USER, EMAIL, PASSWORD).unwrap();
    let (_, _, cookie) = sign_in(&ctx, PASSWORD).await;
    let cookie = cookie.unwrap();
    for n in 1..=5 {
        let (s, _, v) = post_signed_in(
            &ctx,
            "/auth/2fa/enroll",
            &cookie,
            json!({"password": format!("Wrong@123{}", n)}),
        )
        .await;
        let expected = if n < 5 {
            StatusCode::BAD_REQUEST
        } else {
            StatusCode::UNAUTHORIZED
        };
        assert_eq!(s, expected, "{}: {}", n, v);
    }
    let (_, v) = get_with(&ctx, "/auth/session-status", &cookie).await;
    assert_eq!(v["authenticated"], false, "{}", v);
    assert!(ctx.limiter.backoff.failures(SignInSource::Local) >= 1);
    close(ctx).await;
}

/// The authenticator seed stored for the account (keys unlocked by a
/// sign-in).
fn stored_seed(ctx: &AppState) -> Option<String> {
    let (_, seed) = AuthService::profile(ctx, USER).unwrap().unwrap();
    seed.map(|s| s.expose().to_string())
}

/// An enrollment started in one session before another session turned
/// two-factor sign-in on is refused at its confirmation, and the
/// authenticator the other session set up stays (security review
/// 2026-12-21: confirm stored the session's secret without looking again).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_enrollment_never_replaces_one_confirmed_in_another_session() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = server_app(dir.path());
    ctx.limiter.freeze(Some(std::time::Instant::now()));
    AuthService::setup(&ctx, USER, EMAIL, PASSWORD).unwrap();
    let first = sign_in(&ctx, PASSWORD).await.2.unwrap();
    later(&ctx);
    let second = sign_in(&ctx, PASSWORD).await.2.unwrap();
    let mut keys = Vec::new();
    for cookie in [&first, &second] {
        let (s, _, v) = post_signed_in(
            &ctx,
            "/auth/2fa/enroll",
            cookie,
            json!({"password": PASSWORD}),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{}", v);
        keys.push(v["totp_secret"].as_str().unwrap().to_string());
    }
    later(&ctx);
    let (s, v) = post_code(
        &ctx,
        "/auth/2fa/enroll/confirm",
        &second,
        &code_now(&ctx, &keys[1]),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    later(&ctx);
    let (s, v) = post_code(
        &ctx,
        "/auth/2fa/enroll/confirm",
        &first,
        &next_code(&ctx, &keys[0]),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{}", v);
    assert_eq!(stored_seed(&ctx).as_deref(), Some(keys[1].as_str()));
    close(ctx).await;
}

/// The same race with the terminal, which turns two-factor sign-in on
/// without the browser sessions: the enrollment's confirmation looks again
/// inside its transaction and refuses, leaving the terminal's authenticator.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_enrollment_never_replaces_one_set_up_on_the_terminal_meanwhile() {
    use crate::services::two_factor_service::{self as two_factor, Confirm, Start};
    let dir = tempfile::tempdir().unwrap();
    let ctx = server_app(dir.path());
    ctx.limiter.freeze(Some(std::time::Instant::now()));
    AuthService::setup(&ctx, USER, EMAIL, PASSWORD).unwrap();
    let cookie = sign_in(&ctx, PASSWORD).await.2.unwrap();
    let session = cookie.trim_start_matches("session=").to_string();
    let Start::Started(pending) = two_factor::start(&ctx, &session, USER, PASSWORD).unwrap() else {
        panic!("the enrollment did not start");
    };
    let terminal = totp::generate_secret();
    assert!(AuthService::add_authenticator(&ctx, USER, &terminal, &ctx.security).unwrap());
    let code = code_now(&ctx, pending.secret.expose());
    assert_eq!(
        two_factor::confirm(&ctx, &session, USER, &code).unwrap(),
        Confirm::AlreadyOn
    );
    assert_eq!(stored_seed(&ctx).as_deref(), Some(terminal.as_str()));
    close(ctx).await;
}

/// An authenticator stored but not asked at sign-in still counts as on:
/// Profile shows no new key, so the password alone never replaces it
/// (security review 2026-12-21: the gate read the sign-in requirement,
/// not the stored seed). Turning it off needs a code from it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stored_authenticator_is_never_replaced_with_the_password_alone() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = server_app(dir.path());
    ctx.limiter.freeze(Some(std::time::Instant::now()));
    let seed = totp::generate_secret();
    AuthService::setup_with_authenticator(&ctx, USER, EMAIL, PASSWORD, &seed).unwrap();
    let id = {
        let conn = ctx.sqlite.conn().unwrap();
        crate::db::sqlite::user::find_by_username(&conn, USER)
            .unwrap()
            .unwrap()
            .id
    };
    let login_off = crate::db::sqlite::user::TwoFactorFlags {
        enabled: true,
        login: false,
        password_reset: false,
        mcp: false,
    };
    AuthService::set_two_factor(&ctx, id, login_off).unwrap();
    let (s, v, cookie) = sign_in(&ctx, PASSWORD).await;
    assert_eq!(v["status"], "success", "{} {}", s, v);
    let cookie = cookie.unwrap();
    let (s, _, v) = post_signed_in(
        &ctx,
        "/auth/2fa/enroll",
        &cookie,
        json!({"password": PASSWORD}),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{}", v);
    assert_eq!(v["totp_secret"], Value::Null);
    assert!(
        v["message"].as_str().unwrap().contains("already on"),
        "{}",
        v
    );
    assert_eq!(stored_seed(&ctx).as_deref(), Some(seed.as_str()));
    close(ctx).await;
}

/// W6 (the checklist's TOTP line): once two-factor sign-in is on (here
/// set up on the command line), every sign-in asks for its code before
/// anything opens: without the right one there is no session and the keys
/// stay locked; with it the session starts.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_sign_in_asks_for_the_code_once_two_factor_is_on() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = server_app(dir.path());
    ctx.limiter.freeze(Some(std::time::Instant::now()));
    let secret = totp::generate_secret();
    AuthService::setup_with_authenticator(&ctx, USER, EMAIL, PASSWORD, &secret).unwrap();

    let (s, v, cookie) = sign_in(&ctx, PASSWORD).await;
    assert_eq!(
        (s, v["status"].as_str()),
        (StatusCode::OK, Some("totp_required")),
        "{}",
        v
    );
    let cookie = cookie.unwrap();
    assert!(
        !ctx.security.is_unlocked(),
        "keys installed before the code"
    );
    assert!(api_is_locked(&ctx).await);
    for path in [
        "/auth/profile-data",
        "/auth/2fa/status",
        "/api/broker/configured",
        "/zerodha/initiate-oauth",
    ] {
        let (s, _) = get_with(&ctx, path, &cookie).await;
        assert!(
            s == StatusCode::UNAUTHORIZED || s.is_redirection(),
            "{} answered {}",
            path,
            s
        );
    }
    let (s, v) = post_code(
        &ctx,
        "/auth/login/totp",
        &cookie,
        &wrong_code(&ctx, &secret),
    )
    .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "{}", v);
    assert!(!ctx.security.is_unlocked());
    let csrf = csrf_of(&ctx, &cookie);
    let (s, h, v) = send_to(
        &ctx,
        with_session(
            post_json(
                "/auth/login/totp",
                json!({"totp_code": code_now(&ctx, &secret)}),
            ),
            &cookie,
            Some(&csrf),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    let cookie = cookie_from(&h).unwrap_or(cookie);
    assert!(ctx.security.is_unlocked());
    assert!(!api_is_locked(&ctx).await);
    let (_, v) = get_with(&ctx, "/auth/session-status", &cookie).await;
    assert_eq!(v["authenticated"], true, "{}", v);
    // The seed set up on the terminal never leaves it, even to the fully
    // signed-in session: a stolen cookie cannot copy the second factor
    // (security audit 2026-12-21, M3).
    let (s, v) = get_with(&ctx, "/auth/profile-data", &cookie).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert_eq!(v["data"]["username"], USER, "{}", v);
    assert_eq!(v["data"]["totp_secret"], Value::Null, "{}", v);
    assert_eq!(v["data"]["qr_code"], Value::Null, "{}", v);
    assert!(!v.to_string().contains(&secret), "{}", v);

    close(ctx).await;
}

/// W6: after `openalgo-server reset`, which set up a new authenticator on
/// the terminal, the new password asks for the new authenticator's code;
/// the old password is refused and the old authenticator's code is not
/// taken.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reset_asks_for_the_new_authenticator() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = server_app(dir.path());
    ctx.limiter.freeze(Some(std::time::Instant::now()));
    let old = totp::generate_secret();
    AuthService::setup_with_authenticator(&ctx, USER, EMAIL, PASSWORD, &old).unwrap();
    let (_, v, _) = sign_in(&ctx, PASSWORD).await;
    assert_eq!(v["status"], "totp_required");
    let new = totp::generate_secret();
    AuthService::start_fresh_with_authenticator(&ctx, "Fresh@1234", &new).unwrap();
    let (s, _, _) = sign_in(&ctx, PASSWORD).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, v, cookie) = sign_in(&ctx, "Fresh@1234").await;
    assert_eq!(
        (s, v["status"].as_str()),
        (StatusCode::OK, Some("totp_required"))
    );
    let cookie = cookie.unwrap();
    let old_code = code_now(&ctx, &old);
    if totp::verify(&new, &old_code, ctx.now().timestamp() as u64).is_none() {
        let (s, _) = post_code(&ctx, "/auth/login/totp", &cookie, &old_code).await;
        assert_eq!(s, StatusCode::UNAUTHORIZED, "the old authenticator");
    }
    let (s, v) = post_code(&ctx, "/auth/login/totp", &cookie, &code_now(&ctx, &new)).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    close(ctx).await;
}

/// The desktop's rules are unchanged: an account without two-factor
/// sign-in signs in with its password alone, the setup page needs no link,
/// and Profile's server-only two-factor routes are not there.
#[tokio::test]
async fn the_desktop_keeps_its_rules() {
    let h = H::new();
    assert!(!h.ctx().account_rules.setup_from_any_browser());
    assert!(!h.ctx().account_rules.authenticator_behind_password());
    let (_, v) = h.json(get("/auth/check-setup")).await;
    assert_eq!(v, json!({"status": "success", "needs_setup": true}));
    h.setup();
    let (s, v) = h
        .json(multipart(
            "/auth/login",
            &[("username", USER), ("password", PASSWORD)],
        ))
        .await;
    assert_eq!(
        (s, v["status"].as_str()),
        (StatusCode::OK, Some("success")),
        "{}",
        v
    );
    let (cookie, csrf) = h.session(true);
    let (s, _) = h
        .json(with_session(
            post_json("/auth/2fa/enroll", json!({"password": PASSWORD})),
            &cookie,
            Some(&csrf),
        ))
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}
