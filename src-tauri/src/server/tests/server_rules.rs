//! docs/server-build.md W3 and W6 over HTTP: the app opened with the
//! server's keystore (it holds nothing; the keys come from the vault with
//! a sign-in) and the server's account rules: the account is never created
//! from a browser, two-factor sign-in is required, and the first sign-in
//! enrolls an authenticator before any session, page, key or broker opens.

use super::*;
use crate::security::account_rules::SETUP_ON_COMMAND_LINE;
use crate::security::keystore::NoKeyStore;
use crate::security::totp;
use crate::server::routes::two_factor_setup::ENROLL_FIRST;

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
    assert!(SETUP_ON_COMMAND_LINE.contains("openalgo-server setup"));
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

/// W6 (the checklist's TOTP line): after setup on the command line, the
/// first sign-in enrolls an authenticator before anything opens. While it
/// is pending there is no signed-in session, the keys stay locked (so
/// `/api/v1` answers the locked envelope), the broker pages and the code
/// step refuse; a wrong first code changes nothing; the right one switches
/// two-factor sign-in on and signs in. Every later sign-in asks for the
/// code, a sign-in without it gets no session, and the requirement cannot
/// be switched off.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_first_sign_in_enrolls_two_factor_before_anything_opens() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = server_app(dir.path());
    ctx.limiter.freeze(Some(std::time::Instant::now()));
    AuthService::setup(&ctx, USER, EMAIL, PASSWORD).unwrap();

    let (s, v, cookie) = sign_in(&ctx, PASSWORD).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert_eq!(v["status"], "totp_setup_required");
    assert_eq!(v["message"], ENROLL_FIRST);
    let cookie = cookie.unwrap();
    assert!(
        !ctx.security.is_unlocked(),
        "keys installed before enrollment"
    );
    assert!(api_is_locked(&ctx).await);
    let (_, v) = get_with(&ctx, "/auth/session-status", &cookie).await;
    assert_eq!(v["authenticated"], false, "{}", v);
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
    // The code step of an enrolled account is not a way round enrollment.
    let (s, v) = post_code(&ctx, "/auth/login/totp", &cookie, "123456").await;
    assert_eq!(
        (s, v["message"].as_str()),
        (StatusCode::BAD_REQUEST, Some(ENROLL_FIRST))
    );

    // The seed and its QR code, to the pending sign-in only, never cached.
    let (s, h, v) = send_to(
        &ctx,
        with_session(get("/auth/login/totp-setup"), &cookie, None),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    let cache = h.get(header::CACHE_CONTROL).unwrap().to_str().unwrap();
    assert!(cache.starts_with("no-store"), "{}", cache);
    let secret = v["totp_secret"].as_str().unwrap().to_string();
    assert!(v["qr_code"].as_str().is_some_and(|q| !q.is_empty()));
    let (s, _) = send_to_status(&ctx, get("/auth/login/totp-setup")).await;
    assert_eq!(
        s,
        StatusCode::UNAUTHORIZED,
        "the seed without the pending sign-in"
    );

    let (s, v) = post_code(
        &ctx,
        "/auth/login/totp-setup",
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
                "/auth/login/totp-setup",
                json!({"totp_code": code_now(&ctx, &secret)}),
            ),
            &cookie,
            Some(&csrf),
        ),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert_eq!(v["redirect"], "/broker");
    // The signed-in session has a new id, as every completed sign-in.
    let cookie = cookie_from(&h).unwrap();
    assert!(ctx.security.is_unlocked());
    assert!(!api_is_locked(&ctx).await);
    let (_, v) = get_with(&ctx, "/auth/session-status", &cookie).await;
    assert_eq!(v["authenticated"], true, "{}", v);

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

    // A minute later (the sign-in request limit is 5 a minute), a later
    // sign-in asks for the code; without the right one there is no
    // session, and the enrollment page is closed to it.
    let later_now = ctx.limiter.now() + std::time::Duration::from_secs(61);
    ctx.limiter.freeze(Some(later_now));
    let (s, v, later) = sign_in(&ctx, PASSWORD).await;
    assert_eq!(
        (s, v["status"].as_str()),
        (StatusCode::OK, Some("totp_required"))
    );
    let later = later.unwrap();
    let (s, _) = get_with(&ctx, "/auth/login/totp-setup", &later).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = post_code(&ctx, "/auth/login/totp", &later, &wrong_code(&ctx, &secret)).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (_, v) = get_with(&ctx, "/auth/session-status", &later).await;
    assert_eq!(v["authenticated"], false, "{}", v);
    close(ctx).await;
}

/// W6: after a start fresh (`openalgo-server reset`), the new password
/// signs in and enrolls an authenticator again; the old one is refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_start_fresh_enrolls_two_factor_again() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = server_app(dir.path());
    AuthService::setup(&ctx, USER, EMAIL, PASSWORD).unwrap();
    let id = AuthService::user_id(&ctx, USER).unwrap().unwrap();
    AuthService::set_two_factor(
        &ctx,
        id,
        crate::db::sqlite::user::TwoFactorFlags {
            enabled: true,
            login: true,
            ..Default::default()
        },
    )
    .unwrap();
    let (_, v, _) = sign_in(&ctx, PASSWORD).await;
    assert_eq!(v["status"], "totp_required");
    AuthService::start_fresh(&ctx, "Fresh@1234", "Fresh@1234").unwrap();
    let (s, _, _) = sign_in(&ctx, PASSWORD).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, v, _) = sign_in(&ctx, "Fresh@1234").await;
    assert_eq!(
        (s, v["status"].as_str()),
        (StatusCode::OK, Some("totp_setup_required"))
    );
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

async fn send_to_status(ctx: &Arc<AppState>, req: Request<Body>) -> (StatusCode, Value) {
    let (s, _, v) = send_to(ctx, req).await;
    (s, v)
}
