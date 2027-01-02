//! The route inventory hard gate of the web's security evals (web
//! 9db96ade9, `evals/security/routes.json`): every route the app serves is
//! classified, a route nobody classified fails, and each classification is
//! held by real requests. The session routes are classified where they are
//! declared (`routes::Access`, which every route of `routes::table()` must
//! name); their public ones are the reviewed list in
//! `public_route_list_is_exactly_the_reviewed_one` and their signed-in ones
//! refuse an anonymous caller in `every_user_route_rejects_without_a_signed_in_session`.
//! This module adds the `/api/v1` router (declared apart, by `.route(`),
//! the device-token routes, and the CSRF state of every write. It runs in
//! the desktop and the server build alike.

use super::*;
use axum::response::Response;

/// How an `/api/v1` route authenticates its caller.
#[derive(Clone, Copy, PartialEq, Debug)]
enum ApiAuth {
    /// The `apikey` of the JSON body, or the query for a GET.
    Key,
    /// Telegram's webhook: its secret header once a webhook secret is set.
    /// With none set it answers 200 and acts on nothing: the bot is served
    /// by polling (`telegram_admin_service::webhook_answer`), which is why
    /// the web's `route-auth` failure for its Telegram webhook (an update
    /// acted on without a credential) does not apply.
    TelegramSecret,
    /// No credential, as on the web: the map's fixed benchmarks, timeframes
    /// and sector list, no account data.
    FixedList,
}

/// Every `/api/v1` route the desktop serves, classified. A route added to
/// `api_v1::router` without a line here fails
/// `every_api_route_is_classified`.
const API_ROUTES: &[(&str, &str, ApiAuth)] = {
    use ApiAuth::*;
    &[
        ("POST", "/api/v1/ping", Key),
        ("POST", "/api/v1/analyzer", Key),
        ("POST", "/api/v1/analyzer/toggle", Key),
        ("POST", "/api/v1/market/holidays", Key),
        ("POST", "/api/v1/market/timings", Key),
        ("POST", "/api/v1/funds", Key),
        ("POST", "/api/v1/orderbook", Key),
        ("POST", "/api/v1/tradebook", Key),
        ("POST", "/api/v1/positionbook", Key),
        ("POST", "/api/v1/holdings", Key),
        ("POST", "/api/v1/orderstatus", Key),
        ("POST", "/api/v1/openposition", Key),
        ("POST", "/api/v1/pnl/symbols", Key),
        ("POST", "/api/v1/charges", Key),
        ("POST", "/api/v1/placeorder", Key),
        ("POST", "/api/v1/placesmartorder", Key),
        ("POST", "/api/v1/modifyorder", Key),
        ("POST", "/api/v1/cancelorder", Key),
        ("POST", "/api/v1/cancelallorder", Key),
        ("POST", "/api/v1/closeposition", Key),
        ("POST", "/api/v1/basketorder", Key),
        ("POST", "/api/v1/splitorder", Key),
        ("POST", "/api/v1/optionsorder", Key),
        ("POST", "/api/v1/optionsmultiorder", Key),
        ("POST", "/api/v1/placegttorder", Key),
        ("POST", "/api/v1/modifygttorder", Key),
        ("POST", "/api/v1/cancelgttorder", Key),
        ("POST", "/api/v1/gttorderbook", Key),
        ("POST", "/api/v1/quotes", Key),
        ("POST", "/api/v1/multiquotes", Key),
        ("POST", "/api/v1/depth", Key),
        ("POST", "/api/v1/history", Key),
        ("POST", "/api/v1/intervals", Key),
        ("GET", "/api/v1/ticker/{symbol}", Key),
        ("POST", "/api/v1/symbol", Key),
        ("POST", "/api/v1/search", Key),
        ("POST", "/api/v1/expiry", Key),
        ("GET", "/api/v1/instruments", Key),
        ("POST", "/api/v1/margin", Key),
        ("POST", "/api/v1/optionsymbol", Key),
        ("POST", "/api/v1/optionchain", Key),
        ("POST", "/api/v1/syntheticfuture", Key),
        ("POST", "/api/v1/optiongreeks", Key),
        ("POST", "/api/v1/multioptiongreeks", Key),
        ("GET", "/api/v1/chart", Key),
        ("POST", "/api/v1/chart", Key),
        ("POST", "/api/v1/strategy/list", Key),
        ("POST", "/api/v1/strategy/status", Key),
        ("POST", "/api/v1/strategy/start", Key),
        ("POST", "/api/v1/strategy/stop", Key),
        ("POST", "/api/v1/strategy/close_all", Key),
        ("POST", "/api/v1/strategy/close_leg", Key),
        ("POST", "/api/v1/strategy/runs", Key),
        ("POST", "/api/v1/strategy/orders", Key),
        ("POST", "/api/v1/strategy/events", Key),
        ("POST", "/api/v1/sectorrotation", Key),
        ("POST", "/api/v1/sectorrotation/", Key),
        ("GET", "/api/v1/sectorrotation/options", FixedList),
        ("POST", "/api/v1/telegram/notify", Key),
        ("GET", "/api/v1/telegram/config", Key),
        ("POST", "/api/v1/telegram/config", Key),
        ("POST", "/api/v1/telegram/start", Key),
        ("POST", "/api/v1/telegram/stop", Key),
        ("GET", "/api/v1/telegram/users", Key),
        ("POST", "/api/v1/telegram/broadcast", Key),
        ("GET", "/api/v1/telegram/stats", Key),
        ("GET", "/api/v1/telegram/preferences", Key),
        ("POST", "/api/v1/telegram/preferences", Key),
        ("POST", "/api/v1/telegram/webhook", TelegramSecret),
        ("POST", "/api/v1/whatsapp/notify", Key),
        ("POST", "/api/v1/slack/notify", Key),
        ("POST", "/api/v1/discord/notify", Key),
    ]
};

/// The `(method, path)` of every `.route(` in `api_v1/mod.rs` (the router
/// and the sub-routers it merges), read from its source as written, so a
/// route cannot be served without being seen. The router merges only
/// routers of that file.
fn served_api_routes() -> Vec<(String, String)> {
    let src = include_str!("../api_v1/mod.rs");
    assert_eq!(
        src.matches(".merge(").count(),
        src.matches(".merge(messaging())").count(),
        "api_v1::router merges a router this test does not read"
    );
    assert!(!src.contains(".nest("), "api_v1::router nests a router");
    let flat: String = src
        .lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join(" ");
    let mut out = Vec::new();
    for part in flat.split(".route(").skip(1) {
        let path = part.split('"').nth(1).expect("a quoted path").to_string();
        let after = &part[part.find(',').expect("a method router") + 1..];
        let methods = methods_of(after);
        assert!(!methods.is_empty(), "no method read for {}", path);
        out.extend(methods.into_iter().map(|m| (m, path.clone())));
    }
    out
}

/// The methods of a method router as written (`get(a).post(b)`): every
/// call that is not inside another's parentheses, up to the one that
/// closes `.route(`.
fn methods_of(router: &str) -> Vec<String> {
    let (mut depth, mut word, mut out) = (0, String::new(), Vec::new());
    for c in router.chars() {
        match c {
            '(' => {
                if depth == 0 {
                    out.push(std::mem::take(&mut word).to_uppercase());
                }
                depth += 1;
            }
            ')' if depth == 0 => break,
            ')' => depth -= 1,
            c if depth == 0 && (c.is_alphanumeric() || c == '_') => word.push(c),
            _ => word.clear(),
        }
    }
    out
}

/// A route's second method is read as its first is: a chained one was
/// missed, so three writes were served unclassified (pre-release review
/// 2026-12-22, L4).
#[test]
fn chained_methods_are_read() {
    assert_eq!(methods_of(" post(orders::place),"), ["POST"]);
    assert_eq!(
        methods_of(" get(chart::read).post(chart::write), ) .route("),
        ["GET", "POST"]
    );
    assert_eq!(
        methods_of("axum::routing::get(f(x)).put(g))"),
        ["GET", "PUT"]
    );
}

#[test]
fn every_api_route_is_classified() {
    let served = served_api_routes();
    assert!(served.len() >= 60, "read {} routes", served.len());
    let classified: Vec<(String, String)> = API_ROUTES
        .iter()
        .map(|(m, p, _)| (m.to_string(), p.to_string()))
        .collect();
    let unclassified: Vec<_> = served.iter().filter(|r| !classified.contains(r)).collect();
    let not_served: Vec<_> = classified.iter().filter(|r| !served.contains(r)).collect();
    assert!(
        unclassified.is_empty(),
        "classify these /api/v1 routes in API_ROUTES: {:?}",
        unclassified
    );
    assert!(
        not_served.is_empty(),
        "API_ROUTES lists routes no longer served: {:?}",
        not_served
    );
}

/// A request body the web answered 200 for, per `(method, path)`, from the
/// recorded fixtures (`tests/fixtures/web/rest`): what a real client sends,
/// so the key is the only thing wrong with it.
fn web_bodies() -> std::collections::HashMap<(String, String), Value> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures/web/rest");
    let mut out = std::collections::HashMap::new();
    let mut dirs = vec![root];
    while let Some(d) = dirs.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                dirs.push(p);
                continue;
            }
            let Ok(v) = serde_json::from_str::<Value>(&std::fs::read_to_string(&p).unwrap()) else {
                continue;
            };
            let r = &v["request"];
            if v["response"]["status_code"] != 200 || !r["body"].is_object() {
                continue;
            }
            let (Some(m), Some(path)) = (r["method"].as_str(), r["path"].as_str()) else {
                continue;
            };
            out.entry((m.to_string(), path.to_string()))
                .or_insert_with(|| r["body"].clone());
        }
    }
    out
}

/// Whether `bodies` holds a recorded request the web answered 200 for, so
/// a wrong key must be the only refusal: the web's own 403. Other routes
/// may refuse first on their own grounds (a missing field, analyzer mode
/// only) with the web's 400, or with the web's 401 where its handler
/// answers a key refusal so (Telegram and the alert channels: "Invalid or
/// missing API key"; option Greeks).
fn body_is_complete(
    method: &str,
    path: &str,
    bodies: &std::collections::HashMap<(String, String), Value>,
) -> bool {
    !WEB_REFUSES_FIRST.contains(&path)
        && bodies.contains_key(&(method.to_string(), path.to_string()))
}

/// Routes whose recorded 200 body still meets a refusal before the key or
/// another answer for it, as on the web: `pnl/symbols` serves analyzer
/// mode only, and the Greeks answer a wrong key with 401.
const WEB_REFUSES_FIRST: &[&str] = &[
    "/api/v1/pnl/symbols",
    "/api/v1/optiongreeks",
    "/api/v1/multioptiongreeks",
];

/// A body for routes no fixture recorded: the fields each one asks for.
fn inline_body(path: &str) -> Value {
    match path {
        "/api/v1/charges" => json!({"exchange": "NSE", "symbol": "SBIN", "action": "BUY",
            "quantity": 1, "price": 800, "product": "MIS"}),
        p if p.starts_with("/api/v1/strategy/") => json!({"strategy_id": 1}),
        p if p.starts_with("/api/v1/sectorrotation") => json!({"exchange": "NSE"}),
        "/api/v1/telegram/notify" | "/api/v1/telegram/broadcast" => json!({"message": "x"}),
        "/api/v1/whatsapp/notify" | "/api/v1/slack/notify" | "/api/v1/discord/notify" => {
            json!({"message": "x"})
        }
        _ => json!({}),
    }
}

fn api_request(method: &str, path: &str, body: &Value, key: Option<&str>) -> Request<Body> {
    let path = path.replace("{symbol}", "NSE:SBIN");
    if method == "GET" {
        let uri = match key {
            Some(k) => format!("{}?apikey={}", path, k),
            None => path,
        };
        return get(&uri);
    }
    let mut body = body.clone();
    match key {
        Some(k) => body["apikey"] = json!(k),
        None => {
            body.as_object_mut().map(|o| o.remove("apikey"));
        }
    }
    post_json(&path, body)
}

/// Web `route-accepts-without-credential` for `/api/v1`: on every route
/// that takes a key, a request that is right in every way but the key is
/// refused with the web's 403 "Invalid openalgo apikey", and one without
/// any key never succeeds, signed in to a broker or not.
#[tokio::test]
async fn every_api_route_refuses_a_wrong_or_missing_key() {
    let h = H::new();
    let _key = h.setup();
    h.connect_broker();
    let bodies = web_bodies();
    let wrong = "0123456789abcdef".repeat(4);
    let invalid = json!({"status": "error", "message": "Invalid openalgo apikey"});
    let mut failures = Vec::new();
    for (method, path, auth) in API_ROUTES {
        if *auth != ApiAuth::Key {
            continue;
        }
        let body = bodies
            .get(&(method.to_string(), path.to_string()))
            .cloned()
            .unwrap_or_else(|| inline_body(path));
        let (s, v) = h.json(api_request(method, path, &body, Some(&wrong))).await;
        let refused = (s == StatusCode::FORBIDDEN && v == invalid)
            || (!body_is_complete(method, path, &bodies) && matches!(s.as_u16(), 400 | 401 | 403));
        if !refused {
            failures.push(format!("{} {} wrong key: {} {}", method, path, s, v));
        }
        let (s, v) = h.json(api_request(method, path, &body, None)).await;
        if s.is_success() || s.is_server_error() {
            failures.push(format!("{} {} no key: {} {}", method, path, s, v));
        }
    }
    assert!(failures.is_empty(), "{:#?}", failures);
}

/// The routes without a credential answer what their class says: the
/// Telegram webhook acknowledges an update and acts on none (the bot
/// polls), the sector map's options are its fixed lists.
#[tokio::test]
async fn the_api_routes_without_a_key_hold_nothing_of_the_account() {
    let h = H::new();
    h.setup();
    let (s, _, b) = h
        .send(post_json(
            "/api/v1/telegram/webhook",
            json!({"update_id": 1}),
        ))
        .await;
    assert_eq!((s, b.as_slice()), (StatusCode::OK, &b""[..]));
    let (s, v) = h.json(get("/api/v1/sectorrotation/options")).await;
    assert_eq!(s, StatusCode::OK);
    assert!(v["data"]["benchmarks"].is_array(), "{}", v);
}

/// Routes a device token opens (`Access::DeviceOnly`, `SessionOrDevice`):
/// an anonymous caller, a signed-out browser and a made-up bearer token
/// are all refused.
#[tokio::test]
async fn every_device_route_refuses_without_a_credential() {
    let h = H::new();
    h.setup();
    let (anon, anon_csrf) = h.session(false);
    let mut checked = 0;
    for spec in routes::table() {
        if !matches!(
            spec.access,
            Access::DeviceOnly(_) | Access::SessionOrDevice(_)
        ) {
            continue;
        }
        let path = any_value(spec.path);
        let build = || {
            Request::builder()
                .method(spec.method.clone())
                .uri(&path)
                .header(header::ACCEPT, "application/json")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from("{}"))
                .unwrap()
        };
        let mut bearer = build();
        bearer.headers_mut().insert(
            header::AUTHORIZATION,
            "Bearer made-up-token".parse().unwrap(),
        );
        for (who, r) in [
            ("nobody", build()),
            ("signed out", with_session(build(), &anon, Some(&anon_csrf))),
            ("made-up token", bearer),
        ] {
            let (s, _, _) = h.send(r).await;
            assert!(
                s == StatusCode::UNAUTHORIZED || s == StatusCode::FORBIDDEN,
                "{} {} {}: {}",
                spec.method,
                path,
                who,
                s
            );
        }
        checked += 1;
    }
    assert!(checked >= 4, "only {} device routes", checked);
}

/// Any value for each path variable.
fn any_value(path: &str) -> String {
    let concrete = concrete(path);
    let mut out = String::new();
    let mut rest = concrete.as_str();
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let close = rest[open..].find('}').map_or(rest.len(), |c| open + c + 1);
        out.push_str("x1");
        rest = &rest[close..];
    }
    out.push_str(rest);
    out
}

async fn parts(r: Response) -> (StatusCode, Vec<u8>) {
    let s = r.status();
    let b = r.into_body().collect().await.unwrap().to_bytes().to_vec();
    (s, b)
}

/// Writes that do not take the browser session's CSRF token, each with the
/// credential it takes instead (web route-csrf: the inventory's CSRF state
/// per route). Everything else that changes state needs the token.
const CSRF_EXEMPT: &[&str] = &[
    // The sign-in form (web `auth.login` is exempt too); refused cross-site
    // before it counts (`middleware::sign_in_from`).
    "POST /auth/login",
    // The URL token is the credential.
    "POST /strategy/webhook/{token}",
    // MCP: bearer token.
    "POST /mcp",
    // The run's secret, handed to its runner page only.
    "POST /openscript/runner/host/{run}/intents",
    "POST /openscript/runner/host/{run}/log",
    "POST /openscript/runner/host/{run}/ended",
    // A short script job's secret, handed to its page only.
    "POST /openscript/job/host/{job}/here",
    "POST /openscript/job/host/{job}/result",
    // The URL id, an automation's token, and Flow's token plus secret.
    "POST /chartink/webhook/{webhook_id}",
    "POST /agent/webhook/{token}",
    "POST /flow/webhook/{token}",
    "POST /flow/webhook/{token}/{symbol}",
    // Device sign-in's machine endpoints: the device code or refresh token.
    "POST /oauth/device/code",
    "POST /oauth/device/token",
    "POST /oauth/device/revoke",
];

/// Web `route-csrf`: every write of a session route is refused with a
/// signed-in cookie and a wrong CSRF token, before its handler, except
/// the reviewed list above.
#[tokio::test]
async fn every_session_write_needs_the_csrf_token() {
    let h = H::new();
    h.setup();
    let refusals = [
        parts(crate::server::form::csrf_rejected()).await,
        parts(crate::server::routes::chart_sync::csrf_refused()).await,
    ];
    let mut exempt = Vec::new();
    for spec in routes::table() {
        if !matches!(
            spec.method,
            Method::POST | Method::PUT | Method::PATCH | Method::DELETE
        ) {
            continue;
        }
        // A fresh signed-in browser each time: a route that did run must
        // not sign the next one out.
        let (cookie, _) = h.session(true);
        let r = Request::builder()
            .method(spec.method.clone())
            .uri(any_value(spec.path))
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::ACCEPT, "application/json")
            .body(Body::from("{}"))
            .unwrap();
        let (s, _, b) = h.send(with_session(r, &cookie, Some("wrong-token"))).await;
        if !refusals.contains(&(s, b)) {
            exempt.push(format!("{} {}", spec.method, spec.path));
        }
    }
    take_sign_in_upload(&mut exempt);
    assert_eq!(exempt, CSRF_EXEMPT);
}

/// `POST /{broker}/callback` takes no CSRF token only for the brokers
/// that post their sign-in back (XTS post-backs, state-verified in the
/// handler); for every other broker it needs the token like any write.
#[tokio::test]
async fn a_broker_callback_post_skips_csrf_only_for_posting_brokers() {
    let h = H::new();
    h.setup();
    let refused = parts(crate::server::form::csrf_rejected()).await;
    for broker in ["zerodha", "compositedge", "rmoney", "dhan", "fyers"] {
        let (cookie, _) = h.session(true);
        let r = with_session(
            form(&format!("/{}/callback", broker), &[("state", "x")]),
            &cookie,
            Some("wrong-token"),
        );
        let (s, _, b) = h.send(r).await;
        assert_eq!(
            (s, b) == refused,
            !crate::brokers::catalog::posts_callback(broker),
            "{}",
            broker
        );
    }
}

/// Web `injection-sql-metacharacters-no-server-error` and the traversal
/// sweep: every GET session route, signed in, answers SQL metacharacters
/// in its query and traversal forms in its path variables without a 500
/// (the web's search strike filter and log page answered one), and no
/// answer carries a file from outside the app.
#[tokio::test]
async fn query_and_path_metacharacters_never_cause_a_server_error() {
    let h = H::new();
    h.setup();
    h.connect_broker();
    let (cookie, _) = h.session(true);
    const QUERY: &str =
        "?page=1%27%3B--&limit=%27%20OR%201%3D1--&strike_min=%27%22&strike_max=1e999\
        &q=%25%27%20UNION%20SELECT%201--&symbol=%27%3B&exchange=NSE%27--&date=%27&days=-1%27";
    const TRAVERSALS: &[&str] = &[
        "..%2F..%2F..%2Fetc%2Fpasswd",
        "%2e%2e%5c%2e%2e%5cwin.ini",
        "..;",
        "%00",
    ];
    let mut failures = Vec::new();
    for spec in routes::table() {
        if spec.method != Method::GET || !matches!(spec.access, Access::User | Access::UserJson) {
            continue;
        }
        let mut uris = vec![format!("{}{}", any_value(spec.path), QUERY)];
        if spec.path.contains('{') {
            for t in TRAVERSALS {
                uris.push(spec.path.split('{').next().unwrap_or_default().to_string() + t);
            }
        }
        for uri in uris {
            let mut r = with_session(get(&uri), &cookie, None);
            r.headers_mut()
                .insert(header::ACCEPT, "application/json".parse().unwrap());
            let (s, _, b) = h.send(r).await;
            if s == StatusCode::INTERNAL_SERVER_ERROR
                || String::from_utf8_lossy(&b).contains("root:x:0:0")
            {
                failures.push(format!("{} -> {}", uri, s));
            }
        }
    }
    assert!(failures.is_empty(), "{:#?}", failures);
}
