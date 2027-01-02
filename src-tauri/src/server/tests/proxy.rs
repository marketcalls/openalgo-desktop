//! The app behind a reverse proxy (docs/server-build.md, W5): the visitor
//! the trusted proxy names, its limits and budgets, https from the proxy,
//! and the security headers on every answer.

use super::security::{
    advance, app_port, ban, failures, from_page, from_peer, is_ban_refusal, right_login,
    start_the_wait, wrong_login, MINUTE,
};
use super::*;
use crate::server::ratelimit::{Bucket, SignInSource, BACKOFF_FREE_FAILURES};
use std::net::IpAddr;

const PROXY: &str = "127.0.0.1";
const VISITOR: &str = "203.0.113.7";
const OTHER_VISITOR: &str = "203.0.113.8";
const DEVICE: &str = "192.168.1.50";
const DOMAIN: &str = "algo.example.com";
const SITE: &str = "https://algo.example.com";
/// The instance's proxy secret, as the installers write it.
const SECRET: &str = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";

fn ip(s: &str) -> IpAddr {
    s.parse().unwrap()
}

/// `openalgo-server serve --trusted-proxy 127.0.0.1`, installed on its
/// domain (`host_server`).
fn behind_proxy(h: &H) {
    h.ctx()
        .sqlite
        .conn()
        .unwrap()
        .execute("UPDATE settings SET host_server = ?1 WHERE id = 1", [SITE])
        .unwrap();
    h.ctx().pin_listeners(
        None,
        app_port(),
        0,
        Some(crate::server::source::TrustedProxy {
            address: ip(PROXY),
            header: crate::server::source::ClientIpHeader::RealIp,
            secret: Some(crate::server::source::ProxySecret::new(SECRET).unwrap()),
        }),
    );
    h.ctx().reload_config().unwrap();
}

/// The request as nginx forwards it for `visitor` (`Host` is the domain),
/// with the proxy's secret.
fn proxied(r: Request<Body>, visitor: &str) -> Request<Body> {
    let mut r = forged(r, visitor);
    r.headers_mut().insert(
        crate::server::source::PROXY_SECRET_HEADER,
        SECRET.parse().unwrap(),
    );
    r
}

/// The same request without the proxy's secret: a program on the server
/// writing nginx's headers itself.
fn forged(r: Request<Body>, visitor: &str) -> Request<Body> {
    let mut r = from_peer(r, PROXY);
    r.headers_mut()
        .insert(header::HOST, DOMAIN.parse().unwrap());
    r.headers_mut()
        .insert("x-real-ip", visitor.parse().unwrap());
    r.headers_mut().insert(
        "x-forwarded-for",
        format!("{}, {}", "198.51.100.1", visitor).parse().unwrap(),
    );
    r
}

/// A post from the app's page on the domain, by `visitor`.
fn site_page(r: Request<Body>, visitor: &str) -> Request<Body> {
    let mut r = over_https(proxied(r, visitor));
    r.headers_mut()
        .insert(header::ORIGIN, SITE.parse().unwrap());
    r
}

fn over_https(mut r: Request<Body>) -> Request<Body> {
    r.headers_mut()
        .insert("x-forwarded-proto", "https".parse().unwrap());
    r
}

fn bad_key() -> Request<Body> {
    post_json("/api/v1/ping", json!({"apikey": "wrong"}))
}

fn key_failures_spent(h: &H, who: &str) -> bool {
    let ctx = h.ctx();
    let key = crate::server::source::Source::Lan(ip(who)).ip();
    ctx.limiter
        .is_exhausted(Bucket::ApiKeyFail, key, ctx.limiter.now())
}

/// The headers every answer carries, whatever made it: a page, a static
/// file, a 404, a 503 while locked, and the Host check's own refusal
/// (Permissions-Policy among them; HSTS is the next test's).
#[tokio::test]
async fn every_answer_carries_the_security_headers() {
    let h = H::new();
    let key = h.setup();
    // Locked again: `/api/v1` answers 503 until the trader signs in.
    h.ctx().security.lock();
    let html = |path: &str| {
        Request::builder()
            .uri(path)
            .header(header::ACCEPT, "text/html")
            .body(Body::empty())
            .unwrap()
    };
    let mut evil_host = from_peer(get("/"), PROXY);
    evil_host
        .headers_mut()
        .insert(header::HOST, "evil.example".parse().unwrap());
    let cases = [
        ("page", html("/dashboard"), None),
        ("static", get("/assets/not-there.js"), None),
        (
            "404",
            get("/api/v1/placeorder"),
            Some(StatusCode::NOT_FOUND),
        ),
        (
            "503",
            post_json("/api/v1/funds", json!({"apikey": key})),
            Some(StatusCode::SERVICE_UNAVAILABLE),
        ),
        ("400", evil_host, Some(StatusCode::BAD_REQUEST)),
    ];
    for (what, req, status) in cases {
        let (s, hd, _) = h.send(req).await;
        if let Some(want) = status {
            assert_eq!(s, want, "{}", what);
        }
        let csp = hd
            .get(header::CONTENT_SECURITY_POLICY)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default();
        assert!(csp.contains("frame-ancestors 'none'"), "{}: {}", what, csp);
        assert!(csp.contains("default-src 'self'"), "{}: {}", what, csp);
        for (name, value) in [
            ("x-content-type-options", "nosniff"),
            ("x-frame-options", "DENY"),
            ("referrer-policy", "same-origin"),
            ("cross-origin-opener-policy", "same-origin"),
            ("permissions-policy", crate::server::PERMISSIONS_POLICY),
        ] {
            assert_eq!(
                hd.get(name).and_then(|v| v.to_str().ok()),
                Some(value),
                "{} {}",
                what,
                name
            );
        }
        // Plain http: no HSTS.
        assert!(
            hd.get(header::STRICT_TRANSPORT_SECURITY).is_none(),
            "{}",
            what
        );
    }
}

/// HSTS and the Secure cookie come with https, which only the trusted
/// proxy can vouch for (`X-Forwarded-Proto`); the same header from any
/// other peer gets neither. A request naming the https public host
/// (`host_server`) is https too: TLS ended at nginx or a tunnel for it. The cookie
/// stays HttpOnly and SameSite=Lax (the broker's OAuth callback is a
/// cross-site navigation that must carry it).
#[tokio::test]
async fn https_from_the_trusted_proxy_alone_marks_cookies_secure() {
    let h = H::new();
    h.setup();
    behind_proxy(&h);
    let token = || get("/auth/csrf-token");
    let cookie = |hd: &axum::http::HeaderMap| {
        hd.get_all(header::SET_COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .find(|c| c.starts_with("session="))
            .map(str::to_string)
            .unwrap_or_default()
    };

    let (s, hd, _) = h.send(over_https(proxied(token(), VISITOR))).await;
    assert_eq!(s, StatusCode::OK);
    let c = cookie(&hd);
    assert!(c.contains("; Secure"), "{}", c);
    assert!(c.contains("HttpOnly"), "{}", c);
    assert!(c.contains("SameSite=Lax"), "{}", c);
    assert_eq!(
        hd.get(header::STRICT_TRANSPORT_SECURITY)
            .and_then(|v| v.to_str().ok()),
        Some("max-age=63072000")
    );

    // The proxy's word alone, on a request naming the server itself.
    let mut named_here = over_https(proxied(token(), VISITOR));
    named_here.headers_mut().insert(
        header::HOST,
        format!("127.0.0.1:{}", app_port()).parse().unwrap(),
    );
    let (_, hd, _) = h.send(named_here).await;
    assert!(cookie(&hd).contains("; Secure"));
    assert!(hd.get(header::STRICT_TRANSPORT_SECURITY).is_some());

    // The https public host's name is https in both builds (nginx and
    // tunnels terminate TLS for it); plain http naming the server itself
    // through the proxy is not.
    let (_, hd, _) = h.send(proxied(token(), VISITOR)).await;
    assert!(cookie(&hd).contains("; Secure"));
    let mut plain = proxied(token(), VISITOR);
    plain.headers_mut().insert(
        header::HOST,
        format!("127.0.0.1:{}", app_port()).parse().unwrap(),
    );
    let (_, hd, _) = h.send(plain).await;
    assert!(!cookie(&hd).contains("Secure"));
    assert!(hd.get(header::STRICT_TRANSPORT_SECURITY).is_none());
    for (what, req) in [
        (
            "a device claiming https",
            over_https(from_peer(token(), DEVICE)),
        ),
        (
            "this computer claiming https",
            over_https(from_peer(token(), PROXY)),
        ),
    ] {
        let (_, hd, _) = h.send(req).await;
        let c = cookie(&hd);
        assert!(!c.is_empty(), "{}", what);
        assert!(!c.contains("Secure"), "{}: {}", what, c);
        assert!(
            hd.get(header::STRICT_TRANSPORT_SECURITY).is_none(),
            "{}",
            what
        );
    }
    // Two `X-Forwarded-Proto` headers are not one answer (on a request
    // naming the server itself, so only the proxy's word could make it
    // https).
    let mut twice = over_https(proxied(token(), VISITOR));
    twice
        .headers_mut()
        .append("x-forwarded-proto", "http".parse().unwrap());
    twice.headers_mut().insert(
        header::HOST,
        format!("127.0.0.1:{}", app_port()).parse().unwrap(),
    );
    let (_, hd, _) = h.send(twice).await;
    assert!(!cookie(&hd).contains("Secure"));
}

/// Bad API keys are counted per visitor the proxy names: one visitor's
/// spent budget never refuses another's, nor this computer (the proxy's
/// own address). The client address behind the trusted proxy is the one
/// it wrote.
#[tokio::test]
async fn api_key_failures_are_counted_per_proxied_visitor() {
    let h = H::new();
    h.setup();
    h.connect_broker();
    behind_proxy(&h);
    for _ in 0..12 {
        let (s, v) = h.json(proxied(bad_key(), VISITOR)).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{}", v);
    }
    assert!(key_failures_spent(&h, VISITOR));
    assert!(!key_failures_spent(&h, OTHER_VISITOR));
    assert!(!key_failures_spent(&h, PROXY));
    let (s, v) = h.json(proxied(bad_key(), OTHER_VISITOR)).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{}", v);
    assert_eq!(v["message"], "Invalid openalgo apikey");
}

/// A forwarding header from a peer that is not the trusted proxy names
/// nobody: the failures land on the peer itself, never on the address it
/// claimed (which could be another visitor's, or this computer's).
#[tokio::test]
async fn a_forged_forwarding_header_from_another_peer_changes_nothing() {
    let h = H::new();
    h.setup();
    h.connect_broker();
    behind_proxy(&h);
    for _ in 0..12 {
        let mut r = from_peer(bad_key(), DEVICE);
        r.headers_mut()
            .insert("x-forwarded-for", VISITOR.parse().unwrap());
        r.headers_mut()
            .insert("x-real-ip", VISITOR.parse().unwrap());
        let (s, v) = h.json(r).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{}", v);
    }
    assert!(key_failures_spent(&h, DEVICE));
    assert!(!key_failures_spent(&h, VISITOR));
}

/// Sign-in failures spend the visitor's own budget: a visitor guessing
/// passwords waits, another visitor and this computer sign in at once
/// (web login eval `rate-limit-keeps-clients-apart-behind-a-proxy`).
#[tokio::test]
async fn sign_in_waits_fall_on_the_guessing_visitor_only() {
    let h = H::new();
    h.setup();
    behind_proxy(&h);
    start_the_wait(&h, |r| site_page(r, VISITOR)).await;
    assert!(failures(&h, SignInSource::Network(ip(VISITOR))) > BACKOFF_FREE_FAILURES);
    assert_eq!(failures(&h, SignInSource::Network(ip(OTHER_VISITOR))), 0);
    assert_eq!(failures(&h, SignInSource::Local), 0);
    assert_eq!(failures(&h, SignInSource::Tunnel), 0);
    advance(&h, MINUTE);
    let (s, v) = h.json(site_page(right_login(), OTHER_VISITOR)).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    let (s, v) = h.json(from_page(wrong_login())).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "{}", v);
}

/// Remote MCP off: `/mcp` is this computer's only. Behind nginx every
/// connection is loopback, so a visitor the proxy names, even one that
/// claims 127.0.0.1, finds no `/mcp`. In the server build a program on the
/// server itself (no forwarding header) comes from the proxy's address and
/// finds none either; the desktop has its own computer.
#[tokio::test]
async fn mcp_behind_the_proxy_is_not_local() {
    let h = H::new();
    h.setup();
    behind_proxy(&h);
    let call = || {
        let mut r = post_json("/mcp", json!({"jsonrpc": "2.0", "id": 1, "method": "ping"}));
        r.headers_mut()
            .insert(header::AUTHORIZATION, "Bearer not-a-token".parse().unwrap());
        r
    };
    for visitor in [VISITOR, "127.0.0.1", "::1"] {
        let (s, _, _) = h.send(proxied(call(), visitor)).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{}", visitor);
    }
    let (s, _, _) = h.send(from_peer(call(), PROXY)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

/// Security audit 2026-12-21, M2: a program on the server that connects
/// to the app from the proxy's address and writes nginx's headers itself,
/// without the proxy's secret or with a wrong one, names nobody: its
/// failed sign-ins spend the shared tunnel budget, never the visitor's it
/// claimed, and it gets no https. M1: a program on another loopback
/// address is not this computer either: no `/mcp` with Remote MCP off, no
/// sign-in without a page's `Origin`.
#[tokio::test]
async fn a_request_without_the_proxys_secret_is_not_proxied() {
    fn no_secret(r: Request<Body>) -> Request<Body> {
        forged(r, VISITOR)
    }
    fn wrong_secret(r: Request<Body>) -> Request<Body> {
        let mut r = forged(r, VISITOR);
        r.headers_mut().insert(
            crate::server::source::PROXY_SECRET_HEADER,
            SECRET.replace('f', "e").parse().unwrap(),
        );
        r
    }
    fn on_the_site(r: Request<Body>) -> Request<Body> {
        let mut r = over_https(r);
        r.headers_mut()
            .insert(header::ORIGIN, SITE.parse().unwrap());
        r
    }
    let tunnel = SignInSource::Tunnel;
    let visitor = SignInSource::Network(ip(VISITOR));
    for (what, make) in [
        ("no secret", no_secret as fn(Request<Body>) -> Request<Body>),
        ("a wrong secret", wrong_secret),
    ] {
        let h = H::new();
        h.setup();
        behind_proxy(&h);
        let (s, v) = h.json(on_the_site(make(wrong_login()))).await;
        assert_eq!(s, StatusCode::UNAUTHORIZED, "{}: {}", what, v);
        assert_eq!(failures(&h, tunnel), 1, "{}", what);
        assert_eq!(failures(&h, visitor), 0, "{}", what);
        // The proxy does not vouch for https, whatever X-Forwarded-Proto
        // says. (HSTS may still be sent: the request names the https
        // public host, W5.)
        let r = over_https(make(get("/auth/csrf-token")));
        let proxy = h.ctx().server_config().trusted_proxy;
        assert!(
            !crate::server::source::proxied_https(Some(ip(PROXY)), proxy, r.headers()),
            "{}",
            what
        );
    }
    // With the secret the same sign-in is the visitor's.
    let h = H::new();
    h.setup();
    behind_proxy(&h);
    let (s, v) = h.json(site_page(wrong_login(), VISITOR)).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "{}", v);
    assert_eq!(failures(&h, visitor), 1);
    assert_eq!(failures(&h, tunnel), 0);
    let r = site_page(get("/auth/csrf-token"), VISITOR);
    let proxy = h.ctx().server_config().trusted_proxy;
    assert!(crate::server::source::proxied_https(
        Some(ip(PROXY)),
        proxy,
        r.headers()
    ));
    // 127.0.0.2 behind the proxy is not this computer.
    let mut mcp = post_json("/mcp", json!({"jsonrpc": "2.0", "id": 1, "method": "ping"}));
    mcp.headers_mut()
        .insert(header::AUTHORIZATION, "Bearer not-a-token".parse().unwrap());
    let (s, _, _) = h.send(from_peer(mcp, "127.0.0.2")).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, v) = h.json(from_peer(wrong_login(), "127.0.0.2")).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{}", v);
    assert_eq!(failures(&h, SignInSource::Local), 0);
}

/// In the server build a visitor's loopback `Origin` is a page on the
/// visitor's own computer: a sign-in from it is refused before it spends
/// anything. The desktop keeps its own loopback page.
#[tokio::test]
async fn a_visitors_loopback_page_is_another_site_on_the_server() {
    let h = H::new();
    h.setup();
    behind_proxy(&h);
    let (s, v) = h.json(proxied(from_page(wrong_login()), VISITOR)).await;
    if crate::edition::SERVER {
        assert_eq!(s, StatusCode::FORBIDDEN, "{}", v);
        assert_eq!(failures(&h, SignInSource::Network(ip(VISITOR))), 0);
    } else {
        assert_eq!(s, StatusCode::UNAUTHORIZED, "{}", v);
    }
    // This computer's own page, by its loopback name, in both builds.
    let (s, v) = h.json(from_page(wrong_login())).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "{}", v);
}

/// What only the desktop offers is refused at the API in the server
/// build, whatever a page sends (W5, W7): the listen addresses and the
/// LAN switch, the ngrok tunnel, and the public addresses, which the
/// installer and `change-domain.sh` set. Server Settings says which build
/// it is so the page shows the addresses read-only.
#[tokio::test]
async fn the_server_build_refuses_what_only_the_desktop_offers() {
    use crate::server::routes::settings::SET_BY_THE_INSTALLER;
    use crate::services::tunnel::NOT_ON_THE_SERVER;
    let h = H::new();
    h.setup();
    let (cookie, csrf) = h.session(true);
    let send =
        |path: &str, body: Value| in_app(with_session(post_json(path, body), &cookie, Some(&csrf)));

    let (s, v) = h
        .json(with_session(get("/settings/api/server"), &cookie, None))
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["data"]["edition"], crate::edition::EDITION);
    // The server build has no tunnel route at all.
    let (s, v) = h
        .json(with_session(get("/api/tunnel"), &cookie, None))
        .await;
    if crate::edition::SERVER {
        assert_eq!(s, StatusCode::NOT_FOUND, "{}", v);
    } else {
        assert_eq!(v["data"]["available"], true, "{}", v);
    }
    if !crate::edition::SERVER {
        return;
    }

    let port = h.ctx().server_config().http_port;
    let (s, v) = h
        .json(send(
            "/settings/api/server",
            json!({"http_host": "0.0.0.0", "http_port": port, "ws_host": "0.0.0.0",
                   "ws_port": 8770, "lan_enabled": true}),
        ))
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{}", v);
    assert_eq!(v["message"], SET_BY_THE_INSTALLER);
    assert!(h.ctx().server_config().is_loopback());

    let (s, _) = h
        .json(send("/api/tunnel", json!({"enabled": "true"})))
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    // Nor does the service open one, whatever a data folder carried over.
    let refused = crate::services::tunnel::save(
        h.ctx(),
        crate::services::tunnel::TunnelChange {
            enabled: Some(true),
            ..Default::default()
        },
    )
    .await;
    assert!(
        matches!(&refused, Err(crate::error::AppError::Validation(m)) if m == NOT_ON_THE_SERVER),
        "{:?}",
        refused.err()
    );

    for (body, why) in [
        (json!({"ngrok_allow": "TRUE"}), NOT_ON_THE_SERVER),
        (
            json!({"host_server": "https://evil.example"}),
            SET_BY_THE_INSTALLER,
        ),
        (
            json!({"websocket_url": "wss://evil.example/ws"}),
            SET_BY_THE_INSTALLER,
        ),
        (json!({"host_server": ""}), SET_BY_THE_INSTALLER),
    ] {
        let (s, v) = h.json(send("/api/broker/credentials", body.clone())).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{} {}", body, v);
        assert_eq!(v["message"], why, "{}", body);
    }
    // Switching the tunnel off stays a harmless save.
    let (s, v) = h
        .json(send(
            "/api/broker/credentials",
            json!({"ngrok_allow": "FALSE"}),
        ))
        .await;
    assert_eq!(s, StatusCode::OK, "{}", v);
}

/// Web login eval `rate-limit-ignores-forged-client-headers`, through
/// nginx: a visitor that writes a new `X-Forwarded-For`,
/// `CF-Connecting-IP` and `True-Client-IP` on every guess is still the one
/// address nginx wrote in `X-Real-IP`, so it gets no more checked guesses
/// than the per-address limit, and the addresses it made up spend nothing.
#[tokio::test]
async fn forged_client_headers_behind_the_proxy_buy_no_guesses() {
    let h = H::new();
    h.setup();
    behind_proxy(&h);
    let forged = |i: u8| format!("198.51.100.{}", 10 + i);
    let mut checked = 0;
    for i in 0..12u8 {
        let mut r = site_page(wrong_login(), VISITOR);
        for name in ["x-forwarded-for", "cf-connecting-ip", "true-client-ip"] {
            r.headers_mut().insert(name, forged(i).parse().unwrap());
        }
        let (s, v) = h.json(r).await;
        match s {
            StatusCode::UNAUTHORIZED => checked += 1,
            StatusCode::TOO_MANY_REQUESTS => {}
            other => panic!("guess {}: {} {}", i, other, v),
        }
    }
    assert!((1..=5).contains(&checked), "{} guesses checked", checked);
    assert!(failures(&h, SignInSource::Network(ip(VISITOR))) > 0);
    for i in 0..12u8 {
        assert_eq!(
            failures(&h, SignInSource::Network(ip(&forged(i)))),
            0,
            "{}",
            forged(i)
        );
    }
}

/// Web login eval `host-mismatch`, and a name the server is not installed
/// on: the domain signs in through nginx; any other name (a tunnel's, an
/// IP address, a look-alike) gets the Host check's 400 before the sign-in
/// or its CSRF check runs, never a CSRF refusal, and spends nothing.
#[tokio::test]
async fn a_name_other_than_the_domain_gets_400_and_spends_nothing() {
    let h = H::new();
    h.setup();
    behind_proxy(&h);
    let (s, v) = h.json(site_page(right_login(), VISITOR)).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    for host in [
        "evals-tunnel.example.net",
        "203.0.113.50",
        "algo.example.com.evil.example",
    ] {
        let mut r = site_page(wrong_login(), OTHER_VISITOR);
        r.headers_mut().insert(header::HOST, host.parse().unwrap());
        let (s, v) = h.json(r).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{}: {}", host, v);
        assert_eq!(v["status"], "error", "{}: {}", host, v);
        assert!(
            !v["message"].as_str().unwrap_or_default().contains("CSRF"),
            "{}: {}",
            host,
            v
        );
    }
    assert_eq!(failures(&h, SignInSource::Network(ip(OTHER_VISITOR))), 0);
}

/// A connector's sign-in begun in a browser elsewhere: it comes back to
/// OpenAlgo's https address, and only with the session it began in.
#[tokio::test]
async fn a_connector_sign_in_from_elsewhere_comes_back_with_its_session() {
    const VISITOR: &str = "203.0.113.20";
    let (h, fake) = super::agent_connector_sign_in::service().await;
    behind_proxy(&h);
    let (cookie, csrf) = h.session(true);
    let form = json!({"title": "Acme", "url": fake.url("/mcp"), "auth_method": "oauth"});
    let begin = with_session(
        post_json("/agent/api/mcp/sign-ins", form),
        &cookie,
        Some(&csrf),
    );
    let (s, begun) = h.json(site_page(begin, VISITOR)).await;
    assert_eq!(s, StatusCode::OK, "{begun}");
    let page = url::Url::parse(begun["data"]["authorization_url"].as_str().unwrap()).unwrap();
    let asked = |name: &str| {
        let mut all = page.query_pairs();
        all.find(|(n, _)| n == name).unwrap().1.into_owned()
    };
    let back = format!("{}/agent/mcp/oauth/callback", SITE);
    assert_eq!(asked("redirect_uri"), back);
    let path = format!(
        "/agent/mcp/oauth/callback?code=c0de&state={}",
        asked("state")
    );
    let (other, _) = h.session(true);
    let (nobody, _) = h.session(false);
    for (cookie, status) in [
        (None, StatusCode::BAD_REQUEST),
        (Some(&other), StatusCode::BAD_REQUEST),
        (Some(&nobody), StatusCode::BAD_REQUEST),
        (Some(&cookie), StatusCode::OK),
    ] {
        let r = match cookie {
            Some(cookie) => with_session(get(&path), cookie, None),
            None => get(&path),
        };
        let (s, _, _) = h.send(over_https(proxied(r, VISITOR))).await;
        assert_eq!(s, status, "{:?}", cookie);
    }
}

/// Web `test_a_banned_visitor_stays_banned` and
/// `test_the_webhook_allowlist_holds` (openalgo#3040): through nginx, a
/// visitor who writes another address into any header leaves no ban behind
/// and passes no webhook's list of allowed addresses.
#[tokio::test]
async fn a_claimed_address_leaves_no_ban_and_passes_no_webhook_list() {
    const CLAIMED: &str = "192.0.2.10";
    let h = H::new();
    h.setup();
    behind_proxy(&h);
    let token = crate::strategy::store::generate_webhook_token();
    h.ctx()
        .sqlite
        .conn()
        .unwrap()
        .execute(
            "INSERT INTO sm_strategy (user_id, name, universe_tab, underlying,
                 underlying_exchange, webhook_token_hash, webhook_ip_allowlist,
                 created_at, updated_at)
             VALUES ('trader', 's1', 'index', 'NIFTY', 'NSE_INDEX', ?1,
                 '[\"192.0.2.10/32\"]', 'x', 'x')",
            [crate::strategy::store::hash_webhook_token(&token)],
        )
        .unwrap();
    let webhook = || post_json(&format!("/strategy/webhook/{token}"), json!({}));
    let claiming = |mut r: Request<Body>, header: &str, visitor: &str| {
        let name = axum::http::HeaderName::from_bytes(header.as_bytes()).unwrap();
        r.headers_mut().insert(name, CLAIMED.parse().unwrap());
        // nginx writes its two headers over the visitor's.
        proxied(r, visitor)
    };
    let headers = [
        "cf-connecting-ip",
        "true-client-ip",
        "x-client-ip",
        "x-real-ip",
        "x-forwarded-for",
    ];
    for header in headers {
        let (_, v) = h.json(claiming(webhook(), header, VISITOR)).await;
        assert_eq!(v["result"], "rejected_ip", "{header}: {v}");
    }
    let (_, v) = h.json(proxied(webhook(), CLAIMED)).await;
    assert_ne!(v["result"], "rejected_ip", "the listed address: {v}");

    ban(&h, VISITOR);
    for header in headers {
        let asked = claiming(get("/auth/check-setup"), header, VISITOR);
        let (s, _, b) = h.send(asked).await;
        assert!(is_ban_refusal(s, &b), "{header}: {s} {b:?}");
    }
    let (s, _, _) = h
        .send(proxied(get("/auth/check-setup"), OTHER_VISITOR))
        .await;
    assert_eq!(s, StatusCode::OK, "another visitor");
}
