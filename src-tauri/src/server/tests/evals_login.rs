//! The web's login evals (`evals/login`, web 2fd24c272), case by case,
//! where the desktop has the behaviour and no other test already proves
//! it. Each test names its case id. Cases about the web's password reset
//! (retired here: `the_reset_by_authenticator_code_is_retired`), a proxy in
//! front of the app (lane114/proxy) and the XTS post-back (lane114/websync3)
//! are not here.

use super::*;
use crate::db::sqlite::user::TwoFactorFlags;
use crate::security::{hashing, totp};

const WRONG: &str = "Wrong-Guess-0!";

/// Whether the session behind `cookie` still exists (not signed out).
fn has_session(h: &H, cookie: &str) -> bool {
    h.ctx()
        .sessions
        .get(cookie.trim_start_matches("session="), h.ctx().now())
        .is_some()
}

fn login(password: &str) -> Request<Body> {
    multipart("/auth/login", &[("username", USER), ("password", password)])
}

/// The request from a device on the network at `ip`, sent by the app's own
/// page there.
fn from_lan(h: &H, mut r: Request<Body>, ip: &str) -> Request<Body> {
    r.extensions_mut()
        .insert(axum::extract::ConnectInfo(std::net::SocketAddr::new(
            ip.parse().unwrap(),
            50000,
        )));
    let own = format!("127.0.0.1:{}", h.ctx().server_config().http_port);
    r.headers_mut().insert(header::HOST, own.parse().unwrap());
    r.headers_mut()
        .insert(header::ORIGIN, format!("http://{}", own).parse().unwrap());
    r
}

/// Past the per-address request limit's one-minute window.
fn next_minute(h: &H) {
    let now = h.ctx().limiter.now();
    h.ctx()
        .limiter
        .freeze(Some(now + std::time::Duration::from_secs(61)));
}

fn require_totp(h: &H) {
    let id = AuthService::user_id(h.ctx(), USER).unwrap().unwrap();
    AuthService::set_two_factor(
        h.ctx(),
        id,
        TwoFactorFlags {
            enabled: true,
            login: true,
            password_reset: false,
            mcp: false,
        },
    )
    .unwrap();
}

/// The account's authenticator code `offset` seconds from now.
fn code(h: &H, offset: i64) -> String {
    let (_, secret) = AuthService::profile(h.ctx(), USER).unwrap().unwrap();
    let at = (h.ctx().now().timestamp() + offset) as u64;
    totp::generate(secret.unwrap().expose(), at).unwrap()
}

fn csrf_of(h: &H, cookie: &str) -> String {
    h.ctx()
        .sessions
        .get(cookie.trim_start_matches("session="), h.ctx().now())
        .unwrap()
        .csrf_token
}

/// The password step of a two-factor sign-in: its cookie and CSRF token.
async fn password_step(h: &H) -> (String, String) {
    let (s, headers, b) = h.send(login(PASSWORD)).await;
    let v: Value = serde_json::from_slice(&b).unwrap();
    assert_eq!(
        (s, v["status"].as_str()),
        (StatusCode::OK, Some("totp_required")),
        "{}",
        v
    );
    let cookie = cookie_from(&headers).unwrap();
    let csrf = csrf_of(h, &cookie);
    (cookie, csrf)
}

/// The code step: its status and, signed in, the new cookie.
async fn code_step(
    h: &H,
    (cookie, csrf): &(String, String),
    code: &str,
) -> (StatusCode, Option<String>) {
    let (s, headers, _) = h
        .send(with_session(
            post_json("/auth/login/totp", json!({"totp_code": code})),
            cookie,
            Some(csrf),
        ))
        .await;
    (s, cookie_from(&headers))
}

/// Whether `cookie` is a signed-in session (a route behind the user check
/// admits it).
async fn signed_in(h: &H, cookie: &str) -> bool {
    let r = with_session(get("/auth/active-sessions"), cookie, None);
    let (s, _) = h.json(json_accept(r)).await;
    s == StatusCode::OK
}

fn json_accept(mut r: Request<Body>) -> Request<Body> {
    r.headers_mut()
        .insert(header::ACCEPT, "application/json".parse().unwrap());
    r
}

/// `totp-code-works-once`: a code that signed in once cannot sign in a
/// second browser or change the two-factor settings; the next step's code
/// works.
#[tokio::test]
async fn totp_code_works_once() {
    let h = H::new();
    h.setup();
    require_totp(&h);
    let used = code(&h, 0);
    let (s, cookie) = code_step(&h, &password_step(&h).await, &used).await;
    assert_eq!(s, StatusCode::OK, "the code the first time");
    let signed = cookie.unwrap();
    let second = password_step(&h).await;
    assert_eq!(
        code_step(&h, &second, &used).await.0,
        StatusCode::UNAUTHORIZED
    );
    let (s, v) = h
        .json(with_session(
            post_json(
                "/auth/2fa/configure",
                json!({"totp_code": used, "totp_enabled": true, "totp_required_for_login": true}),
            ),
            &signed,
            Some(&csrf_of(&h, &signed)),
        ))
        .await;
    assert_eq!(
        s,
        StatusCode::UNAUTHORIZED,
        "the used code changed the settings: {}",
        v
    );
    h.t.clock.advance(chrono::Duration::seconds(30));
    next_minute(&h);
    assert_eq!(code_step(&h, &second, &code(&h, 0)).await.0, StatusCode::OK);
}

/// `totp-window-is-bounded`: codes from two minutes ago or ahead are
/// refused, the code for now is accepted.
#[tokio::test]
async fn totp_window_is_bounded() {
    let h = H::new();
    h.setup();
    require_totp(&h);
    let step = password_step(&h).await;
    for offset in [-120, 120] {
        assert_eq!(
            code_step(&h, &step, &code(&h, offset)).await.0,
            StatusCode::UNAUTHORIZED,
            "{offset}"
        );
    }
    assert_eq!(code_step(&h, &step, &code(&h, 0)).await.0, StatusCode::OK);
}

/// `totp-step-cannot-be-skipped`: before the code nothing signed-in is
/// reached, the code step lapses after five minutes, and a code without a
/// password step is refused.
#[tokio::test]
async fn totp_step_cannot_be_skipped() {
    let h = H::new();
    h.setup();
    h.save_broker_credentials();
    require_totp(&h);
    let step = password_step(&h).await;
    assert!(!signed_in(&h, &step.0).await, "signed in before the code");
    for r in [post_json("/apikey", json!({})), get("/auth/dashboard-data")] {
        let (s, _, _) = h
            .send(json_accept(with_session(r, &step.0, Some(&step.1))))
            .await;
        assert_eq!(s, StatusCode::UNAUTHORIZED);
    }
    let (_, v) = h
        .json(with_session(get("/auth/session-status"), &step.0, None))
        .await;
    assert_eq!(v["authenticated"], false, "{}", v);
    h.t.clock.advance(chrono::Duration::seconds(
        crate::session::web::PENDING_TOTP_SECS + 1,
    ));
    assert_eq!(
        code_step(&h, &step, &code(&h, 0)).await.0,
        StatusCode::UNAUTHORIZED
    );
    let (stranger, csrf) = h.session(false);
    assert_eq!(
        code_step(&h, &(stranger, csrf), &code(&h, 0)).await.0,
        StatusCode::UNAUTHORIZED
    );
}

/// `guesses-at-one-account-are-bounded`: 20 addresses guessing 5 times each
/// get at most 25 guesses checked in a minute; the account's budget then
/// holds every other address too, never this computer.
#[tokio::test]
async fn guesses_at_one_account_are_bounded() {
    let h = H::new();
    h.setup();
    let mut checked = 0;
    for a in 0..20 {
        for _ in 0..5 {
            let ip = format!("192.168.1.{}", 100 + a);
            let (s, _) = h.json(from_lan(&h, login(WRONG), &ip)).await;
            if s != StatusCode::TOO_MANY_REQUESTS {
                checked += 1;
            }
        }
    }
    assert!(checked <= 25, "{} guesses checked", checked);
    let (s, v) = h.json(from_lan(&h, login(PASSWORD), "192.168.1.200")).await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS, "{}", v);
    let (s, _) = h.json(login(PASSWORD)).await;
    assert_eq!(s, StatusCode::OK, "this computer is never held up by them");
}

/// The cookie a complete sign-in hands out to say this browser signed in.
pub(super) fn known_from(headers: &axum::http::HeaderMap) -> Option<String> {
    headers
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .find(|c| c.starts_with("openalgo_known="))
        .map(|c| c.split(';').next().unwrap_or_default().to_string())
}

/// Sign in from `ip` with password and code; the known-browser cookie
/// that complete sign-in hands out.
async fn sign_in_completely(h: &H, ip: &str) -> String {
    let (s, headers, b) = h.send(from_lan(h, login(PASSWORD), ip)).await;
    assert_eq!(s, StatusCode::OK, "{}", String::from_utf8_lossy(&b));
    let cookie = cookie_from(&headers).unwrap();
    let csrf = csrf_of(h, &cookie);
    let r = with_session(
        post_json("/auth/login/totp", json!({"totp_code": code(h, 0)})),
        &cookie,
        Some(&csrf),
    );
    let (s, headers, b) = h.send(from_lan(h, r, ip)).await;
    assert_eq!(s, StatusCode::OK, "{}", String::from_utf8_lossy(&b));
    known_from(&headers).expect("the known-browser cookie")
}

/// Strangers on 20 addresses spend the account's remote budget, in a new
/// minute; a new address is then refused before its password is checked.
async fn spend_the_accounts_budget(h: &H) {
    next_minute(h);
    for a in 0..20 {
        for _ in 0..5 {
            let ip = format!("192.168.1.{}", 100 + a);
            h.json(from_lan(h, login(WRONG), &ip)).await;
        }
    }
    let (s, v) = h.json(from_lan(h, login(PASSWORD), "192.168.1.200")).await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS, "{}", v);
}

/// The owner is not kept out by strangers who spent the account's budget
/// (security review 2026-12-20): the address that signed in completely
/// before, and a browser holding the cookie of that sign-in from a new
/// address, still reach the password check; a new address without it
/// does not, nor does an address whose sign-in stopped at the code step.
/// A fresh start (a new login) forgets both proofs.
#[tokio::test]
async fn the_owner_gets_in_while_the_accounts_budget_is_spent() {
    let h = H::new();
    h.setup();
    require_totp(&h);
    let home = "192.168.1.20";
    let known = sign_in_completely(&h, home).await;
    let halfway = "192.168.1.21";
    let (s, headers, _) = h.send(from_lan(&h, login(PASSWORD), halfway)).await;
    assert_eq!(s, StatusCode::OK);
    assert!(known_from(&headers).is_none(), "a code is still due");
    spend_the_accounts_budget(&h).await;
    let (s, v) = h.json(from_lan(&h, login(PASSWORD), home)).await;
    assert_eq!(v["status"], "totp_required", "{} {}", s, v);
    let mut r = from_lan(&h, login(PASSWORD), "192.168.1.201");
    r.headers_mut()
        .insert(header::COOKIE, known.parse().unwrap());
    let (s, v) = h.json(r).await;
    assert_eq!(v["status"], "totp_required", "{} {}", s, v);
    let mut r = from_lan(&h, login(PASSWORD), "192.168.1.202");
    r.headers_mut()
        .insert(header::COOKIE, "openalgo_known=made-up".parse().unwrap());
    let (s, _) = h.json(r).await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS);
    let (s, v) = h.json(from_lan(&h, login(PASSWORD), halfway)).await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS, "{}", v);
    // A fresh start replaces the login: neither proof holds any more.
    AuthService::start_fresh(h.ctx(), "Fresh-Pass-9$", "Fresh-Pass-9$").unwrap();
    let (s, v) = h.json(from_lan(&h, login("Fresh-Pass-9$"), home)).await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS, "{}", v);
    let mut r = from_lan(&h, login("Fresh-Pass-9$"), "192.168.1.203");
    r.headers_mut()
        .insert(header::COOKIE, known.parse().unwrap());
    let (s, v) = h.json(r).await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS, "{}", v);
}

/// Security audit 2026-12-21, M5: strangers who spent the account's budget
/// do not keep the signed-in owner from checks of its own password or
/// code. Two-factor settings and a password change from a signed-in
/// browser on a new address are checked, while a sign-in from another new
/// address waits; the per-address limits still hold for that browser.
#[tokio::test]
async fn the_signed_in_owner_is_not_held_by_the_accounts_spent_budget() {
    let h = H::new();
    h.setup();
    require_totp(&h);
    let (cookie, csrf) = h.session(true);
    next_minute(&h);
    for a in 0..20 {
        for _ in 0..5 {
            let ip = format!("192.168.1.{}", 100 + a);
            h.json(from_lan(&h, login(WRONG), &ip)).await;
        }
    }
    let (s, v) = h.json(from_lan(&h, login(PASSWORD), "192.168.1.200")).await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS, "{}", v);
    let owner = "192.168.1.30";
    let configure = with_session(
        post_json(
            "/auth/2fa/configure",
            json!({"totp_code": code(&h, 0), "totp_enabled": true, "totp_required_for_login": true}),
        ),
        &cookie,
        Some(&csrf),
    );
    let (s, v) = h.json(from_lan(&h, configure, owner)).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    let change = |old: &str| {
        with_session(
            multipart(
                "/auth/change-password",
                &[
                    ("old_password", old),
                    ("new_password", "Next-Pass-4$"),
                    ("confirm_password", "Next-Pass-4$"),
                ],
            ),
            &cookie,
            Some(&csrf),
        )
    };
    let (s, v) = h.json(from_lan(&h, change(WRONG), owner)).await;
    assert_ne!(s, StatusCode::TOO_MANY_REQUESTS, "{}", v);
    assert_ne!(s, StatusCode::OK, "{}", v);
    let (s, v) = h.json(from_lan(&h, change(PASSWORD), owner)).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
}

/// A stolen session cookie gets no more guesses from more addresses (M5
/// review): wrong current passwords and codes from many addresses spend
/// the session's own budget, the session is then signed out and even the
/// right password from it is refused, while the owner's own session still
/// changes two-factor settings and the password with the account's budget
/// spent by strangers.
#[tokio::test]
async fn a_stolen_session_is_signed_out_after_its_own_budget() {
    use crate::server::session_checks::SESSION_CHECK_FAILURES;
    let h = H::new();
    h.setup();
    require_totp(&h);
    let (owner, owner_csrf) = h.session(true);
    let (stolen, stolen_csrf) = h.session(true);
    next_minute(&h);
    for a in 0..20 {
        for _ in 0..5 {
            let ip = format!("192.168.1.{}", 100 + a);
            h.json(from_lan(&h, login(WRONG), &ip)).await;
        }
    }
    let change = |cookie: &str, csrf: &str, old: &str| {
        with_session(
            multipart(
                "/auth/change-password",
                &[
                    ("old_password", old),
                    ("new_password", "Next-Pass-4$"),
                    ("confirm_password", "Next-Pass-4$"),
                ],
            ),
            cookie,
            Some(csrf),
        )
    };
    let guess_code = |cookie: &str, csrf: &str| {
        with_session(
            post_json(
                "/auth/2fa/configure",
                json!({"totp_code": "000000", "totp_enabled": true, "totp_required_for_login": true}),
            ),
            cookie,
            Some(csrf),
        )
    };
    for n in 0..SESSION_CHECK_FAILURES {
        let ip = format!("10.9.{}.7", n);
        let r = if n % 2 == 0 {
            change(&stolen, &stolen_csrf, WRONG)
        } else {
            guess_code(&stolen, &stolen_csrf)
        };
        let (s, v) = h.json(from_lan(&h, r, &ip)).await;
        assert!(
            s == StatusCode::BAD_REQUEST || s == StatusCode::UNAUTHORIZED,
            "guess {}: {} {}",
            n,
            s,
            v
        );
    }
    assert!(
        !has_session(&h, &stolen),
        "the stolen session is signed out"
    );
    let (s, v) = h
        .json(from_lan(
            &h,
            change(&stolen, &stolen_csrf, PASSWORD),
            "10.9.200.7",
        ))
        .await;
    assert_ne!(s, StatusCode::OK, "{}", v);
    let owner_ip = "192.168.1.30";
    let configure = with_session(
        post_json(
            "/auth/2fa/configure",
            json!({"totp_code": code(&h, 0), "totp_enabled": true, "totp_required_for_login": true}),
        ),
        &owner,
        Some(&owner_csrf),
    );
    let (s, v) = h.json(from_lan(&h, configure, owner_ip)).await;
    assert_eq!(s, StatusCode::OK, "the owner's session: {}", v);
    let (s, v) = h
        .json(from_lan(
            &h,
            change(&owner, &owner_csrf, PASSWORD),
            owner_ip,
        ))
        .await;
    assert_eq!(s, StatusCode::OK, "the owner's password change: {}", v);
}

/// `password-change-is-rate-limited`: twelve wrong current passwords from
/// a signed-in browser have at most five checked in a minute, on both
/// change routes. (A checked wrong password answers 400; the rest are
/// refused: 429 by the per-address limit, or, once the session has spent
/// its own budget and was signed out, by the form's session check.)
#[tokio::test]
async fn password_change_is_rate_limited() {
    for (path, as_json) in [("/auth/change-password", false), ("/auth/change", true)] {
        let h = H::new();
        h.setup();
        let (cookie, csrf) = h.session(true);
        let mut statuses = Vec::new();
        for _ in 0..12 {
            let fields = [
                ("old_password", WRONG),
                ("new_password", "Next-Pass-4$"),
                ("confirm_password", "Next-Pass-4$"),
            ];
            let r = if as_json {
                post_json(
                    path,
                    json!({"old_password": WRONG, "new_password": "Next-Pass-4$", "confirm_password": "Next-Pass-4$"}),
                )
            } else {
                multipart(path, &fields)
            };
            let (s, v) = h.json(with_session(r, &cookie, Some(&csrf))).await;
            statuses.push((s, v["message"].as_str().unwrap_or_default().to_string()));
        }
        let expired = "Your session has expired. Refresh the page and try again.";
        let checked = statuses
            .iter()
            .filter(|(s, m)| *s == StatusCode::BAD_REQUEST && m != expired)
            .count();
        // The one that spent the session's budget says it is signed out.
        let spent = crate::server::session_checks::SESSION_SPENT;
        assert!(
            statuses.contains(&(StatusCode::UNAUTHORIZED, spent.to_string())),
            "{}: {:?}",
            path,
            statuses
        );
        assert!(checked <= 5, "{}: {:?}", path, statuses);
        assert!(!has_session(&h, &cookie), "{}", path);
    }
}

/// `password-rehashed-when-the-parameters-change`: a password stored with
/// weaker Argon2 parameters is stored again with the current ones at the
/// next sign-in, and still signs in. A wrong password rehashes nothing.
/// (The web's current parameters are m=65536,t=3,p=4; the desktop's own,
/// unchanged, are m=19456,t=2,p=1.)
#[tokio::test]
async fn password_rehashed_when_the_parameters_change() {
    let h = H::new();
    h.setup();
    let weak = h
        .ctx()
        .security
        .hash_password_with(PASSWORD, 8192, 1, 1)
        .unwrap();
    assert!(hashing::needs_rehash(&weak));
    let stored = || -> String {
        h.ctx()
            .sqlite
            .conn()
            .unwrap()
            .query_row("SELECT password_hash FROM users", [], |r| r.get(0))
            .unwrap()
    };
    let store = |hash: &str| {
        h.ctx()
            .sqlite
            .conn()
            .unwrap()
            .execute("UPDATE users SET password_hash = ?1", [hash])
            .unwrap();
    };
    store(&weak);
    assert_eq!(h.json(login(WRONG)).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(stored(), weak, "a wrong password rehashed it");
    assert_eq!(h.json(login(PASSWORD)).await.0, StatusCode::OK);
    let now = stored();
    assert!(
        now.contains("m=19456,t=2,p=1") && !hashing::needs_rehash(&now),
        "{}",
        now
    );
    assert_eq!(
        h.json(login(PASSWORD)).await.0,
        StatusCode::OK,
        "it still signs in"
    );
    assert_eq!(stored(), now, "a current hash is left alone");
}

/// `logout-voids-a-started-broker-login`: a broker login started before a
/// logout cannot complete after it, even once the trader signs in again.
#[tokio::test]
async fn logout_voids_a_started_broker_login() {
    let h = H::new();
    h.setup();
    h.save_broker_credentials();
    let (s, headers, _) = h.send(login(PASSWORD)).await;
    assert_eq!(s, StatusCode::OK);
    let cookie = cookie_from(&headers).unwrap();
    let (s, headers, _) = h
        .send(in_app(with_session(
            get("/zerodha/initiate-oauth"),
            &cookie,
            None,
        )))
        .await;
    assert_eq!(s, StatusCode::FOUND);
    let state = state_from_kite_url(&location(&headers));
    let (s, v) = h
        .json(with_session(
            post_json("/auth/logout", json!({})),
            &cookie,
            Some(&csrf_of(&h, &cookie)),
        ))
        .await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert_eq!(h.json(login(PASSWORD)).await.0, StatusCode::OK);
    let (s, headers, _) = h
        .send(get(&format!(
            "/zerodha/callback?status=success&action=login&request_token=rt1&state={}",
            state
        )))
        .await;
    assert_eq!(s, StatusCode::FOUND);
    assert!(
        location(&headers).starts_with("/broker?error="),
        "{}",
        location(&headers)
    );
    assert!(
        h.mock.last_auth.lock().is_none(),
        "a code reached the broker"
    );
    assert!(!h.ctx().is_broker_connected());
}

/// `sessions-capped-at-five`: six devices sign in; five are listed in
/// Active Sessions, and the one dropped (signed in longest ago) is signed
/// out. The list never carries a cookie.
#[tokio::test]
async fn sessions_capped_at_five() {
    let h = H::new();
    h.setup();
    let mut cookies = Vec::new();
    for device in 0..6 {
        let ip = format!("192.168.1.{}", 60 + device);
        let (s, headers, _) = h.send(from_lan(&h, login(PASSWORD), &ip)).await;
        assert_eq!(s, StatusCode::OK);
        cookies.push(cookie_from(&headers).unwrap());
        h.t.clock.advance(chrono::Duration::seconds(1));
    }
    let r = json_accept(with_session(
        get("/auth/active-sessions"),
        &cookies[5],
        None,
    ));
    let (s, v) = h.json(r).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert_eq!(v["count"], 5, "{}", v);
    let listed: Vec<&str> = v["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["session_id"].as_str().unwrap())
        .collect();
    let label = |c: &str| {
        crate::services::security_service::session_label(c.trim_start_matches("session="))
    };
    for (i, c) in cookies.iter().enumerate() {
        assert!(
            !v.to_string().contains(c.trim_start_matches("session=")),
            "a cookie was listed"
        );
        assert_eq!(signed_in(&h, c).await, i > 0, "device {}", i);
        assert_eq!(listed.contains(&label(c).as_str()), i > 0, "device {}", i);
    }
    assert_eq!(v["current_session_id"], label(&cookies[5]));
}

/// `session-rollover`: after the 03:00 rollover an API call is never
/// answered with the previous day's broker token, nor a 500, whether or not
/// a browser opened a page or the scheduler ran. The eval asks for
/// BROKER_SESSION_EXPIRED; the web itself answers "Invalid openalgo apikey"
/// (403) there (a known failure in its thresholds), and API parity keeps
/// the web's answer until the web changes it.
#[tokio::test]
async fn session_rollover() {
    let h = H::new(); // 2026-10-05 10:00 IST
    let key = h.setup();
    h.connect_broker();
    let ping = || post_json("/api/v1/ping", json!({"apikey": key}));
    let (s, v) = h.json(ping()).await;
    assert_eq!(
        (s, &v["data"]["message"]),
        (StatusCode::OK, &json!("pong")),
        "{}",
        v
    );
    h.t.clock.set(ist(2026, 10, 6, 3, 1));
    let web = json!({"status": "error", "message": "Invalid openalgo apikey"});
    for moment in ["before anything ran", "after a page", "after the scheduler"] {
        match moment {
            "after a page" => {
                let (cookie, _) = h.session(true);
                h.json(with_session(get("/auth/session-status"), &cookie, None))
                    .await;
            }
            "after the scheduler" => {
                crate::session::expire_if_crossed(h.ctx(), ist(2026, 10, 6, 2, 59)).await;
            }
            _ => {}
        }
        let (s, v) = h.json(ping()).await;
        assert_eq!((s, &v), (StatusCode::FORBIDDEN, &web), "{}", moment);
    }
}

/// `device-grant-survives-the-daily-logout`: the 03:00 rollover ends the
/// browser sessions and the broker session, not a signed-in device: it
/// keeps refreshing.
#[tokio::test]
async fn device_grant_survives_the_daily_logout() {
    let h = H::new();
    super::device_oauth::on(&h);
    h.connect_broker();
    let tokens = super::device_oauth::signed_in(&h, &["read:market"]).await;
    let (browser, _) = h.session(true);
    h.t.clock.set(ist(2026, 10, 6, 3, 1));
    assert!(crate::session::expire_if_crossed(h.ctx(), ist(2026, 10, 6, 2, 59)).await);
    assert!(
        !signed_in(&h, &browser).await,
        "the browser outlived the rollover"
    );
    let refresh = tokens["refresh_token"].as_str().unwrap();
    let (s, v) = super::device_oauth::refresh(&h, refresh).await;
    assert_eq!(
        s,
        StatusCode::OK,
        "the device's refresh after the rollover: {}",
        v
    );
}

/// `invalid-key-refused-and-counted`: each distinct wrong key is refused
/// and counted once for its address (a key the invalid-key cache already
/// refused is not counted again), and a valid key refused for want of a
/// broker session is not counted at all.
#[tokio::test]
async fn invalid_key_refused_and_counted() {
    let h = H::new();
    let key = h.setup();
    let ip = "192.168.1.77";
    let ping = |k: &str| from_lan(&h, post_json("/api/v1/ping", json!({"apikey": k})), ip);
    let mut statuses = Vec::new();
    for i in 1..=3u8 {
        statuses.push(h.json(ping(&format!("{:064x}", i))).await.0);
    }
    for _ in 0..3 {
        statuses.push(h.json(ping(&"f".repeat(64))).await.0);
    }
    statuses.push(h.json(ping(&key)).await.0);
    assert!(
        statuses.iter().all(|s| *s == StatusCode::FORBIDDEN),
        "{:?}",
        statuses
    );
    h.ctx().monitor.drain_now(h.ctx());
    let counted: i64 = h
        .ctx()
        .logs
        .conn()
        .unwrap()
        .query_row(
            "SELECT attempt_count FROM invalid_api_key_tracker WHERE ip_address = ?1",
            [ip],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(counted, 4);
}

/// `sign-in-starts-a-fresh-session`: what a browser session held before
/// its sign-in (a pending code step) does not survive into the signed-in
/// session, which gets a new cookie; the old one is gone.
#[tokio::test]
async fn sign_in_starts_a_fresh_session() {
    let h = H::new();
    h.setup();
    let (planted, _) = h.session(false);
    let id = planted.trim_start_matches("session=").to_string();
    let now = h.ctx().now();
    h.ctx().sessions.update(&id, |s| {
        s.pending_totp_user = Some("planted-user".into());
        s.pending_totp_started = Some(now);
    });
    let (s, headers, _) = h.send(with_session(login(PASSWORD), &planted, None)).await;
    assert_eq!(s, StatusCode::OK);
    let fresh = cookie_from(&headers).unwrap();
    assert_ne!(fresh, planted);
    assert!(
        h.ctx().sessions.get(&id, h.ctx().now()).is_none(),
        "the old session lives on"
    );
    let session = h
        .ctx()
        .sessions
        .get(fresh.trim_start_matches("session="), h.ctx().now())
        .unwrap();
    assert_eq!(session.user.as_deref(), Some(USER));
    assert!(session.pending_totp_user.is_none() && session.pending_totp_started.is_none());
}

/// `totp-secret-is-sealed-at-rest`: no column of the account's row holds
/// the authenticator secret, or its base32 text, in readable form.
#[tokio::test]
async fn totp_secret_is_sealed_at_rest() {
    let h = H::new();
    h.setup();
    let (_, secret) = AuthService::profile(h.ctx(), USER).unwrap().unwrap();
    let secret = secret
        .expect("an authenticator secret")
        .expose()
        .to_string();
    let conn = h.ctx().sqlite.conn().unwrap();
    let mut stmt = conn.prepare("SELECT * FROM users").unwrap();
    let columns = stmt.column_count();
    let row: Vec<String> = stmt
        .query_row([], |r| {
            Ok((0..columns)
                .map(|i| match r.get_ref(i).unwrap() {
                    rusqlite::types::ValueRef::Text(t) | rusqlite::types::ValueRef::Blob(t) => {
                        String::from_utf8_lossy(t).into_owned()
                    }
                    _ => String::new(),
                })
                .collect())
        })
        .unwrap();
    assert!(
        row.iter().all(|v| !v.contains(&secret)),
        "the secret is readable in the users table"
    );
}

/// `pending-broker-logins-are-capped`: pressing Connect again and again
/// keeps at most 16 broker logins open; the oldest beyond that can no
/// longer complete, the newest does.
#[tokio::test]
async fn pending_broker_logins_are_capped() {
    let h = H::new();
    h.setup();
    h.save_broker_credentials();
    let (cookie, _) = h.session(true);
    let mut states = Vec::new();
    for _ in 0..=crate::db::sqlite::oauth_state::MAX_PENDING {
        let (s, headers, _) = h
            .send(in_app(with_session(
                get("/zerodha/initiate-oauth"),
                &cookie,
                None,
            )))
            .await;
        assert_eq!(s, StatusCode::FOUND);
        states.push(state_from_kite_url(&location(&headers)));
        h.t.clock.advance(chrono::Duration::seconds(1));
    }
    let conn = h.ctx().sqlite.conn().unwrap();
    let open = crate::db::sqlite::oauth_state::count(&conn).unwrap();
    drop(conn);
    assert_eq!(open, crate::db::sqlite::oauth_state::MAX_PENDING);
    let callback = |state: &str| {
        get(&format!(
            "/zerodha/callback?status=success&action=login&request_token=rt1&state={}",
            state
        ))
    };
    let (_, headers, _) = h.send(callback(&states[0])).await;
    assert!(
        location(&headers).starts_with("/broker?error="),
        "the oldest completed"
    );
    assert!(h.mock.last_auth.lock().is_none());
    let (_, headers, _) = h.send(callback(states.last().unwrap())).await;
    assert_eq!(location(&headers), "/dashboard");
}

/// `rollover-offers-broker-relogin`: when the broker session ends while
/// the OpenAlgo sign-in stands, the session status says so and the broker
/// login starts at the broker's own page, not a dead dashboard.
#[tokio::test]
async fn rollover_offers_broker_relogin() {
    let h = H::new();
    h.setup();
    h.save_broker_credentials();
    h.connect_broker();
    let (cookie, _) = h.session(true);
    BrokerAuthService::revoke(h.ctx(), crate::events::SessionEndReason::Logout)
        .await
        .unwrap();
    let (_, v) = h
        .json(with_session(get("/auth/session-status"), &cookie, None))
        .await;
    assert_eq!(v["authenticated"], true, "{}", v);
    assert_eq!(v["broker_session_expired"], true, "{}", v);
    let (s, headers, _) = h
        .send(in_app(with_session(
            get("/zerodha/initiate-oauth"),
            &cookie,
            None,
        )))
        .await;
    assert_eq!(s, StatusCode::FOUND);
    assert!(
        location(&headers).starts_with("https://kite.zerodha.com/"),
        "{}",
        location(&headers)
    );
}

/// An address proof also lets anyone else behind that address (a carrier
/// or office NAT) past the account's spent budget (push review
/// 2026-12-21). What it lets through is bounded by the address's own
/// limits, which still hold for a proven address: 5 sign-in requests a
/// minute and 25 an hour, and the address's own failure backoff. Within
/// an hour a stranger sharing the owner's address gets at most those
/// guesses, and spends them from the owner's own allowance.
#[tokio::test]
async fn a_proven_address_is_still_held_by_its_own_limits() {
    let h = H::new();
    h.setup();
    require_totp(&h);
    let shared = "192.168.1.20";
    sign_in_completely(&h, shared).await;
    spend_the_accounts_budget(&h).await;
    let (mut checked, mut in_first_minute) = (0, 0);
    for minute in 0..57 {
        for _ in 0..6 {
            let (s, _) = h.json(from_lan(&h, login(WRONG), shared)).await;
            if s != StatusCode::TOO_MANY_REQUESTS {
                checked += 1;
                in_first_minute += usize::from(minute == 0);
            }
        }
        next_minute(&h);
    }
    assert!(in_first_minute > 0, "the proven address reaches the check");
    assert!(in_first_minute <= 5, "{in_first_minute} in one minute");
    assert!(checked <= 25, "{checked} guesses within an hour");
}
