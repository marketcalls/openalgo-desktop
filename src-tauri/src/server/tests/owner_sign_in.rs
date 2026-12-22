//! Pre-release review 2026-12-22 (H1, H2, L1): the owner of an OpenAlgo
//! server signs in while strangers do their worst against its sign-in:
//! from more addresses than the tables hold, across a restart, and after a
//! password change. What lets the owner in is a browser or an address that
//! signed in before; what the setup form asks for is its link.

use super::evals_login::known_from;
use super::server_rules::{api_is_locked, close, server_app};
use super::*;
use crate::server::ratelimit::BACKOFF_NETWORK_SOURCES;
use crate::server::sign_in_guard::{claim_sign_in, login_limited, SignInCaller};
use crate::server::source::Source;
use crate::services::setup_link;
use axum::response::IntoResponse;

const HOME: &str = "198.51.100.7";
const OFFICE: &str = "198.51.100.200";
const NEXT_PASSWORD: &str = "Next-Pass-4$";

/// `r` sent by the app's own page in a browser at `ip`.
fn at(ctx: &AppState, r: Request<Body>, ip: &str) -> Request<Body> {
    let mut r = super::security::from_peer(in_app(r), ip);
    let own = format!("http://127.0.0.1:{}", ctx.server_config().http_port);
    r.headers_mut().insert(header::ORIGIN, own.parse().unwrap());
    r
}

/// A browser: where it is, and its known-browser cookie, if it has one.
#[derive(Clone, Copy)]
struct Browser<'a>(&'a str, Option<&'a str>);

/// The password step from `browser`: its status and what the browser
/// keeps.
async fn sign_in(
    ctx: &Arc<AppState>,
    browser: Browser<'_>,
    password: &str,
) -> (StatusCode, axum::http::HeaderMap) {
    let Browser(ip, known) = browser;
    let mut r = at(
        ctx,
        multipart("/auth/login", &[("username", USER), ("password", password)]),
        ip,
    );
    if let Some(known) = known {
        r.headers_mut()
            .insert(header::COOKIE, known.parse().unwrap());
    }
    let (s, headers, _) = send_to(ctx, r).await;
    (s, headers)
}

/// Signs in completely from `ip`: the session cookie and the known-browser
/// cookie.
async fn signed_in_at(ctx: &Arc<AppState>, ip: &str) -> (String, String) {
    let (s, headers) = sign_in(ctx, Browser(ip, None), PASSWORD).await;
    assert_eq!(s, StatusCode::OK, "{}", ip);
    (
        cookie_from(&headers).unwrap(),
        known_from(&headers).expect("the known-browser cookie"),
    )
}

/// Two hours pass, and in the last 50 minutes of them (so that the
/// account's hour is theirs) strangers at `n` addresses of their own (from
/// `first` on) each try one wrong password. Every check the sign-in page
/// makes before it looks at the password is made here; the password itself
/// only counts as wrong.
fn strangers_try(ctx: &AppState, first: u32, n: u32) {
    let end = ctx.limiter.now() + std::time::Duration::from_secs(2 * 60 * 60);
    for i in 1..=n {
        let left = std::time::Duration::from_secs(50 * 60) / n * (n - i);
        ctx.limiter.freeze(Some(end - left));
        let ip = std::net::Ipv4Addr::from(0x0a40_0000 + first + i);
        let headers = axum::http::HeaderMap::new();
        let caller = SignInCaller::signing_in(ctx, Source::Lan(ip.into()), &headers);
        if login_limited(ctx, &caller).is_none() {
            if let Ok(attempt) = claim_sign_in(ctx, &caller) {
                let _ = attempt.failed(StatusCode::UNAUTHORIZED.into_response());
            }
        }
    }
}

/// `browser` signs in while a newcomer with the right password is held up.
async fn gets_in(ctx: &Arc<AppState>, browser: Browser<'_>, password: &str) {
    held_up(ctx, Browser("203.0.113.250", None), password).await;
    let (s, _) = sign_in(ctx, browser, password).await;
    assert_eq!(s, StatusCode::OK, "{}", browser.0);
}

async fn held_up(ctx: &Arc<AppState>, browser: Browser<'_>, password: &str) {
    let (s, _) = sign_in(ctx, browser, password).await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS, "{}", browser.0);
}

/// A set-up server on `dir`, its limiter's clock held still.
fn set_up_server(dir: &std::path::Path) -> Arc<AppState> {
    let ctx = server_app(dir);
    ctx.limiter.freeze(Some(std::time::Instant::now()));
    AuthService::setup(&ctx, USER, EMAIL, PASSWORD).unwrap();
    ctx
}

/// The server stopped and started again on the same folder.
async fn restarted(ctx: Arc<AppState>, dir: &std::path::Path) -> Arc<AppState> {
    close(ctx).await;
    let ctx = server_app(dir);
    ctx.limiter.freeze(Some(std::time::Instant::now()));
    ctx
}

/// H1: an hour of attempts from more addresses than the failure table
/// holds keeps out neither the address the owner signed in from nor its
/// browser at a new address; nor do attempts that fill the request-limit
/// table, after which every new address is counted in one shared window.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn strangers_on_many_addresses_do_not_keep_the_owner_out() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = set_up_server(dir.path());
    let (_, known) = signed_in_at(&ctx, HOME).await;
    signed_in_at(&ctx, OFFICE).await;
    let many = BACKOFF_NETWORK_SOURCES as u32 + 100;
    strangers_try(&ctx, 0, many);
    gets_in(&ctx, Browser(HOME, None), PASSWORD).await;
    gets_in(&ctx, Browser("203.0.113.60", Some(&known)), PASSWORD).await;

    ctx.limiter.set_capacity(100);
    strangers_try(&ctx, many, 200);
    gets_in(&ctx, Browser(OFFICE, None), PASSWORD).await;
    gets_in(&ctx, Browser("203.0.113.61", Some(&known)), PASSWORD).await;
    close(ctx).await;
}

/// The own window of a known browser is a limit too: five sign-in requests
/// a minute while the shared one is spent, as for any address (an SSH
/// port-forward, where every caller shares the tunnel's window).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_known_browser_has_its_own_minute_behind_a_tunnel() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = set_up_server(dir.path());
    let (_, known) = signed_in_at(&ctx, HOME).await;
    let forwarded = |known: Option<&str>| {
        let mut r = in_app(multipart(
            "/auth/login",
            &[("username", USER), ("password", "x")],
        ));
        r.headers_mut()
            .insert("x-forwarded-for", "203.0.113.7".parse().unwrap());
        if let Some(known) = known {
            r.headers_mut()
                .insert(header::COOKIE, known.parse().unwrap());
        }
        r
    };
    let mut answers = Vec::new();
    for known in [None, Some(known.as_str())] {
        for _ in 0..6 {
            let (s, _, _) = send_to(&ctx, forwarded(known)).await;
            answers.push(s.as_u16());
        }
    }
    let five_then_none = [401, 401, 401, 401, 401, 429];
    assert_eq!(answers, [five_then_none, five_then_none].concat());
    close(ctx).await;
}

/// H2: after a restart everything is locked until the owner signs in, and
/// strangers who spend the account's budget first keep out neither the
/// address nor the browser that signed in before it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_restart_keeps_the_owners_way_in() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = set_up_server(dir.path());
    let (_, known) = signed_in_at(&ctx, HOME).await;
    let ctx = restarted(ctx, dir.path()).await;
    strangers_try(&ctx, 0, 300);
    assert!(api_is_locked(&ctx).await);
    gets_in(&ctx, Browser("203.0.113.60", Some(&known)), PASSWORD).await;
    assert!(!api_is_locked(&ctx).await, "signed in, the keys are open");
    gets_in(&ctx, Browser(HOME, None), PASSWORD).await;
    // What was kept names neither the browser's cookie nor the address.
    let value = known.trim_start_matches("openalgo_known=");
    for (file, text) in super::evals_security::folder_text(dir.path()) {
        assert!(!text.contains(value), "{} holds the cookie", file);
    }
    let kept: Vec<String> = kept_proofs(&ctx);
    assert!(!kept.is_empty());
    for digest in kept {
        assert_eq!(digest.len(), 64, "{}", digest);
    }
    close(ctx).await;
}

fn kept_proofs(ctx: &AppState) -> Vec<String> {
    let conn = ctx.sqlite.conn().unwrap();
    let mut st = conn.prepare("SELECT digest FROM sign_in_proofs").unwrap();
    let rows = st.query_map([], |r| r.get(0)).unwrap();
    rows.collect::<rusqlite::Result<_>>().unwrap()
}

/// H2: changing the password keeps the browser that changed it known, also
/// after a restart, and nobody else: not the browsers and addresses that
/// signed in with the old password, the changing browser's own old cookie
/// and address included.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_password_change_keeps_only_the_browser_that_made_it() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = set_up_server(dir.path());
    let (session, old) = signed_in_at(&ctx, HOME).await;
    let (_, other) = signed_in_at(&ctx, OFFICE).await;
    let csrf = ctx
        .sessions
        .get(session.trim_start_matches("session="), ctx.now())
        .unwrap()
        .csrf_token;
    let change = multipart(
        "/auth/change-password",
        &[
            ("old_password", PASSWORD),
            ("new_password", NEXT_PASSWORD),
            ("confirm_password", NEXT_PASSWORD),
        ],
    );
    let r = at(&ctx, with_session(change, &session, Some(&csrf)), HOME);
    let (s, headers, v) = send_to(&ctx, r).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    let new = known_from(&headers).expect("this browser stays known");
    assert_ne!(new, old);
    let ctx = restarted(ctx, dir.path()).await;
    strangers_try(&ctx, 0, 300);
    for browser in [
        Browser("203.0.113.70", Some(&old)),
        Browser("203.0.113.71", Some(&other)),
        Browser(HOME, None),
        Browser(OFFICE, None),
    ] {
        held_up(&ctx, browser, NEXT_PASSWORD).await;
    }
    gets_in(&ctx, Browser("203.0.113.60", Some(&new)), NEXT_PASSWORD).await;
    close(ctx).await;
}

/// H2: a proof kept for an earlier login counts for nothing at the next
/// start and is deleted, though nothing deleted it when the login changed
/// (the password reset on the terminal, an older database put back).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_kept_proof_of_another_login_counts_for_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = set_up_server(dir.path());
    let (_, known) = signed_in_at(&ctx, HOME).await;
    assert_eq!(kept_proofs(&ctx).len(), 2);
    AuthService::start_fresh(&ctx, NEXT_PASSWORD, NEXT_PASSWORD).unwrap();
    assert_eq!(kept_proofs(&ctx).len(), 2, "still there, of the old login");
    let ctx = restarted(ctx, dir.path()).await;
    assert!(kept_proofs(&ctx).is_empty());
    strangers_try(&ctx, 0, 300);
    held_up(&ctx, Browser(HOME, None), NEXT_PASSWORD).await;
    held_up(&ctx, Browser("203.0.113.60", Some(&known)), NEXT_PASSWORD).await;
    close(ctx).await;
}

/// L1: strangers trying links spend the account's budget, and the owner
/// opening the link the terminal printed is not held up by them.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn wrong_setup_links_do_not_hold_up_the_real_one() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = server_app(dir.path());
    ctx.limiter.freeze(Some(std::time::Instant::now()));
    let link = setup_link::issue(dir.path(), ctx.now()).unwrap();
    strangers_try(&ctx, 0, 300);
    let (s, v) = set_up_from(&ctx, "203.0.113.250", "not-the-link").await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS, "{}", v);
    assert!(AuthService::needs_setup(&ctx).unwrap());
    let (s, v) = set_up_from(&ctx, "203.0.113.60", link.expose()).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert!(!AuthService::needs_setup(&ctx).unwrap());
    close(ctx).await;
}

/// The setup page's form with the link's `token`, from a browser at `ip`.
async fn set_up_from(ctx: &Arc<AppState>, ip: &str, token: &str) -> (StatusCode, Value) {
    let (_, h, v) = send_to(ctx, get("/auth/csrf-token")).await;
    let fields = [
        ("username", USER),
        ("email", EMAIL),
        ("password", PASSWORD),
        ("confirm_password", PASSWORD),
        ("setup_token", token),
    ];
    let r = with_session(
        form("/setup", &fields),
        &cookie_from(&h).unwrap(),
        v["csrf_token"].as_str(),
    );
    let (s, _, v) = send_to(ctx, at(ctx, r, ip)).await;
    (s, v)
}
