//! docs/server-build.md W3 and W6 over HTTP: the app opened with the
//! server's keystore (it holds nothing; the keys come from the vault with
//! a sign-in) and the server's account rules: the account is never created
//! from a browser, two-factor sign-in is required, and the authenticator is
//! set up on the server's terminal, never by a browser sign-in.

use super::*;
use crate::security::account_rules::{AUTHENTICATOR_ON_COMMAND_LINE, SETUP_ON_COMMAND_LINE};
use crate::security::keystore::NoKeyStore;
use crate::security::totp;

/// The app as `openalgo-server serve` opens it: no keychain, locked, the
/// server's rules.
fn server_app(dir: &std::path::Path) -> Arc<AppState> {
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

async fn close(ctx: Arc<AppState>) {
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

/// The API answer of a locked app: the web's 503 envelope.
async fn api_is_locked(ctx: &Arc<AppState>) -> bool {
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

/// W6: a fresh server cannot be claimed from a browser. The setup page
/// learns that the account is made on the command line, and `POST /setup`
/// is refused with the command to run, from a page on this computer and
/// even with the desktop window's proof; no account is created.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_fresh_server_cannot_be_claimed_from_a_browser() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = server_app(dir.path());
    let (s, _, v) = send_to(&ctx, get("/auth/check-setup")).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["needs_setup"], true);
    assert_eq!(v["setup_on_command_line"], true);

    let fields = [
        ("username", USER),
        ("email", EMAIL),
        ("password", PASSWORD),
        ("confirm_password", PASSWORD),
    ];
    let (_, h, v) = send_to(&ctx, get("/auth/csrf-token")).await;
    let cookie = cookie_from(&h).unwrap();
    let csrf = v["csrf_token"].as_str().unwrap().to_string();
    let attempts = [
        in_app(with_session(form("/setup", &fields), &cookie, Some(&csrf))),
        from_the_app_window(
            &ctx,
            in_app(with_session(form("/setup", &fields), &cookie, Some(&csrf))),
        ),
    ];
    for req in attempts {
        let (s, _, v) = send_to(&ctx, req).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{}", v);
        assert_eq!(v["message"], SETUP_ON_COMMAND_LINE);
    }
    assert!(SETUP_ON_COMMAND_LINE.contains("sudo openalgo-ctl setup"));
    assert!(AuthService::needs_setup(&ctx).unwrap());
    // Nor is there any way to start fresh or reset the account over HTTP.
    for r in routes::table() {
        let p = r.path.to_ascii_lowercase();
        assert!(
            !p.contains("fresh") && !p.contains("reset-account"),
            "{} {}",
            r.method,
            r.path
        );
    }
    close(ctx).await;
}

/// W6, trust on first use: a right password to an account with no
/// authenticator never enrolls one from a browser and never signs in. It
/// is refused (403) with the command to run on the server; no session, no
/// pending code step, the keys stay locked and `/api/v1` answers the locked
/// envelope. No route enrolls an authenticator over HTTP.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_password_alone_never_enrolls_or_signs_in() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = server_app(dir.path());
    // As a desktop data folder brought to the server would be.
    AuthService::setup(&ctx, USER, EMAIL, PASSWORD).unwrap();

    let (s, v, cookie) = sign_in(&ctx, PASSWORD).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{}", v);
    assert_eq!(v["status"], "error");
    assert_eq!(v["message"], AUTHENTICATOR_ON_COMMAND_LINE);
    assert!(AUTHENTICATOR_ON_COMMAND_LINE.contains("sudo openalgo-ctl setup"));
    assert!(!ctx.security.is_unlocked(), "keys installed");
    assert!(api_is_locked(&ctx).await);
    if let Some(cookie) = cookie {
        let (_, v) = get_with(&ctx, "/auth/session-status", &cookie).await;
        assert_eq!(v["authenticated"], false, "{}", v);
        let (s, _) = post_code(&ctx, "/auth/login/totp", &cookie, "123456").await;
        assert_eq!(
            s,
            StatusCode::UNAUTHORIZED,
            "a code step without a pending sign-in"
        );
    }
    for r in routes::table() {
        assert!(
            !r.path.contains("totp-setup") && !r.path.contains("enroll"),
            "{} {}",
            r.method,
            r.path
        );
    }
    close(ctx).await;
}

/// W6 (the checklist's TOTP line): after setup on the command line, which
/// enrolled the authenticator there, every sign-in asks for its code before
/// anything opens: without the right one there is no session and the keys
/// stay locked; with it the session starts. The requirement cannot be
/// switched off.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_sign_in_asks_for_the_code_of_the_authenticator_set_up_on_the_server() {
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

    // Two-factor sign-in cannot be switched off on the server.
    let csrf = csrf_of(&ctx, &cookie);
    let (s, _, v) = send_to(
        &ctx,
        with_session(
            post_json(
                "/auth/2fa/configure",
                json!({"totp_code": next_code(&ctx, &secret), "totp_enabled": false}),
            ),
            &cookie,
            Some(&csrf),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{}", v);
    let (_, v) = get_with(&ctx, "/auth/2fa/status", &cookie).await;
    assert_eq!(
        (
            v["totp_enabled"].as_bool(),
            v["totp_required_for_login"].as_bool()
        ),
        (Some(true), Some(true))
    );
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
/// sign-in signs in with its password alone, and the setup page shows its
/// form.
#[tokio::test]
async fn the_desktop_keeps_its_rules() {
    let h = H::new();
    assert!(!h.ctx().account_rules.two_factor_required());
    assert!(!h.ctx().account_rules.account_on_command_line());
    let (_, v) = h.json(get("/auth/check-setup")).await;
    assert_eq!(v["setup_on_command_line"], false);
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
}
