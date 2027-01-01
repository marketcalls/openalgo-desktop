//! Signing in to a connector over HTTP: who may call the routes, the public
//! address the browser comes back to, and one sign-in from the page to the
//! connector. What is believed of a browser that comes back is tested in
//! `agent::mcp::tests::sign_in`.

use super::*;
use crate::agent::mcp::testing::{answer_for_all, FakeClock, FakeServer as Connector};
use crate::agent::outbound::fake::{Answer, FakeServer};

const SIGN_INS: &str = "/agent/api/mcp/sign-ins";
const ACME: &str = "/agent/api/mcp/servers/acme";
const BACK: &str = crate::agent::mcp::oauth::flow::CALLBACK_PATH;

fn call(method: Method, path: &str, body: Value, (cookie, csrf): (&str, &str)) -> Request<Body> {
    let r = Request::builder()
        .method(method)
        .uri(path)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    with_session(r, cookie, Some(csrf))
}

/// A browser the app opened: no session, on this computer.
fn browser(query: &str) -> Request<Body> {
    let mut r = get(&format!("{}?{}", BACK, query));
    let host = format!("127.0.0.1:{}", security::app_port());
    r.headers_mut().insert(header::HOST, host.parse().unwrap());
    r
}

/// The app, and the connector's service at a local address.
pub(super) async fn service() -> (H, FakeServer) {
    let h = H::new();
    let (connector, clock) = (
        Arc::new(Connector::default()),
        Arc::new(FakeClock::default()),
    );
    answer_for_all(h.ctx().agent.mcp(), &connector, &clock);
    let fake = FakeServer::start().await;
    let json = |body: Value| vec![Answer::json(200, body)];
    fake.script("/mcp", vec![Answer::json(401, json!({}))]);
    fake.script(
        "/.well-known/oauth-authorization-server",
        json(json!({
            "issuer": fake.url(""),
            "authorization_endpoint": fake.url("/authorize"),
            "token_endpoint": fake.url("/token"),
            "registration_endpoint": fake.url("/register"),
            "code_challenge_methods_supported": ["S256"],
        })),
    );
    fake.script("/register", json(json!({"client_id": "registered-1"})));
    let access = ["acme", "fake", "access"].join("-");
    let given = json!({"access_token": access, "token_type": "Bearer"});
    fake.script("/token", json(given));
    (h, fake)
}

#[tokio::test]
async fn every_sign_in_route_needs_the_signed_in_trader() {
    let (h, fake) = service().await;
    let (cookie, _) = h.session(true);
    let (nobody, token) = h.session(false);
    let flow = format!("{}/abc", SIGN_INS);
    for (method, path) in [
        (Method::POST, SIGN_INS.to_string()),
        (Method::GET, flow.clone()),
        (Method::POST, flow.clone()),
        (Method::DELETE, flow),
        (Method::POST, format!("{}/sign-in", ACME)),
        (Method::POST, format!("{}/sign-out", ACME)),
    ] {
        let as_nobody = call(method.clone(), &path, json!({}), (&nobody, &token));
        let (s, _) = h.json(as_nobody).await;
        assert_eq!(s, StatusCode::UNAUTHORIZED, "{method} {path}");
        if method != Method::GET {
            let (s, _) = h
                .json(call(method.clone(), &path, json!({}), (&cookie, "")))
                .await;
            assert_eq!(s, StatusCode::BAD_REQUEST, "{method} {path}");
        }
    }
    assert!(fake.seen().is_empty());
}

/// Anybody may open it, and learns and changes nothing.
#[tokio::test]
async fn a_stranger_at_the_callback_gets_one_plain_page() {
    let (h, fake) = service().await;
    let mut pages = Vec::new();
    for query in [
        "",
        "code=c&state=s",
        "state=%3Cscript%3E&code=%3Cscript%3E",
        "error=x",
    ] {
        let (s, headers, body) = h.send(browser(query)).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{query}");
        for (name, value) in [
            (header::CACHE_CONTROL, "no-store"),
            (header::REFERRER_POLICY, "no-referrer"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::CONTENT_SECURITY_POLICY, "default-src 'none'"),
        ] {
            assert_eq!(headers[&name], value, "{query} {name}");
        }
        assert!(headers.get(header::SET_COOKIE).is_none());
        pages.push(body);
    }
    pages.dedup();
    assert_eq!(pages.len(), 1);
    assert!(!String::from_utf8_lossy(&pages[0]).contains("script"));
    assert!(fake.seen().is_empty());
}

#[tokio::test]
async fn a_connector_is_signed_in_to_over_http() {
    let (h, fake) = service().await;
    let (cookie, csrf) = h.session(true);
    let me = (cookie.as_str(), csrf.as_str());
    let form = json!({"title": "Acme", "url": fake.url("/mcp"), "auth_method": "oauth"});
    let (s, headers, b) = h.send(call(Method::POST, SIGN_INS, form, me)).await;
    let begun: Value = serde_json::from_slice(&b).unwrap();
    assert_eq!(s, StatusCode::OK, "{begun}");
    assert_eq!(headers[header::CACHE_CONTROL], "no-store");
    let page = url::Url::parse(begun["data"]["authorization_url"].as_str().unwrap()).unwrap();
    let state = page
        .query_pairs()
        .find(|(name, _)| name == "state")
        .unwrap()
        .1;
    let flow = format!(
        "{}/{}",
        SIGN_INS,
        begun["data"]["flow_id"].as_str().unwrap()
    );

    let query = format!("code=c0de&state={}", state);
    let mut elsewhere = browser(&query);
    let host = "openalgo.example.com".parse().unwrap();
    elsewhere.headers_mut().insert(header::HOST, host);
    assert_eq!(h.send(elsewhere).await.0, StatusCode::BAD_REQUEST);
    let forged = browser(&format!("{}x", query));
    assert_eq!(h.send(forged).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(h.send(browser(&query)).await.0, StatusCode::OK);
    let used = h.send(browser(&query)).await.0;
    assert_eq!(used, StatusCode::BAD_REQUEST, "a state is taken once");
    let (_, now) = h.json(call(Method::GET, &flow, json!({}), me)).await;
    assert_eq!(now["data"]["state"], "returned");

    let (other, token) = h.session(true);
    let theirs = call(Method::POST, &flow, json!({}), (&other, &token));
    assert_eq!(h.json(theirs).await.0, StatusCode::NOT_FOUND);
    let (s, saved) = h.json(call(Method::POST, &flow, json!({}), me)).await;
    assert_eq!(s, StatusCode::OK, "{saved}");
    assert_eq!(saved["data"]["key"], "acme");
    assert_eq!(saved["data"]["sign_in"]["state"], "signed_in");

    let out = format!("{}/sign-out", ACME);
    let (s, left) = h.json(call(Method::POST, &out, json!({}), me)).await;
    assert_eq!(s, StatusCode::OK, "{left}");
    assert_eq!(left["data"]["sign_in"]["state"], "needs_sign_in");
}
