//! The web's security evals (web 9db96ade9) beyond the route inventory
//! (`route_inventory`): planted secrets, the sign-in limits of every route
//! that checks a password or a code, the headers of the live-update
//! socket's answers, and the source ratchets (SQL built from strings, the
//! cache inventory).

use super::security::{serve, Served};
use super::*;
use crate::server::ratelimit::Bucket;

/// A value no code makes, planted where a secret goes.
fn canary(kind: &str) -> String {
    format!("canary{}{}", kind, "7f3a9c1e5b2d")
}

/// Every byte of every file under `dir` (databases, their WAL files, any
/// log), as text for searching.
pub(super) fn folder_text(dir: &std::path::Path) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut dirs = vec![dir.to_path_buf()];
    while let Some(d) = dirs.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                dirs.push(p);
            } else if let Ok(bytes) = std::fs::read(&p) {
                out.push((
                    p.display().to_string(),
                    String::from_utf8_lossy(&bytes).into_owned(),
                ));
            }
        }
    }
    out
}

/// Web `secrets-canaries-stay-out-of-logs-rows-and-responses`: a broker
/// secret, a broker access token, a wrong password and a wrong API key,
/// planted and then used by sign-ins, API calls and the pages that show
/// broker keys and the logs, never appear in an answer or in any file of
/// the data folder (rows, logs, WAL) in readable form.
#[tokio::test]
async fn planted_secrets_stay_out_of_files_rows_and_answers() {
    let h = H::new();
    let key = h.setup();
    let (secret, token, password, api_key) = (
        canary("secret"),
        canary("token"),
        canary("password"),
        canary("apikey"),
    );
    {
        let conn = h.ctx().sqlite.conn().unwrap();
        crate::db::sqlite::credentials::save(
            &conn,
            &h.ctx().security,
            "zerodha",
            crate::db::sqlite::credentials::CredentialUpdate {
                api_key: Some("kiteapikey".into()),
                api_secret: Some(secret.as_str().into()),
                ..Default::default()
            },
        )
        .unwrap();
    }
    BrokerAuthService::persist(
        h.ctx(),
        &BrokerSession {
            broker_id: "zerodha".into(),
            auth_token: token.as_str().into(),
            feed_token: None,
            user_id: "AB1234".into(),
            user_name: None,
            authenticated_at: h.ctx().now(),
        },
    )
    .unwrap();
    let mut answers = Vec::new();
    let login = |p: &str| multipart("/auth/login", &[("username", USER), ("password", p)]);
    answers.push(h.send(login(&password)).await.2);
    let (_, headers, b) = h.send(login(PASSWORD)).await;
    answers.push(b);
    let cookie = cookie_from(&headers).unwrap();
    for k in [api_key.as_str(), key.as_str()] {
        answers.push(
            h.send(post_json("/api/v1/funds", json!({"apikey": k})))
                .await
                .2,
        );
    }
    for path in [
        "/api/broker/credentials",
        "/auth/session-status",
        "/logs",
        "/traffic/api/logs",
        "/security/api/data",
    ] {
        let mut r = with_session(get(path), &cookie, None);
        r.headers_mut()
            .insert(header::ACCEPT, "application/json".parse().unwrap());
        answers.push(h.send(r).await.2);
    }
    h.ctx().monitor.drain_now(h.ctx());
    for c in [&secret, &token, &password, &api_key] {
        for (i, a) in answers.iter().enumerate() {
            assert!(
                !String::from_utf8_lossy(a).contains(c.as_str()),
                "answer {} carries {}",
                i,
                c
            );
        }
        for (file, text) in folder_text(h.t.dir.path()) {
            assert!(!text.contains(c.as_str()), "{} holds {}", file, c);
        }
    }
}

/// Builds one request of a case.
type MakeRequest<'a> = Box<dyn Fn() -> Request<Body> + 'a>;

/// Web route-limit for the routes that check the account's password or
/// authenticator code: each answers the sign-in limit's 429 once the
/// address has used its five tries of the minute (the web leaves
/// `change_password`, `change_password_api` and `two_factor_configure`
/// unlimited). Device approval's password check has its own five a minute
/// (`devices::session_api::confirm_password`).
#[tokio::test]
async fn every_route_that_checks_a_password_or_code_is_limited() {
    let code = json!({"totp_code": "123456"});
    let change = [
        ("old_password", "Wrong-Guess-0!"),
        ("new_password", "Next-Pass-4$"),
        ("confirm_password", "Next-Pass-4$"),
    ];
    let cases: Vec<(&str, MakeRequest<'_>)> = vec![
        (
            "/auth/login",
            Box::new(|| multipart("/auth/login", &[("username", USER), ("password", "x")])),
        ),
        (
            "/auth/login/totp",
            Box::new(|| post_json("/auth/login/totp", code.clone())),
        ),
        (
            "/auth/change-password",
            Box::new(move || multipart("/auth/change-password", &change)),
        ),
        (
            "/auth/change",
            Box::new(|| {
                post_json(
                    "/auth/change",
                    json!({"old_password": "Wrong-Guess-0!", "new_password": "Next-Pass-4$"}),
                )
            }),
        ),
        (
            "/auth/2fa/configure",
            Box::new(|| {
                post_json(
                    "/auth/2fa/configure",
                    json!({"totp_code": "123456", "totp_enabled": true}),
                )
            }),
        ),
        (
            "/auth/2fa/enroll",
            Box::new(|| post_json("/auth/2fa/enroll", json!({"password": "x"}))),
        ),
        (
            "/auth/2fa/enroll/confirm",
            Box::new(|| post_json("/auth/2fa/enroll/confirm", code.clone())),
        ),
        (
            "/auth/2fa/off",
            Box::new(|| {
                post_json(
                    "/auth/2fa/off",
                    json!({"password": "x", "totp_code": "123456"}),
                )
            }),
        ),
    ];
    for (path, request) in cases {
        let h = H::new();
        h.setup();
        // Profile's two-factor routes are served under the server's rules.
        if matches!(
            path,
            "/auth/2fa/enroll" | "/auth/2fa/enroll/confirm" | "/auth/2fa/off"
        ) {
            h.ctx().account_rules.use_server_rules();
        }
        let (cookie, csrf) = h.session(true);
        let here: std::net::IpAddr = "127.0.0.1".parse().unwrap();
        let now = h.ctx().limiter.now();
        for _ in 0..5 {
            h.ctx()
                .limiter
                .check(Bucket::LoginMinute, here, now)
                .unwrap();
        }
        let (s, v) = h.json(with_session(request(), &cookie, Some(&csrf))).await;
        assert_eq!(s, StatusCode::TOO_MANY_REQUESTS, "{}: {}", path, v);
        assert_eq!(
            v["message"], "Too many login attempts. Please wait a minute and try again.",
            "{}",
            path
        );
    }
}

/// The security headers every answer carries, on the live-update socket's
/// answers too: its long-polling handshake and its WebSocket upgrade (web
/// security hygiene, security headers on socket answers).
#[tokio::test]
async fn the_live_update_socket_answers_carry_the_security_headers() {
    let h = H::new();
    h.setup();
    let (cookie, _) = h.session(true);
    // The values every answer of the app carries (`server::router`); the
    // referrer policy's value is the header layer's own business.
    let want = [
        ("x-content-type-options", Some("nosniff")),
        ("x-frame-options", Some("DENY")),
        ("referrer-policy", None),
    ];
    let holds = |headers: &axum::http::HeaderMap, name: &str, value: Option<&str>| {
        let got = headers.get(name).map(|v| v.to_str().unwrap().to_string());
        match value {
            Some(v) => got.as_deref() == Some(v),
            None => got.is_some(),
        }
    };
    let (s, headers, _) = h
        .send(with_session(
            get("/socket.io/?EIO=4&transport=polling"),
            &cookie,
            None,
        ))
        .await;
    assert_eq!(s, StatusCode::OK);
    for (name, value) in want {
        assert!(holds(&headers, name, value), "polling {}", name);
    }
    let served: Served = serve(&h).await;
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    let mut req = format!(
        "ws://127.0.0.1:{}/socket.io/?EIO=4&transport=websocket",
        served.addr.port()
    )
    .into_client_request()
    .unwrap();
    req.headers_mut()
        .insert(header::COOKIE, cookie.parse().unwrap());
    let (_ws, resp) = tokio_tungstenite::connect_async(req).await.unwrap();
    for (name, value) in want {
        assert!(holds(resp.headers(), name, value), "upgrade {}", name);
    }
}

/// Web `secrets-key-bearing-responses-no-store` (openalgo#1850): every
/// answer that carries the API key, a feed or MCP token, or a Flow
/// webhook's token or secret tells the browser to keep no copy.
#[tokio::test]
async fn key_bearing_answers_are_not_kept_by_the_browser() {
    let h = H::new();
    h.setup();
    let (cookie, csrf) = h.session(true);
    let call = |r: Request<Body>| {
        let mut r = with_session(r, &cookie, Some(&csrf));
        r.headers_mut()
            .insert(header::ACCEPT, "application/json".parse().unwrap());
        r
    };
    let (s, _, b) = h
        .send(call(post_json(
            "/flow/api/workflows",
            json!({"name": "canary"}),
        )))
        .await;
    assert_eq!(s, StatusCode::CREATED);
    let id = serde_json::from_slice::<Value>(&b).unwrap()["id"]
        .as_i64()
        .unwrap();
    let flow = |tail: &str| format!("/flow/api/workflows/{}{}", id, tail);
    let requests = vec![
        call(get("/apikey")),
        call(post_json("/apikey", json!({}))),
        call(get("/api/websocket/apikey")),
        call(get("/playground/api-key")),
        call(get("/auth/session-status")),
        call(post_json(
            "/api/mcp/tokens",
            json!({"name": "canary", "scope": "read"}),
        )),
        call(get(&flow(""))),
        call(get(&flow("/webhook"))),
        call(post_json(&flow("/webhook/enable"), json!({}))),
        call(post_json(&flow("/webhook/regenerate"), json!({}))),
        call(post_json(&flow("/webhook/regenerate-secret"), json!({}))),
    ];
    for r in requests {
        let what = format!("{} {}", r.method(), r.uri());
        let (s, headers, _) = h.send(r).await;
        assert!(s.is_success(), "{}: {}", what, s);
        let cache = headers
            .get(header::CACHE_CONTROL)
            .map(|v| v.to_str().unwrap().to_string())
            .unwrap_or_default();
        assert!(cache.starts_with("no-store"), "{}: {:?}", what, cache);
    }
}

/// The production Rust sources: (path under `src`, text), with inline test
/// modules and test files left out.
fn production_sources() -> Vec<(String, String)> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut out = Vec::new();
    let mut dirs = vec![root.clone()];
    while let Some(d) = dirs.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            let p = e.path();
            let name = p.file_name().unwrap().to_string_lossy().to_string();
            if p.is_dir() {
                if name != "tests" && !name.ends_with("_tests") {
                    dirs.push(p);
                }
                continue;
            }
            if !name.ends_with(".rs") || name == "tests.rs" || name.ends_with("_tests.rs") {
                continue;
            }
            let text = std::fs::read_to_string(&p).unwrap().replace("\r\n", "\n");
            let text = match text.find("#[cfg(test)]\nmod tests {") {
                Some(i) => text[..i].to_string(),
                None => text,
            };
            let rel = p
                .strip_prefix(&root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            out.push((rel, text));
        }
    }
    out
}

/// The SQL text of every `format!` whose literal reads as SQL.
fn sql_formats(text: &str) -> Vec<String> {
    const WORDS: &[&str] = &[
        "SELECT ",
        "INSERT ",
        "UPDATE ",
        "DELETE ",
        "CREATE ",
        "ALTER ",
        "DROP ",
        "PRAGMA ",
        "WHERE ",
        "ORDER BY",
        "GROUP BY",
        "DESCRIBE ",
    ];
    let mut out = Vec::new();
    for part in text.split("format!(").skip(1) {
        let rest = part.trim_start();
        let Some(body) = rest.strip_prefix('"') else {
            continue;
        };
        // The literal up to its closing quote (escaped quotes skipped).
        let mut lit = String::new();
        let mut chars = body.chars();
        while let Some(c) = chars.next() {
            match c {
                '\\' => {
                    if let Some(n) = chars.next() {
                        lit.push(c);
                        lit.push(n);
                    }
                }
                '"' => break,
                _ => lit.push(c),
            }
        }
        if WORDS.iter().any(|w| lit.contains(w)) {
            out.push(lit);
        }
    }
    out
}

/// Files that build SQL text with `format!`, and how many times, each with
/// what it puts in: the web's `injection_allowed.json` for Rust. Values
/// always go in as parameters; what is formatted in is a column list, a
/// clause or a table, column or index name the code itself chose. The
/// count may only fall: a new place fails until it is reviewed here.
const SQL_FORMATS: &[(&str, usize, &str)] = &[
    ("agent/chat_apps/store.rs", 4, "constant column list"),
    ("agent/conversations/store.rs", 5, "constant column lists"),
    ("agent/follow_ups/store.rs", 2, "constant column list"),
    ("agent/long_chats/store.rs", 2, "a constant list of a chat's runs"),
    ("agent/mcp/store.rs", 2, "constant column list"),
    ("agent/models/secrets.rs", 1, "a list of ? placeholders"),
    ("agent/models/store/mod.rs", 3, "constant column list and a fixed clause"),
    ("agent/tools/mcp/paging.rs", 2, "an example in words for the model, not run here"),
    ("agent/tools/mcp/query.rs", 6, "a table in memory: plain or made column names, ? placeholders; four are words for the model"),
    ("chartink/store.rs", 7, "constant column lists; migration table and column names"),
    ("db/duckdb/migrations.rs", 6, "migration table, column and sequence names"),
    ("db/sqlite/action_center.rs", 3, "constant column list; a column from a fixed list"),
    ("db/sqlite/market_calendar.rs", 1, "migration table and column names"),
    ("db/sqlite/master_swap.rs", 7, "the master's table and index names"),
    ("db/sqlite/migrations.rs", 2, "migration table and column names"),
    ("db/sqlite/monitor/health.rs", 2, "constant column list"),
    ("db/sqlite/monitor/latency.rs", 2, "constant column list; a filter of ? placeholders"),
    ("db/sqlite/monitor/latency_figures.rs", 3, "constant sums; a filter of ? placeholders"),
    ("db/sqlite/monitor/mod.rs", 6, "log table and column names from the retention table"),
    ("db/sqlite/monitor/order_logs.rs", 2, "a fixed filter of ? placeholders"),
    ("db/sqlite/monitor/trackers.rs", 1, "tracker table and column names"),
    ("db/sqlite/oauth_state.rs", 1, "a WHERE clause the code picks"),
    ("db/sqlite/strategy_portfolio.rs", 2, "constant column list"),
    ("db/sqlite/symbol.rs", 3, "the master's column list and column expressions"),
    ("db/sqlite/symbol_renames.rs", 3, "the tables a rename updates"),
    ("db/sqlite/symbol_renames/ordinal_date.rs", 1, "the tables with saved symbols and their date columns"),
    ("db/sqlite/user.rs", 2, "constant column list"),
    ("db/sqlite/webui.rs", 1, "migration table and column names"),
    ("device_auth/store/grants.rs", 3, "constant column list"),
    ("device_auth/store/mod.rs", 7, "constant subqueries"),
    ("device_auth/store/refresh_tokens.rs", 3, "constant column list"),
    ("device_auth/store/requests.rs", 3, "constant column list"),
    ("device_auth/store/signing_keys.rs", 2, "constant column list"),
    ("flow/store/workflows.rs", 2, "constant column list"),
    ("historify/db/jobs.rs", 6, "constant select and clauses; ? placeholders"),
    ("historify/db/mod.rs", 7, "aggregate columns and the bucket expression for an interval"),
    ("historify/db/schedules.rs", 7, "constant select; a counter column from a fixed pair"),
    ("historify/export.rs", 4, "a filter of ? placeholders; the file path as a quoted string (sql_str); constant sample rows"),
    ("historify/import.rs", 4, "quoted identifiers and the file path as a quoted string (sql_str)"),
    ("messaging/telegram/db.rs", 4, "constant column list; preference columns from a fixed list"),
    ("messaging/whatsapp/db.rs", 5, "constant column list; setting columns from a fixed match"),
    ("sandbox/books.rs", 1, "constant column list"),
    ("sandbox/charge_manager/report.rs", 1, "constant column list"),
    ("sandbox/db.rs", 2, "migration table and column names"),
    ("sandbox/gtt.rs", 2, "a constant base query"),
    ("sandbox/holdings.rs", 3, "constant column lists"),
    ("sandbox/mypnl.rs", 1, "constant column list"),
    ("sandbox/orders.rs", 5, "constant column list"),
    ("sandbox/positions.rs", 7, "constant column lists"),
    ("scalping/store.rs", 5, "constant column list; migration column names"),
    ("security/key_changes.rs", 1, "the synchronous level the connection itself reported"),
    ("services/sandbox_export_service.rs", 3, "constant column lists"),
    ("strategy/book/mod.rs", 1, "one of the two order tables, from a fixed pair"),
    ("strategy/book/rows.rs", 8, "constant selects"),
    ("strategy/book/schema.rs", 1, "the constant columns of a migrated table"),
    ("strategy/book/sorting.rs", 1, "one of the two order logs, from a fixed pair; a constant clause"),
    ("strategy/book/undecided.rs", 2, "a constant clause"),
    ("strategy/store/by_mode.rs", 1, "constant column list"),
    ("strategy/store/checkpoints.rs", 2, "constant column list"),
    ("strategy/store/events.rs", 2, "constant column list"),
    ("strategy/store/management.rs", 2, "constant column list; fields from UPDATABLE_FIELDS"),
    ("strategy/store/orders.rs", 3, "constant column list"),
    ("strategy/store/runs.rs", 3, "constant column list"),
    ("strategy/store/strategies.rs", 4, "constant column list"),
    ("trading/chart_sync/store/mod.rs", 4, "constant columns; lists of ? placeholders"),
    ("trading/chart_sync/store/writes.rs", 4, "constant columns; lists of ? placeholders"),
    ("trading/runner/store.rs", 4, "constant column lists"),
    ("trading/runner/store/identity.rs", 2, "constant column list; a column from a fixed pair"),
    ("trading/runner/store/unconfirmed.rs", 3, "constant column list; a column from a fixed pair"),
];

/// Web `injection-sql-sink-unguarded` for Rust: no SQL text puts a value
/// between quotes (the classic injection; values are parameters), and no
/// file builds SQL with `format!` more often than the reviewed list says.
#[test]
fn sql_is_built_only_from_reviewed_pieces() {
    let mut quoted = Vec::new();
    let mut grew = Vec::new();
    for (file, text) in production_sources() {
        let sql = sql_formats(&text);
        for s in &sql {
            // A sequence name the migration itself chose.
            if s.contains("'{") && !s.starts_with("SELECT nextval('{}')") {
                quoted.push(format!("{}: {}", file, s));
            }
        }
        if sql.is_empty() {
            continue;
        }
        match SQL_FORMATS.iter().find(|(f, _, _)| *f == file) {
            Some((_, n, _)) if sql.len() <= *n => {}
            _ => grew.push(format!("{} ({})", file, sql.len())),
        }
    }
    assert!(
        quoted.is_empty(),
        "a value inside SQL quotes: {:#?}",
        quoted
    );
    assert!(
        grew.is_empty(),
        "SQL built with format! in a new place; use parameters, or review it into SQL_FORMATS: {:#?}",
        grew
    );
}

/// Every bounded cache with an expiry (`crate::cache::TtlCache`) in the
/// code, by file, with the name its row in the cache table of
/// `docs/port/no-keychain.md` gives it (web cache eval
/// `inventory-complete`; a `TtlCache` has a size and a TTL by
/// construction, the web's `inventory-bounds-and-ttls`).
const CACHES: &[(&str, usize, &str)] = &[
    (
        "brokers/zerodha/gtt/cancelled.rs",
        1,
        "zerodha::gtt::CancelledGtts",
    ),
    ("brokers/kotak/carry_cost.rs", 1, "Kotak's Holdings costs"),
    (
        "brokers/tradejini/order_symbols.rs",
        1,
        "Tradejini's order symbols",
    ),
    ("brokers/coindcx/data.rs", 2, "coindcx::data::Market"),
    (
        "brokers/nubra/market_data_v2.rs",
        1,
        "NubraBroker::open_interest",
    ),
    (
        "brokers/families/noren/data/index_eod_name.rs",
        1,
        "NorenBroker::index_eod_names",
    ),
    (
        "brokers/families/xts/session.rs",
        1,
        "families::xts::session::MarketSessions",
    ),
    ("agent/bots/kept.rs", 1, "agent::bots::kept::Chats"),
    (
        "agent/chatgpt/models.rs",
        1,
        "agent::chatgpt::models::PlanModelLists",
    ),
    ("agent/mcp/mod.rs", 1, "ExternalData.saved"),
    ("agent/mcp/view_reads.rs", 1, "ExternalData.views"),
    (
        "agent/tools/price_reference.rs",
        1,
        "agent::tools::price_reference::PreviousCloses",
    ),
    ("trading/instrument.rs", 1, "FactsCache"),
    (
        "trading/chart_sync/mod.rs",
        3,
        "trading::chart_sync::Caches.gzip",
    ),
    (
        "messaging/channels/settings.rs",
        1,
        "messaging::channels::settings",
    ),
    ("device_auth/mod.rs", 3, "DeviceAuth.grants"),
    ("services/monitor.rs", 1, "Monitor.settings"),
    ("services/apikey_service.rs", 3, "ApiKeyCache.verified"),
    (
        "services/market_calendar_service.rs",
        1,
        "AppState::session_windows",
    ),
    (
        "session/sign_in_failures.rs",
        1,
        "WebSessionStore.sign_in_failures",
    ),
];

#[test]
fn every_cache_is_in_the_inventory() {
    let docs = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs/port/no-keychain.md"),
    )
    .unwrap();
    let mut found = Vec::new();
    for (file, text) in production_sources() {
        let n = text.matches("TtlCache::new(").count();
        if n > 0 && file != "cache.rs" {
            found.push((file, n));
        }
    }
    found.sort();
    let mut listed: Vec<(String, usize)> =
        CACHES.iter().map(|(f, n, _)| (f.to_string(), *n)).collect();
    listed.sort();
    assert_eq!(
        found, listed,
        "a cache added or removed: update CACHES and the docs table"
    );
    for (_, _, name) in CACHES {
        assert!(
            docs.contains(name),
            "no row for {} in docs/port/no-keychain.md",
            name
        );
    }
}
