//! The connector routes over HTTP: the paths, who may call them, the
//! envelopes and status codes, and a connector added, edited, switched and
//! deleted. What each operation does is tested in `agent::mcp::tests`.

use super::*;
use crate::agent::mcp::testing::{answer_for_all, reply_raw, respond, FakeClock, FakeServer, Seen};

const SERVERS: &str = "/agent/api/mcp/servers";
const ACME: &str = "/agent/api/mcp/servers/acme";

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

/// The app with every connector answered by one stand-in server.
fn answered() -> (H, Arc<FakeServer>) {
    let h = H::new();
    let server = Arc::new(FakeServer::default());
    answer_for_all(
        h.ctx().agent.mcp(),
        &server,
        &Arc::new(FakeClock::default()),
    );
    (h, server)
}

#[tokio::test]
async fn every_connector_route_needs_the_signed_in_trader() {
    let (h, server) = answered();
    let (c, _) = h.session(true);
    let (nobody, their_token) = h.session(false);
    let routes = [
        (Method::GET, "/agent/api/mcp".to_string()),
        (Method::POST, "/agent/api/mcp/test".to_string()),
        (Method::POST, "/agent/api/mcp/probe".to_string()),
        (Method::POST, SERVERS.to_string()),
        (Method::PUT, ACME.to_string()),
        (Method::PATCH, ACME.to_string()),
        (Method::DELETE, ACME.to_string()),
        (Method::PUT, format!("{}/auth", ACME)),
        (Method::GET, format!("{}/icon", ACME)),
    ];
    let table = routes::table();
    for (method, path) in routes {
        let pattern = path.replace("/acme", "/{key}");
        assert!(
            table
                .iter()
                .any(|r| r.method == method && r.path == pattern),
            "{} {}",
            method,
            path
        );
        // Nobody signed in, with a valid token of that session: only the
        // sign-in check is left to refuse it.
        let answer = h
            .json(call(method.clone(), &path, None, &nobody, &their_token))
            .await;
        let refusal = json!({"status": "error", "message": "Not authenticated"});
        assert_eq!(
            answer,
            (StatusCode::UNAUTHORIZED, refusal),
            "{method} {path}"
        );
        if method == Method::GET {
            continue;
        }
        // The signed-in trader's session, used by a page that has no token.
        let answer = h.json(call(method.clone(), &path, None, &c, "")).await;
        let refusal = json!({
            "status": "error",
            "message": "Your session has expired. Refresh the page and try again."
        });
        assert_eq!(
            answer,
            (StatusCode::BAD_REQUEST, refusal),
            "{method} {path}"
        );
    }
    assert!(server.seen.lock().is_empty());
}

#[tokio::test]
async fn the_listing_has_the_switch_the_connectors_and_the_modules() {
    let (h, server) = answered();
    let (c, t) = h.session(true);
    let (s, v) = h
        .json(call(Method::GET, "/agent/api/mcp", None, &c, &t))
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        (&v["status"], &v["enabled"], &v["max_custom"]),
        (&json!("success"), &json!(true), &json!(20))
    );
    let nse = &v["servers"][0];
    assert_eq!(
        (&nse["key"], &nse["source"], &nse["module_slug"]),
        (&json!("nse_bhavcopy"), &json!("builtin"), &json!("nse"))
    );
    assert_eq!(nse["server_info"], Value::Null);
    let module = &v["modules"][0];
    assert_eq!(module["keys"], json!(["nse_bhavcopy", "nse_cm_market"]));
    assert_eq!(module["hosts"], json!(["mcp.nseindia.in"]));
    assert!(server.seen.lock().is_empty(), "listing contacts no server");
}

#[tokio::test]
async fn the_connection_test_answers_a_200_whatever_it_found() {
    let (h, server) = answered();
    let (c, t) = h.session(true);
    server.on(
        "initialize",
        respond(|server: &FakeServer, seen: &Seen| {
            if seen.url.contains("bhavcopy") {
                return server.default_reply(seen);
            }
            Ok(reply_raw(503, &[], "down"))
        }),
    );
    let bad = |message: &str| json!({"status": "error", "message": message});
    let gone = bad(crate::agent::mcp::store::GONE);
    for (body, status, answer) in [
        (
            "[1]",
            StatusCode::BAD_REQUEST,
            bad("The request body must be a JSON object"),
        ),
        (r#"{"server": "nope"}"#, StatusCode::NOT_FOUND, gone),
        (
            r#"{"server": 5}"#,
            StatusCode::BAD_REQUEST,
            bad("Unknown connector"),
        ),
    ] {
        let (s, v) = h
            .json(call(
                Method::POST,
                "/agent/api/mcp/test",
                Some(body),
                &c,
                &t,
            ))
            .await;
        assert_eq!((s, v), (status, answer), "{}", body);
    }
    for body in [None, Some("{}")] {
        let (s, v) = h
            .json(call(Method::POST, "/agent/api/mcp/test", body, &c, &t))
            .await;
        assert_eq!(s, StatusCode::OK);
        let ok: Vec<(&Value, &Value)> = v["results"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| (&r["key"], &r["ok"]))
            .collect();
        assert_eq!(
            ok,
            [
                (&json!("nse_bhavcopy"), &json!(true)),
                (&json!("nse_cm_market"), &json!(false))
            ]
        );
    }
}

/// A connector from adding to deleting, as the page asks for it.
#[tokio::test]
async fn a_connector_is_added_edited_switched_and_deleted() {
    let (h, server) = answered();
    let (c, t) = h.session(true);
    let value = ["acme", "fake", "value", "0001"].join("-");
    let ask = |method: Method, path: &str, body: Value| {
        call(method, path, Some(&body.to_string()), &c, &t)
    };
    let address = json!({"url": "https://192.0.2.10/mcp"});
    let (s, v) = h
        .json(ask(Method::POST, "/agent/api/mcp/probe", address))
        .await;
    assert_eq!(
        (s, &v["data"]["detected"]),
        (StatusCode::OK, &json!("none"))
    );

    let form = json!({"title": "Acme", "url": "https://192.0.2.10/mcp", "auth_method": "header",
                      "headers": {"X-Acme-Key": value}});
    let (s, v) = h.json(ask(Method::POST, SERVERS, form.clone())).await;
    assert_eq!(
        (s, &v["data"]["key"]),
        (StatusCode::CREATED, &json!("acme"))
    );
    assert_eq!(v["data"]["enabled"], true);
    assert!(!v.to_string().contains(&value));
    assert!(server
        .seen
        .lock()
        .iter()
        .any(|s| s.method() == "tools/list" && s.headers.get("X-Acme-Key") == Some(&value)));

    let auth = format!("{}/auth", ACME);
    let keep = json!({"auth_method": "header", "headers": {"X-Acme-Key": true}});
    let (s, v) = h.json(ask(Method::PUT, &auth, keep)).await;
    assert_eq!((s, &v["data"]["enabled"]), (StatusCode::OK, &json!(true)));

    let (s, v) = h.json(ask(Method::PUT, ACME, form)).await;
    assert_eq!((s, &v["data"]["enabled"]), (StatusCode::OK, &json!(false)));
    let on = json!({"enabled": true});
    let (s, _) = h.json(ask(Method::PATCH, ACME, on.clone())).await;
    assert_eq!(s, StatusCode::CONFLICT, "it has to pass a test first");
    let named = json!({"server": "acme"});
    let (s, _) = h
        .json(ask(Method::POST, "/agent/api/mcp/test", named))
        .await;
    assert_eq!(s, StatusCode::OK);
    let (s, v) = h.json(ask(Method::PATCH, ACME, on)).await;
    assert_eq!((s, &v["data"]["enabled"]), (StatusCode::OK, &json!(true)));

    let (s, v) = h.json(call(Method::DELETE, ACME, None, &c, &t)).await;
    assert_eq!((s, v), (StatusCode::OK, json!({"status": "success"})));
    let (s, _) = h.json(call(Method::DELETE, ACME, None, &c, &t)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

/// The icon a server sent is served so that it can only be an image.
#[tokio::test]
async fn a_connectors_icon_can_only_be_an_image() {
    let (h, server) = answered();
    let (c, t) = h.session(true);
    let icon = format!("{}/icon", ACME);
    let (s, _) = h.json(call(Method::GET, &icon, None, &c, &t)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    server.on(
        "initialize",
        respond(|server: &FakeServer, seen: &Seen| {
            let info = json!({"name": "acme", "icons": [{"src": "data:image/png;base64,iVBORw0KGgppbWFnZQ=="}]});
            let session = server.default_reply(seen)?;
            let id = session.headers.get("mcp-session-id").cloned().unwrap_or_default();
            Ok(server.reply(
                &seen.payload["id"],
                json!({"serverInfo": info}),
                &[("mcp-session-id", &id)],
            ))
        }),
    );
    let form = r#"{"title": "Acme", "url": "https://192.0.2.10/mcp", "auth_method": "none"}"#;
    let (s, _) = h
        .json(call(Method::POST, SERVERS, Some(form), &c, &t))
        .await;
    assert_eq!(s, StatusCode::CREATED);
    let (s, headers, image) = h.send(call(Method::GET, &icon, None, &c, &t)).await;
    assert_eq!(s, StatusCode::OK);
    assert!(image.starts_with(b"\x89PNG"));
    for (name, value) in [
        (header::CONTENT_TYPE, "image/png"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; sandbox",
        ),
    ] {
        assert_eq!(headers[&name], value, "{}", name);
    }
}
