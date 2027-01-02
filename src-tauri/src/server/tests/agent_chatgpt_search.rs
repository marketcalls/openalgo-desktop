//! The ChatGPT plan and web search routes against the web's
//! `blueprints/agent.py`: paths and methods, statuses, envelopes and the
//! shapes the carried-over panels read. Providers and OpenAI's sign-in are
//! local fakes; nothing leaves the machine.

use super::*;
use crate::agent::chatgpt::{ChatGptPlan, Endpoints};
use crate::agent::outbound::fake::{Answer, FakeServer};
use crate::security::Unlocked;

fn harness() -> (H, String, String) {
    let h = H::new();
    h.ctx().security.install(&Unlocked::random().unwrap());
    let (cookie, csrf) = h.session(true);
    (h, cookie, csrf)
}

fn call(method: Method, path: &str, body: Option<&str>, cookie: &str, csrf: &str) -> Request<Body> {
    let r = Request::builder()
        .method(method)
        .uri(path)
        .header(header::ACCEPT, "application/json")
        .header(header::CONTENT_TYPE, "application/json")
        .body(
            body.map(|b| Body::from(b.to_string()))
                .unwrap_or_else(Body::empty),
        )
        .unwrap();
    with_session(r, cookie, Some(csrf))
}

/// Tavily's row in an answer that carries the configuration.
fn tavily(answer: &Value) -> &Value {
    let rows = answer["data"]["providers"].as_array().unwrap();
    rows.iter().find(|row| row["id"] == "tavily").unwrap()
}

#[tokio::test]
async fn every_route_is_the_webs_and_needs_the_trader() {
    let table = routes::table();
    let agent: Vec<String> = table
        .iter()
        .filter(|r| r.path.starts_with("/agent/api"))
        .map(|r| format!("{} {}", r.method, r.path))
        .collect();
    let ours = [
        ("GET", "/agent/api/websearch"),
        ("PUT", "/agent/api/websearch"),
        ("PUT", "/agent/api/websearch/providers/{provider}/key"),
        ("DELETE", "/agent/api/websearch/providers/{provider}/key"),
        ("POST", "/agent/api/websearch/providers/{provider}/test"),
        ("GET", "/agent/api/chatgpt/status"),
        ("POST", "/agent/api/chatgpt/login"),
        ("POST", "/agent/api/chatgpt/cancel"),
        ("DELETE", "/agent/api/chatgpt/session"),
        ("GET", "/agent/api/chatgpt/models"),
    ];
    for (m, p) in ours {
        let route = format!("{} {}", m, p);
        assert!(agent.iter().any(|r| r == &route), "{} is not routed", route);
    }
    let h = H::new();
    let (cookie, _) = h.session(true);
    for (m, p) in ours {
        let path = p.replace("{provider}", "tavily");
        let method: Method = m.parse().unwrap();
        let anonymous = Request::builder()
            .method(method.clone())
            .uri(&path)
            .header(header::ACCEPT, "application/json")
            .body(Body::empty())
            .unwrap();
        let (s, _) = h.json(anonymous).await;
        if method == Method::GET {
            assert_eq!(s, StatusCode::UNAUTHORIZED, "{} {}", m, path);
        } else {
            assert!(!s.is_success(), "{} {} answers a stranger", m, path);
        }
        if method != Method::GET {
            let no_token = with_session(
                Request::builder()
                    .method(method)
                    .uri(&path)
                    .body(Body::empty())
                    .unwrap(),
                &cookie,
                None,
            );
            let (s, _) = h.json(no_token).await;
            assert!(!s.is_success(), "{} {} needs the CSRF token", m, path);
        }
    }
}

#[tokio::test]
async fn the_web_search_configuration_reads_and_writes_as_the_web() {
    let (h, c, t) = harness();
    let (s, v) = h
        .json(call(Method::GET, "/agent/api/websearch", None, &c, &t))
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["status"], "success");
    assert_eq!(
        v["defaults"],
        json!({
            "provider": "duckduckgo",
            "fetch_provider": "firecrawl",
            "fetch_direct": true,
            "preferred_sources": ["screener.in", "scanx.trade", "tickertape.in"],
            "perplexity_model": "openai/gpt-5.6-luna",
            "max_calls_per_turn": 10,
            "daily_cap": 200
        })
    );
    assert_eq!(v["data"]["providers"].as_array().unwrap().len(), 7);
    let (s, v) = h
        .json(call(
            Method::PUT,
            "/agent/api/websearch",
            Some("{}"),
            &c,
            &t,
        ))
        .await;
    assert_eq!(
        (s, v["message"].clone()),
        (StatusCode::BAD_REQUEST, json!("Nothing to update"))
    );
    let (s, v) = h
        .json(call(
            Method::PUT,
            "/agent/api/websearch",
            Some(r#"{"provider": "bing"}"#),
            &c,
            &t,
        ))
        .await;
    assert_eq!(
        (s, v["message"].clone()),
        (
            StatusCode::BAD_REQUEST,
            json!(
                "provider must be one of: duckduckgo, exa, firecrawl, perplexity, serpapi, tavily, tinyfish"
            )
        )
    );
    let (s, v) = h
        .json(call(
            Method::PUT,
            "/agent/api/websearch",
            Some(r#"{"provider": "Tavily", "daily_cap": 9}"#),
            &c,
            &t,
        ))
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        (
            v["data"]["provider"].clone(),
            v["data"]["daily_cap"].clone()
        ),
        (json!("tavily"), json!(9))
    );
    assert_eq!(v["data"]["usage"]["remaining"], json!(9));
}

#[tokio::test]
async fn a_key_goes_in_write_only_and_comes_back_as_a_fingerprint() {
    let (h, c, t) = harness();
    let path = "/agent/api/websearch/providers/tavily/key";
    let (s, v) = h
        .json(call(
            Method::PUT,
            "/agent/api/websearch/providers/bing/key",
            Some("not json"),
            &c,
            &t,
        ))
        .await;
    assert_eq!(
        (s, v["message"].clone()),
        (
            StatusCode::BAD_REQUEST,
            json!(
                "provider must be one of: duckduckgo, exa, firecrawl, perplexity, serpapi, tavily, tinyfish"
            )
        ),
        "the provider is resolved first"
    );
    let (s, v) = h
        .json(call(
            Method::PUT,
            "/agent/api/websearch/providers/duckduckgo/key",
            Some(r#"{"api_key": "x"}"#),
            &c,
            &t,
        ))
        .await;
    assert_eq!(
        (s, v["message"].clone()),
        (
            StatusCode::BAD_REQUEST,
            json!("DuckDuckGo needs no API key")
        )
    );
    let (s, v) = h
        .json(call(
            Method::PUT,
            path,
            Some(r#"{"api_key": "  "}"#),
            &c,
            &t,
        ))
        .await;
    assert_eq!(
        (s, v["message"].clone()),
        (
            StatusCode::BAD_REQUEST,
            json!("An api_key is required for Tavily")
        )
    );
    let (s, v) = h.json(call(Method::PUT, path, None, &c, &t)).await;
    assert_eq!(
        (s, v["message"].clone()),
        (StatusCode::BAD_REQUEST, json!("A JSON body is required"))
    );
    let (s, v) = h
        .json(call(
            Method::PUT,
            path,
            Some(r#"{"api_key": "tvly-aaaaaaaabbbbbbbb"}"#),
            &c,
            &t,
        ))
        .await;
    assert_eq!(
        (s, v["message"].clone()),
        (StatusCode::OK, json!("Tavily key stored"))
    );
    assert_eq!(tavily(&v)["has_api_key"], json!(true));
    assert!(!v.to_string().contains("tvly-aaaa"));
    for _ in 0..2 {
        let (s, v) = h.json(call(Method::DELETE, path, None, &c, &t)).await;
        assert_eq!(
            (s, v["message"].clone()),
            (StatusCode::OK, json!("Tavily key cleared"))
        );
    }
}

#[tokio::test]
async fn a_provider_test_runs_one_real_query_and_never_stores_a_typed_key() {
    let (h, c, t) = harness();
    let fake = FakeServer::start().await;
    let _on = crate::agent::websearch::tests::OnFake::new(&fake, 8);
    let path = "/agent/api/websearch/providers/tavily/test";
    let (s, v) = h.json(call(Method::POST, path, None, &c, &t)).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        (v["ok"].clone(), v["message"].clone()),
        (
            json!(false),
            json!("No Tavily key is stored, so there is nothing to test.")
        )
    );
    let (s, v) = h.json(call(Method::POST, path, Some("[1]"), &c, &t)).await;
    assert_eq!(
        (s, v["message"].clone()),
        (
            StatusCode::BAD_REQUEST,
            json!("The request body must be a JSON object")
        )
    );
    let (s, v) = h
        .json(call(Method::POST, path, Some(r#"{"api_key": 5}"#), &c, &t))
        .await;
    assert_eq!(
        (s, v["message"].clone()),
        (StatusCode::BAD_REQUEST, json!("api_key must be a string"))
    );
    fake.script("/tavily/search", vec![Answer::json(200, json!({"results": [{"title": "Hamlet", "url": "https://e.example/h", "content": "Shakespeare"}]}))]);
    let (s, v) = h
        .json(call(
            Method::POST,
            path,
            Some(r#"{"api_key": "tvly-ccccccccdddddddd"}"#),
            &c,
            &t,
        ))
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        (
            v["ok"].clone(),
            v["message"].clone(),
            v["result_count"].clone()
        ),
        (
            json!(true),
            json!("Tavily answered with 1 result."),
            json!(1)
        )
    );
    assert!(v["latency_ms"].is_u64());
    assert_eq!(
        tavily(&v)["has_api_key"],
        json!(false),
        "the typed key was not stored"
    );
    assert_eq!(
        fake.seen_at("/tavily/search")[0].json()["query"],
        "who wrote Hamlet"
    );
    assert_eq!(
        v["data"]["usage"]["count"],
        json!(0),
        "a test is not counted against the cap"
    );
    fake.script(
        "/tavily/search",
        vec![Answer::json(200, json!({"results": []}))],
    );
    let (_, v) = h
        .json(call(
            Method::POST,
            path,
            Some(r#"{"api_key": "tvly-ccccccccdddddddd"}"#),
            &c,
            &t,
        ))
        .await;
    assert_eq!(v["message"], "Tavily answered but returned no results. It is most likely rate limiting this server; try again in a minute.");
}

/// Web `test_serpapi_selection_and_key_are_saved_through_the_api`.
#[tokio::test]
async fn serpapi_and_its_key_are_saved_and_the_key_never_shown() {
    let (h, c, t) = harness();
    let url = "/agent/api/websearch";
    let (_, initial) = h.json(call(Method::GET, url, None, &c, &t)).await;
    assert_eq!(initial["data"]["provider"], "duckduckgo");
    let chosen = Some(r#"{"provider": "serpapi"}"#);
    let (s, _) = h.json(call(Method::PUT, url, chosen, &c, &t)).await;
    assert_eq!(s, StatusCode::OK);
    let key = "fake-serpapi-saved-key";
    let body = json!({ "api_key": key }).to_string();
    let keyed = format!("{url}/providers/serpapi/key");
    let (s, saved) = h.json(call(Method::PUT, &keyed, Some(&body), &c, &t)).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(saved["message"], "SerpApi key stored");

    let (_, loaded) = h.json(call(Method::GET, url, None, &c, &t)).await;
    assert_eq!(loaded["data"]["provider"], "serpapi");
    let rows = loaded["data"]["providers"].as_array().unwrap();
    let row = rows.iter().find(|row| row["id"] == "serpapi").unwrap();
    assert_eq!(
        (row["ready"].clone(), row["has_api_key"].clone()),
        (json!(true), json!(true))
    );
    assert_eq!(
        (row["fetch"].clone(), row["research"].clone()),
        (json!(false), json!(false))
    );
    assert!(!format!("{saved}{loaded}").contains(key));
    let stored = crate::agent::websearch::settings::stored_key(h.ctx(), "serpapi").unwrap();
    assert_eq!(stored.expose(), key);
}

/// Web 46af9591f: an Exa, Firecrawl or TinyFish test runs a search and then
/// a page read, since one key answers both tools and a pass has to mean
/// both work.
#[tokio::test]
async fn a_firecrawl_or_tinyfish_test_reads_a_page_too() {
    let (h, c, t) = harness();
    let fake = FakeServer::start().await;
    let _on = crate::agent::websearch::tests::OnFake::new(&fake, 8);
    let row = json!({"url": "https://e.example/h", "title": "Hamlet", "description": "Shakespeare", "snippet": "Shakespeare"});
    fake.script(
        "/firecrawl/v2/search",
        vec![Answer::json(200, json!({"data": {"web": [row.clone()]}}))],
    );
    fake.script(
        "/firecrawl/v2/scrape",
        vec![Answer::json(
            200,
            json!({"data": {"markdown": "Example Domain", "metadata": {"statusCode": 200}}}),
        )],
    );
    let (s, v) = h
        .json(call(
            Method::POST,
            "/agent/api/websearch/providers/firecrawl/test",
            Some(r#"{"api_key": "fc-ccccccccdddddddd"}"#),
            &c,
            &t,
        ))
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        (v["ok"].clone(), v["message"].clone()),
        (
            json!(true),
            json!("Firecrawl answered with 1 result. Reading a page worked too.")
        )
    );
    assert_eq!(
        fake.seen_at("/firecrawl/v2/scrape")[0].json()["url"],
        "https://example.com"
    );
    fake.script(
        "/tinyfish/search",
        vec![Answer::json(200, json!({"results": [row]}))],
    );
    fake.script(
        "/tinyfish/fetch",
        vec![Answer::json(
            200,
            json!({"results": [], "errors": [{"error": "bot_blocked"}]}),
        )],
    );
    let (_, v) = h
        .json(call(
            Method::POST,
            "/agent/api/websearch/providers/tinyfish/test",
            Some(r#"{"api_key": "tf-ccccccccdddddddd"}"#),
            &c,
            &t,
        ))
        .await;
    assert_eq!(
        (v["ok"].clone(), v["message"].clone()),
        (
            json!(false),
            json!("Search works, but reading a page failed. TinyFish could not read the page (bot_blocked).")
        )
    );
}

/// Web `test_the_test_button_reads_a_page_too_where_the_key_can`, for Exa.
#[tokio::test]
async fn an_exa_test_reads_a_page_too() {
    let (h, c, t) = harness();
    let fake = FakeServer::start().await;
    let _on = crate::agent::websearch::tests::OnFake::new(&fake, 8);
    let row = json!({"url": "https://e.example/h", "title": "Hamlet", "text": "Example Domain"});
    for path in ["/exa/search", "/exa/contents"] {
        fake.script(path, vec![Answer::json(200, json!({"results": [row]}))]);
    }
    let path = "/agent/api/websearch/providers/exa/test";
    let typed = Some(r#"{"api_key": "exa-ccccccccdddddddd"}"#);
    let (s, v) = h.json(call(Method::POST, path, typed, &c, &t)).await;
    assert_eq!((s, v["ok"].clone()), (StatusCode::OK, json!(true)));
    assert_eq!(
        v["message"],
        "Exa answered with 1 result. Reading a page worked too."
    );
    let asked: Vec<String> = fake.seen().iter().map(|s| s.path.clone()).collect();
    assert_eq!(
        asked,
        ["/exa/search", "/exa/contents"],
        "never the question"
    );
}

fn plan_on(h: &H, fake: &FakeServer) {
    let lifetime = std::time::Duration::from_secs(60);
    let plan = ChatGptPlan::at(Endpoints::local(fake.port), lifetime);
    h.ctx().agent.set_plan(std::sync::Arc::new(plan));
}

fn names(v: &Value) -> Vec<&String> {
    v.as_object().unwrap().keys().collect()
}

/// The web's recorded login reply, which the settings page's own test reads
/// too (`src/api/agentChatGpt.test.ts`).
fn recorded_login_reply() -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../src/api/fixtures/chatgpt-login-reply.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

#[tokio::test]
async fn the_chatgpt_sign_in_answers_as_the_web() {
    let (h, c, t) = harness();
    let fake = FakeServer::start().await;
    plan_on(&h, &fake);
    let login = |body: Option<&str>| call(Method::POST, "/agent/api/chatgpt/login", body, &c, &t);
    let (s, v) = h
        .json(call(Method::GET, "/agent/api/chatgpt/status", None, &c, &t))
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["data"]["authorised"], json!(false));
    assert_eq!(v["data"]["direct_sign_in"], json!(true), "this computer");
    let (s, _) = h.json(login(Some("[true]"))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "a body that is not an object");

    let (s, headers, b) = h.send(login(None)).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(headers[header::CACHE_CONTROL], "no-store");
    let started: Value = serde_json::from_slice(&b).unwrap();
    let recorded = recorded_login_reply();
    assert_eq!(names(&started), names(&recorded));
    assert_eq!(names(&started["data"]), names(&recorded["data"]));
    assert_eq!(started["data"]["state"], "pending");
    assert_eq!(started["reused"], json!(false));
    let query = |v: &Value| {
        let address = url::Url::parse(v["authorization_url"].as_str().unwrap()).unwrap();
        let mut names: Vec<String> = address.query_pairs().map(|(k, _)| k.into()).collect();
        names.sort();
        (address.path().to_string(), names)
    };
    assert_eq!(query(&started), query(&recorded));

    let (_, again) = h.json(login(Some(r#"{"force": false}"#))).await;
    assert_eq!(again["reused"], json!(true));
    assert_eq!(again["authorization_url"], started["authorization_url"]);
    for stopped in [true, false] {
        let path = "/agent/api/chatgpt/cancel";
        let (s, v) = h.json(call(Method::POST, path, Some("{}"), &c, &t)).await;
        assert_eq!(s, StatusCode::OK, "cancelling nothing succeeds");
        assert_eq!(v["stopped"], json!(stopped));
        assert_eq!(v["data"]["state"], "cancelled");
    }
    for body in [None, Some(r#"{"forget_account": true}"#)] {
        let path = "/agent/api/chatgpt/session";
        let (s, v) = h.json(call(Method::DELETE, path, body, &c, &t)).await;
        assert_eq!(s, StatusCode::OK);
        assert_eq!(
            v,
            json!({"status": "success", "removed": false, "revoked": true,
                   "transferred": false, "message": "ChatGPT was not connected."})
        );
    }
    assert!(fake.seen().is_empty(), "nothing to ask OpenAI");
}

/// OpenAI's page returns to 127.0.0.1, which is this computer only for a
/// browser that runs on it.
#[tokio::test]
async fn a_browser_on_another_computer_cannot_start_the_sign_in() {
    let (h, c, t) = harness();
    let fake = FakeServer::start().await;
    plan_on(&h, &fake);
    let from_afar = |r| super::security::from_peer(r, "192.168.1.50");
    let status = call(Method::GET, "/agent/api/chatgpt/status", None, &c, &t);
    let (_, v) = h.json(from_afar(status)).await;
    assert_eq!(v["data"]["direct_sign_in"], json!(false));
    let start = call(Method::POST, "/agent/api/chatgpt/login", None, &c, &t);
    let (s, v) = h.json(from_afar(start)).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let said = v["message"].as_str().unwrap();
    assert!(
        said.starts_with("Sign in with ChatGPT can only start"),
        "{said}"
    );
    assert!(v.get("authorization_url").is_none());
}

#[tokio::test]
async fn the_plans_models_are_listed_for_the_page_and_the_catalogue() {
    let (h, c, t) = harness();
    let fake = FakeServer::start().await;
    plan_on(&h, &fake);
    let read = |path: &str| call(Method::GET, path, None, &c, &t);
    let (s, v) = h.json(read("/agent/api/chatgpt/models")).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        (&v["source"], &v["message"]),
        (&json!("fallback"), &json!(""))
    );
    let first = &v["data"][0];
    let slug = first["slug"].as_str().unwrap();
    assert_eq!(first["id"], json!(format!("chatgpt/{slug}")));
    let (s, v) = h
        .json(read("/agent/api/catalog/models?provider=chatgpt"))
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["source"], "fallback");
    assert_eq!(v["data"][0]["display_name"], first["display_name"]);
    let (_, v) = h
        .json(read("/agent/api/catalog/models?provider=openai"))
        .await;
    assert!(v.get("source").is_none(), "only the plan has two lists");
}

const IMPORT: &str = crate::server::routes::agent::chatgpt::IMPORT_PATH;

/// The desktop build has no way to take a sign-in from another computer:
/// its window is on the computer the sign-in needs.
#[tokio::test]
async fn only_the_server_build_takes_a_sign_in_from_another_computer() {
    let (h, c, t) = harness();
    let table = routes::table();
    let routed = |path: &str| table.iter().any(|r| r.path == path);
    for path in [
        "/agent/api/chatgpt/import-code",
        "/agent/api/chatgpt/sign-in-tool",
        IMPORT,
    ] {
        assert_eq!(routed(path), crate::edition::SERVER, "{path}");
    }
    if crate::edition::SERVER {
        return;
    }
    let (s, _) = h.json(call(Method::POST, IMPORT, Some("{}"), &c, &t)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

/// An upload as the sign-in tool sends it: no session, no CSRF token.
fn upload(body: &Value) -> Request<Body> {
    let length = body.to_string().len();
    let mut r = post_json(IMPORT, body.clone());
    r.headers_mut()
        .insert(header::CONTENT_LENGTH, length.into());
    r
}

#[tokio::test]
async fn an_upload_is_let_in_by_its_import_code_alone() {
    if !crate::edition::SERVER {
        return;
    }
    let (h, c, t) = harness();
    let fake = FakeServer::start().await;
    plan_on(&h, &fake);
    let path = "/agent/api/chatgpt/sign-in-tool";
    let (s, headers, tool) = h.send(call(Method::GET, path, None, &c, &t)).await;
    assert_eq!(s, StatusCode::OK);
    assert!(headers[header::CONTENT_DISPOSITION]
        .to_str()
        .unwrap()
        .contains("chatgpt_sign_in.py"));
    assert!(tool.starts_with(b"#"), "the program itself");

    let path = "/agent/api/chatgpt/import-code";
    let (s, headers, b) = h.send(call(Method::POST, path, None, &c, &t)).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(headers[header::CACHE_CONTROL], "no-store");
    let made: Value = serde_json::from_slice(&b).unwrap();
    let code = &made["data"]["code"];

    let refused = |v: &Value| v["message"].as_str().unwrap_or_default().to_string();
    // Refused before the code is looked at, and so not spent.
    let (s, _) = h.json(post_json(IMPORT, json!({"code": code}))).await;
    assert_eq!(s, StatusCode::PAYLOAD_TOO_LARGE, "no length");
    let (s, _) = h
        .json(upload(&json!({"code": code, "x": "y".repeat(70_000)})))
        .await;
    assert_eq!(s, StatusCode::PAYLOAD_TOO_LARGE);
    let (s, _) = h.json(upload(&json!([code]))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let mut foreign = upload(&json!({"code": code}));
    let origin = "https://evil.example".parse().unwrap();
    foreign.headers_mut().insert(header::ORIGIN, origin);
    let (s, _) = h.json(foreign).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "a page of another website");
    // Wrong codes: counted, and turned away once their budget is spent.
    let wrong = json!({"code": "ABCDE-ABCDE-ABCDE-ABCDE", "record": {}});
    for _ in 0..10 {
        let (s, v) = h.json(upload(&wrong)).await;
        assert_eq!(s, StatusCode::FORBIDDEN);
        assert!(refused(&v).contains("import code is wrong"));
    }
    let (s, _) = h.json(upload(&wrong)).await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS);
    // The right one still works, once, whatever came with it.
    let right = json!({"code": code, "record": {"client_id": "x"}});
    let (s, v) = h.json(upload(&right)).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(refused(&v).contains("not a ChatGPT sign-in"), "{v}");
    let (s, _) = h.json(upload(&right)).await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS, "spent");
    assert!(fake.seen().is_empty());
}
