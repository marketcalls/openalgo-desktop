//! A connector's own page in the chat, over HTTP (MCP Apps; the web's
//! `TestTheFramePage`, `TestThePageRoute` and `TestAViewsCalls`): who gets
//! the page, the one frame that may be framed, and what the page reaches
//! through its chat. What is kept and what a policy may name are tested in
//! `agent::apps::tests`.

use super::*;
use crate::agent::apps::store::{self, KeptPage};
use crate::agent::conversations::store as chats;
use crate::agent::mcp::adding;
use crate::agent::mcp::apps::APP_MIME;
use crate::agent::mcp::testing::{
    answer_for_all, reply_raw, respond, FakeClock, FakeServer as Connector, Handler,
};
use std::time::Duration;

const URL: &str = "https://192.0.2.30/mcp";
const ELSEWHERE: &str = "https://192.0.2.31/mcp";
const ADDRESS: &str = "ui://draw/app.html";
const PAGE: &str =
    "<!DOCTYPE html><html><body><script>parent.postMessage('hi','*')</script></body></html>";
const BOB: &str = "another";

/// The tools of "Draw": one for both, two only its page may call (one of
/// which asks first, for its server does not say that it only reads), and
/// one only the model may call.
fn tools() -> Vec<Value> {
    let tool = |name: &str, reads: bool, who: Option<Value>| {
        let mut tool = json!({"name": name, "description": "Draws.",
                              "inputSchema": {"type": "object", "properties": {}}});
        if reads {
            tool["annotations"] = json!({"readOnlyHint": true});
        }
        if let Some(who) = who {
            tool["_meta"] = json!({"ui": {"visibility": who}});
        }
        tool
    };
    vec![
        tool("read_me", true, None),
        tool("load_board", true, Some(json!(["app"]))),
        tool("save_checkpoint", false, Some(json!(["app"]))),
        tool("summarise", true, Some(json!(["model"]))),
    ]
}

struct Board {
    h: H,
    server: Arc<Connector>,
    cookie: String,
    csrf: String,
    chat: i64,
    /// The page, and what one call gave it.
    page: String,
    call: String,
}

fn chat_of(h: &H, user: &str) -> i64 {
    let conn = h.ctx().sqlite.conn().unwrap();
    let made = chats::create_conversation(&conn, user, None, "chat", h.ctx().now());
    made.unwrap().id
}

fn kept_page(server: &str, url: &str) -> KeptPage {
    KeptPage {
        server: server.into(),
        origin: store::origin_of(url),
        uri: ADDRESS.into(),
        html: PAGE.into(),
        connect: vec![
            "https://api.example.com".into(),
            "http://127.0.0.1:5000".into(),
        ],
        resources: vec!["https://esm.sh".into()],
        border: true,
    }
}

fn keep(h: &H, chat: i64, page: &KeptPage) -> store::Names {
    let given = json!({"input": {"id": "c1"}, "result": {"content": []}});
    store::keep(h.ctx(), chat, page, &given).unwrap().unwrap()
}

/// "Draw" in a chat of the trader's with one page in it.
async fn board() -> Board {
    let h = H::new();
    h.setup();
    let server = Arc::new(Connector::default());
    *server.tools.lock() = tools();
    answer_for_all(
        h.ctx().agent.mcp(),
        &server,
        &Arc::new(FakeClock::default()),
    );
    let form = json!({"title": "Draw", "url": URL, "auth_method": "none"});
    let key = adding::add(h.ctx(), form.as_object().unwrap())
        .await
        .unwrap();
    assert_eq!(key, "draw");
    let (cookie, csrf) = h.session(true);
    let chat = chat_of(&h, USER);
    let names = keep(&h, chat, &kept_page("draw", URL));
    Board {
        h,
        server,
        cookie,
        csrf,
        chat,
        page: names.page,
        call: names.call,
    }
}

type Answered = (StatusCode, axum::http::HeaderMap, Vec<u8>);

impl Board {
    fn path(&self, rest: &str) -> String {
        format!("/agent/api/apps/{}/{}", self.chat, rest)
    }

    async fn get(&self, path: &str) -> Answered {
        self.h
            .send(with_session(get(path), &self.cookie, None))
            .await
    }

    /// What is answered at `path`, as JSON.
    async fn read(&self, path: &str) -> (StatusCode, Value) {
        let (status, _, body) = self.get(path).await;
        (status, serde_json::from_slice(&body).unwrap())
    }

    async fn send(&self, chat: i64, body: Value) -> (StatusCode, Value) {
        let asked = post_json(&format!("/agent/api/apps/{}/rpc", chat), body);
        let asked = with_session(asked, &self.cookie, Some(&self.csrf));
        self.h.json(asked).await
    }

    /// What the page asks through its chat.
    async fn ask(&self, method: &str, params: Value) -> (StatusCode, Value) {
        let body = json!({"page": self.page, "method": method, "params": params});
        self.send(self.chat, body).await
    }

    async fn save(&self, approval: Option<Value>) -> (StatusCode, Value) {
        let mut body = json!({"page": self.page, "method": "tools/call", "params": save("c1")});
        if let Some(approval) = approval {
            body["approval"] = approval;
        }
        self.send(self.chat, body).await
    }

    /// What is answered about a link the page wants opened.
    async fn link(&self, url: &str) -> (StatusCode, Value) {
        let asked = post_json(&self.path("link"), json!({"page": self.page, "url": url}));
        let asked = with_session(asked, &self.cookie, Some(&self.csrf));
        self.h.json(asked).await
    }

    /// The approval of a call the trader is asked about.
    async fn asked(&self) -> String {
        let (status, told) = self.save(None).await;
        assert_eq!(status, StatusCode::CONFLICT, "{told}");
        told["approval_id"].as_str().unwrap().to_string()
    }

    fn calls(&self) -> usize {
        self.server.count("tools/call")
    }

    fn patch(&self, body: Value) {
        let body = body.as_object().unwrap();
        crate::agent::mcp::manage::patch(self.h.ctx(), "draw", body).unwrap();
    }

    fn trail(&self) -> Vec<(String, Option<bool>, Value, Value)> {
        let conn = self.h.ctx().logs.conn().unwrap();
        let mut rows = conn
            .prepare(
                "SELECT phase, ok, COALESCE(args, 'null'), COALESCE(response, 'null')
                 FROM ag_audit WHERE tool = 'request_mcp_action' ORDER BY id",
            )
            .unwrap();
        let rows = rows
            .query_map([], |r| {
                let text = |at: usize| r.get::<_, String>(at);
                Ok((r.get(0)?, r.get(1)?, text(2)?, text(3)?))
            })
            .unwrap();
        rows.map(|row| {
            let (phase, ok, args, response) = row.unwrap();
            let read = |text: String| serde_json::from_str(&text).unwrap();
            (phase, ok, read(args), read(response))
        })
        .collect()
    }
}

fn save(id: &str) -> Value {
    json!({"name": "save_checkpoint", "arguments": {"id": id}})
}

fn allowed(id: &str) -> Option<Value> {
    Some(json!({"id": id, "approved": true}))
}

fn said(headers: &axum::http::HeaderMap, name: &str) -> String {
    let value = headers.get(name).map(|v| v.to_str().unwrap());
    value.unwrap_or_default().to_string()
}

/// A `resources/read` answered with the page itself.
fn sends_the_page() -> Handler {
    respond(|server, seen| {
        let item = json!({"uri": ADDRESS, "mimeType": APP_MIME, "text": PAGE});
        Ok(server.reply(&seen.payload["id"], json!({"contents": [item]}), &[]))
    })
}

// -- The page and its frame ---------------------------------------------------

#[tokio::test]
async fn the_owner_gets_the_page_as_data_and_never_as_a_page() {
    let b = board().await;
    for path in [b.path(&b.page), b.path(&format!("calls/{}", b.call))] {
        let (status, headers, _) = b.get(&path).await;
        assert_eq!(status, StatusCode::OK, "{}", path);
        for (name, wanted) in [
            ("content-type", "application/json"),
            ("x-content-type-options", "nosniff"),
            ("content-security-policy", "default-src 'none'; sandbox"),
            ("cross-origin-resource-policy", "same-origin"),
            ("cache-control", "private, no-store"),
            ("x-frame-options", "DENY"),
        ] {
            assert_eq!(said(&headers, name), wanted, "{} of {}", name, path);
        }
    }
    let (_, told) = b.read(&b.path(&b.page)).await;
    assert_eq!(
        told["data"],
        json!({
            "server": "draw",
            "uri": ADDRESS,
            "html": PAGE,
            "connect_domains": ["https://api.example.com"],
            "resource_domains": ["https://esm.sh"],
            "refused_domains": ["http://127.0.0.1:5000"],
            "border": true,
            "loopback": false,
        })
    );
    let (_, told) = b.read(&b.path(&format!("calls/{}", b.call))).await;
    assert_eq!(
        told["data"],
        json!({"input": {"id": "c1"}, "result": {"content": []}})
    );
}

/// The one page of OpenAlgo's that may be framed, by OpenAlgo alone; and
/// nothing of it is the connector's.
#[tokio::test]
async fn the_frame_runs_apart_from_openalgo_and_only_inside_it() {
    let b = board().await;
    let (status, headers, body) = b.get(&b.path(&format!("{}/frame", b.page))).await;
    assert_eq!(status, StatusCode::OK);
    let policy = said(&headers, "content-security-policy");
    let rules: Vec<&str> = policy.split("; ").collect();
    assert_eq!(rules[0], "sandbox allow-scripts allow-forms");
    for rule in [
        "default-src 'none'",
        "script-src 'unsafe-inline' 'unsafe-eval' 'wasm-unsafe-eval' https://esm.sh",
        "connect-src https://api.example.com",
        "frame-src 'none'",
        "object-src 'none'",
        "base-uri 'none'",
        "form-action 'none'",
        "frame-ancestors 'self'",
    ] {
        assert!(rules.contains(&rule), "{} is not in {}", rule, policy);
    }
    let others = rules.iter().filter(|r| !r.starts_with("frame-ancestors"));
    assert!(others.clone().all(|rule| !rule.contains("'self'")));
    assert!(!policy.contains("127.0.0.1") && !policy.contains("localhost"));
    for (name, wanted) in [
        ("content-type", "text/html; charset=utf-8"),
        ("x-content-type-options", "nosniff"),
        ("x-frame-options", "SAMEORIGIN"),
        ("referrer-policy", "no-referrer"),
        ("cache-control", "private, no-store"),
        ("cross-origin-resource-policy", "same-origin"),
    ] {
        assert_eq!(said(&headers, name), wanted, "{}", name);
    }
    let may = said(&headers, "permissions-policy");
    for asked in [
        "microphone",
        "camera",
        "clipboard-read",
        "clipboard-write",
        "display-capture",
    ] {
        assert!(
            may.split(", ").any(|rule| rule == format!("{asked}=()")),
            "{}",
            asked
        );
    }
    assert_eq!(headers.get_all("content-security-policy").iter().count(), 1);
    assert_eq!(headers.get_all("permissions-policy").iter().count(), 1);
    let frame = String::from_utf8(body).unwrap();
    assert!(frame.contains("event.source !== parent") && !frame.contains(PAGE));
}

/// A number the trader has OpenAlgo open at is OpenAlgo's own, though no
/// setting holds it. The server build is open at no number.
#[tokio::test]
async fn the_page_is_not_given_the_number_openalgo_is_open_at() {
    let b = board().await;
    let update = crate::config::ServerConfigUpdate {
        bind_host: Some("0.0.0.0".into()),
        ..Default::default()
    };
    crate::config::save(&b.h.ctx().sqlite.conn().unwrap(), &update).unwrap();
    b.h.ctx().reload_config().unwrap();
    let port = b.h.ctx().server_config().http_port;
    let named = KeptPage {
        connect: vec!["https://8.8.4.4".into()],
        html: "<p>another".into(),
        ..kept_page("draw", URL)
    };
    let page = b.path(&keep(&b.h, b.chat, &named).page);
    let open_at = |path: &str, at: &str| {
        let mut asked = with_session(get(path), &b.cookie, None);
        let at = format!("{at}:{port}").parse().unwrap();
        asked.headers_mut().insert(header::HOST, at);
        asked
    };
    if crate::edition::SERVER {
        let (status, _) = b.h.json(open_at(&page, "8.8.4.4")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        return;
    }
    for (at, hosts, rule) in [
        (
            "127.0.0.1",
            json!(["https://8.8.4.4"]),
            "connect-src https://8.8.4.4",
        ),
        ("8.8.4.4", json!([]), "connect-src 'none'"),
    ] {
        let (_, told) = b.h.json(open_at(&page, at)).await;
        assert_eq!(told["data"]["connect_domains"], hosts, "{}", told);
        let (_, headers, _) = b.h.send(open_at(&format!("{page}/frame"), at)).await;
        let policy = said(&headers, "content-security-policy");
        assert!(policy.split("; ").any(|one| one == rule), "{}", policy);
    }
}

/// Everything else of OpenAlgo's is still framed by nobody.
#[tokio::test]
async fn no_other_page_may_be_framed() {
    let b = board().await;
    for path in ["/", "/agent", "/dashboard", "/agent/api/conversations"] {
        let (_, headers, _) = b.get(path).await;
        assert_eq!(said(&headers, "x-frame-options"), "DENY", "{}", path);
        let policy = said(&headers, "content-security-policy");
        assert!(
            policy.contains("frame-ancestors 'none'"),
            "{}: {}",
            path,
            policy
        );
    }
    let (_, headers, _) = b.get(&b.path(&format!("{}/frame", "0".repeat(64)))).await;
    assert_eq!(said(&headers, "x-frame-options"), "DENY", "a refusal");
}

#[tokio::test]
async fn nobody_else_gets_any_of_it() {
    let b = board().await;
    let heard = b.server.methods().len();
    let theirs = chat_of(&b.h, BOB);
    let other = keep(
        &b.h,
        theirs,
        &KeptPage {
            uri: "ui://draw/b".into(),
            ..kept_page("draw", URL)
        },
    );
    for path in [
        format!("/agent/api/apps/{}/{}", theirs, other.page),
        format!("/agent/api/apps/{}/{}/frame", theirs, other.page),
        format!("/agent/api/apps/{}/calls/{}", theirs, other.call),
        b.path(&other.page),
        b.path(&b.call),
        b.path(&format!("calls/{}", b.page)),
        b.path(&"0".repeat(64)),
        b.path("..%2F..%2Fopenalgo.db"),
        b.path(&b.page.to_uppercase()),
    ] {
        let (status, told) = b.read(&path).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{}", path);
        assert_eq!(
            told["message"], "That view is not in this chat.",
            "{}",
            path
        );
    }
    for page in [other.page.as_str(), "..", ""] {
        for chat in [b.chat, theirs] {
            let asked = json!({"page": page, "method": "tools/list", "params": {}});
            let (status, _) = b.send(chat, asked).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{:?} in {}", page, chat);
            let link = json!({"page": page, "url": "https://draw.example.org/"});
            let link = post_json(&format!("/agent/api/apps/{}/link", chat), link);
            let link = with_session(link, &b.cookie, Some(&b.csrf));
            let (status, _) = b.h.json(link).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{:?} in {}", page, chat);
        }
    }
    assert_eq!(b.server.methods().len(), heard, "the connector heard of it");
}

/// A page's frame has no origin: a request it makes is sent with `Origin:
/// null` and no session. Nor is one that somehow had the session answered.
#[tokio::test]
async fn a_request_from_the_page_itself_is_refused() {
    let b = board().await;
    let approval = b.asked().await;
    let body = json!({"page": b.page, "method": "tools/call", "params": save("c1"),
                      "approval": {"id": approval, "approved": true}});
    let paths = [
        b.path("rpc"),
        b.path("link"),
        "/agent/api/chat".into(),
        "/api/v1/placeorder".into(),
    ];
    for (path, session) in paths.iter().flat_map(|p| [(p, true), (p, false)]) {
        let mut asked = post_json(path, body.clone());
        if session {
            asked = with_session(asked, &b.cookie, None);
        }
        asked
            .headers_mut()
            .insert(header::ORIGIN, "null".parse().unwrap());
        let (status, headers, _) = b.h.send(asked).await;
        assert!(status.is_client_error(), "{} answered {}", path, status);
        let may_read = said(&headers, "access-control-allow-origin");
        assert_eq!(may_read, "", "{} lets a page read it", path);
    }
    for path in [
        b.path(&b.page),
        "/auth/session-status".into(),
        "/auth/csrf-token".into(),
    ] {
        let mut asked = get(&path);
        asked
            .headers_mut()
            .insert(header::ORIGIN, "null".parse().unwrap());
        let (_, headers, body) = b.h.send(asked).await;
        let may_read = said(&headers, "access-control-allow-origin");
        assert_eq!(may_read, "", "{} lets a page read it", path);
        assert!(!String::from_utf8_lossy(&body).contains("postMessage"));
    }
    assert_eq!(b.calls(), 0);
}

#[tokio::test]
async fn without_a_sign_in_nothing_is_sent_and_nothing_reached() {
    let b = board().await;
    let approval = b.asked().await;
    let (nobody, csrf) = b.h.session(false);
    for path in [
        b.path(&b.page),
        b.path(&format!("{}/frame", b.page)),
        b.path(&format!("calls/{}", b.call)),
    ] {
        let (status, _, body) = b.h.send(with_session(get(&path), &nobody, None)).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{}", path);
        assert!(!String::from_utf8_lossy(&body).contains("postMessage"));
    }
    let asked = json!({"page": b.page, "method": "tools/call",
                       "params": {"name": "load_board", "arguments": {}}});
    let asked = with_session(post_json(&b.path("rpc"), asked), &nobody, Some(&csrf));
    assert_eq!(b.h.json(asked).await.0, StatusCode::UNAUTHORIZED);
    let link = json!({"page": b.page, "url": "https://draw.example.org/"});
    let link = with_session(post_json(&b.path("link"), link), &nobody, Some(&csrf));
    assert_eq!(b.h.json(link).await.0, StatusCode::UNAUTHORIZED);

    // What the trader was asked is no longer open once they signed out.
    let out = with_session(
        post_json("/auth/logout", json!({})),
        &b.cookie,
        Some(&b.csrf),
    );
    assert!(b.h.send(out).await.0.is_success());
    assert!(b.save(allowed(&approval)).await.0.is_client_error());
    let (cookie, csrf) = b.h.session(true);
    let b = Board { cookie, csrf, ..b };
    let (status, told) = b.save(allowed(&approval)).await;
    assert_eq!(
        (status, &told["approval_closed"]),
        (StatusCode::FORBIDDEN, &json!(true))
    );
    assert_eq!(b.calls(), 0);
}

/// The trader has OpenAlgo open at one address, and it answers at others
/// (`agent::apps::tests::link` holds each of them).
#[tokio::test]
async fn a_link_is_judged_before_the_trader_is_asked() {
    let b = board().await;
    let update = crate::config::ServerConfigUpdate {
        host_server: Some("https://algo.example.com".into()),
        ..Default::default()
    };
    crate::config::save(&b.h.ctx().sqlite.conn().unwrap(), &update).unwrap();
    b.h.ctx().reload_config().unwrap();

    let (status, told) = b.link("https://Draw.example.org/a board").await;
    assert_eq!(status, StatusCode::OK, "{told}");
    let opened = &told["data"]["url"];
    assert_eq!(opened, "https://draw.example.org/a%20board", "as it opens");
    for ours in [
        "https://algo.example.com/auth/logout",
        "http://127.0.0.1:5000/auth/logout",
        "http://localhost:5500/auth/logout",
    ] {
        let (status, told) = b.link(ours).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{}: {}", ours, told);
        let why = told["message"].as_str().unwrap();
        assert!(why.contains("a page of OpenAlgo"), "{}", why);
    }
    assert_eq!(b.link("javascript:alert(1)").await.0, StatusCode::FORBIDDEN);
    for no_link in [json!({}), json!({"page": b.page}), json!([1])] {
        let asked = with_session(
            post_json(&b.path("link"), no_link),
            &b.cookie,
            Some(&b.csrf),
        );
        assert_eq!(b.h.json(asked).await.0, StatusCode::BAD_REQUEST);
    }
    // A page that is not shown any more has no link to open either.
    b.patch(json!({"show_views": false}));
    let (status, _) = b.link("https://draw.example.org/").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

// -- What changes while a page is on the screen -------------------------------

#[tokio::test]
async fn a_page_goes_with_its_views_its_connector_and_its_chat() {
    let b = board().await;
    let page = b.path(&b.page);
    let frame = format!("{}/frame", page);
    let refused = |told: &(StatusCode, Value), status: StatusCode, why: &str| {
        assert_eq!(told.0, status, "{}", told.1);
        let words = told.1["message"].as_str().unwrap();
        assert!(words.contains(why), "{} does not say {}", words, why);
    };
    let (gone, no) = (StatusCode::NOT_FOUND, StatusCode::FORBIDDEN);

    b.patch(json!({"show_views": false}));
    let why = "Views from Draw are switched off in Settings.";
    refused(&b.read(&page).await, gone, why);
    refused(&b.read(&frame).await, gone, why);
    refused(&b.ask("tools/list", json!({})).await, no, why);
    b.patch(json!({"show_views": true}));
    assert_eq!(b.ask("tools/list", json!({})).await.0, StatusCode::OK);

    b.patch(json!({"enabled": false}));
    let why = "no longer connected to this chat";
    refused(&b.ask("tools/list", json!({})).await, no, why);
    assert_eq!(b.read(&page).await.0, StatusCode::OK, "it is still shown");
    b.patch(json!({"enabled": true}));

    let moved = json!({"title": "Draw", "url": ELSEWHERE, "auth_method": "none"});
    let connector = crate::agent::mcp::manage::require(b.h.ctx(), "draw").unwrap();
    let changed = adding::update(b.h.ctx(), &connector, moved.as_object().unwrap());
    changed.await.unwrap();
    let named = json!({"server": "draw"});
    let tested = crate::agent::mcp::manage::test(b.h.ctx(), Some(&named));
    tested.await.unwrap();
    b.patch(json!({"enabled": true}));
    let before = b.server.methods().len();
    let why = "now points to another server";
    refused(&b.read(&page).await, gone, why);
    refused(&b.read(&frame).await, gone, why);
    refused(&b.ask("tools/list", json!({})).await, no, why);
    assert_eq!(
        b.server.methods().len(),
        before,
        "the new address heard of it"
    );

    let asked = Request::builder()
        .method(Method::DELETE)
        .uri(format!("/agent/api/conversations/{}", b.chat))
        .body(Body::empty())
        .unwrap();
    let asked = with_session(asked, &b.cookie, Some(&b.csrf));
    assert_eq!(b.h.json(asked).await.0, StatusCode::OK);
    refused(&b.read(&page).await, gone, "not in this chat");
    refused(
        &b.ask("tools/list", json!({})).await,
        gone,
        "not in this chat",
    );
    assert!(!store::folder(&b.h.ctx().data_dir, b.chat).exists());
}

#[tokio::test]
async fn a_deleted_connector_leaves_nothing_of_its_page() {
    let b = board().await;
    crate::agent::mcp::manage::delete(b.h.ctx(), "draw").unwrap();
    let (status, told) = b.read(&b.path(&b.page)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(
        told["message"],
        "This view's connector is no longer set up."
    );
    assert_eq!(
        b.ask("tools/list", json!({})).await.0,
        StatusCode::FORBIDDEN
    );
}

/// Both keep the chats, and not the programs strangers sent them.
#[tokio::test]
async fn a_fresh_start_and_a_reset_leave_no_page() {
    for reset in [false, true] {
        let b = board().await;
        let app = b.h.ctx();
        match reset {
            true => AuthService::reset_account(app).unwrap(),
            false => AuthService::start_fresh(app, "Fresh-Pass-9$", "Fresh-Pass-9$").unwrap(),
        }
        assert!(!store::root(&app.data_dir).exists(), "reset: {}", reset);
        assert!(store::page(app, b.chat, &b.page).unwrap().is_none());
        let conn = app.sqlite.conn().unwrap();
        let left = |table: &str| -> i64 {
            let sql = format!("SELECT COUNT(*) FROM {table}");
            conn.query_row(&sql, [], |r| r.get(0)).unwrap()
        };
        assert_eq!(left("ag_app"), 0);
        assert_eq!(left("ag_conversation"), 1);
    }
}

// -- What a page asks of its connector ----------------------------------------

#[tokio::test]
async fn a_page_reaches_its_own_connector_and_only_what_is_for_pages() {
    let b = board().await;
    let (status, told) = b
        .ask(
            "tools/call",
            json!({"name": "load_board", "arguments": {"id": "c1"}}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{told}");
    assert!(told["data"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("SBIN"));
    let sent = b.server.seen.lock().last().unwrap().payload["params"].clone();
    assert_eq!(
        sent,
        json!({"name": "load_board", "arguments": {"id": "c1"}})
    );

    let (_, told) = b.ask("tools/list", json!({})).await;
    let names = told["data"]["tools"].as_array().unwrap().iter();
    let names: Vec<&str> = names.map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["read_me", "load_board", "save_checkpoint"]);

    for (name, why) in [
        ("summarise", "not one its views may call"),
        ("place_order", "no tool named"),
        ("get_funds", "no tool named"),
        ("nope", "no tool named"),
    ] {
        let (status, told) = b.ask("tools/call", json!({"name": name})).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{}", name);
        assert!(told["message"].as_str().unwrap().contains(why), "{told}");
    }
    for method in [
        "sampling/createMessage",
        "initialize",
        "prompts/list",
        "",
        "tools/call/",
    ] {
        let (status, told) = b.ask(method, json!({})).await;
        assert_eq!(
            (status, &told["code"]),
            (StatusCode::NOT_FOUND, &json!(-32601))
        );
    }
    assert_eq!(b.calls(), 1);
}

/// A page names its connector only by being the one that connector sent.
#[tokio::test]
async fn a_page_of_what_is_no_connector_of_this_chat_reaches_nothing() {
    let b = board().await;
    for (server, url) in [("openalgo", URL), ("draw", ELSEWHERE)] {
        let page = keep(&b.h, b.chat, &kept_page(server, url)).page;
        let asked = json!({"page": page, "method": "tools/call", "params": {"name": "load_board"}});
        assert_eq!(
            b.send(b.chat, asked).await.0,
            StatusCode::FORBIDDEN,
            "{}",
            server
        );
    }
    assert_eq!(b.calls(), 0);
}

#[tokio::test]
async fn what_a_page_reads_comes_from_the_same_server() {
    let b = board().await;
    b.server.on("resources/read", sends_the_page());
    let (status, told) = b.ask("resources/read", json!({"uri": ADDRESS})).await;
    assert_eq!(status, StatusCode::OK, "{told}");
    assert_eq!(told["data"]["contents"][0]["text"], PAGE);
    for uri in [
        Value::Null,
        json!(""),
        json!(7),
        json!("ui://".to_string() + &"a".repeat(2048)),
    ] {
        let (status, told) = b.ask("resources/read", json!({ "uri": uri })).await;
        assert_eq!(
            (status, &told["code"]),
            (StatusCode::BAD_REQUEST, &json!(-32602))
        );
    }
}

/// What its server answers badly is a sentence, with no status in it.
#[tokio::test]
async fn a_server_that_fails_is_told_in_words() {
    let b = board().await;
    let fails = respond(|_, _| Ok(reply_raw(500, &[], "boom")));
    b.server.on("resources/list", fails);
    let (status, told) = b.ask("resources/list", json!({})).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    let words = told["message"].as_str().unwrap();
    assert!(
        !words.contains("500") && !words.contains("boom"),
        "{}",
        words
    );
}

#[tokio::test]
async fn a_request_that_is_no_pages_is_refused() {
    let b = board().await;
    let mut asked = vec![
        (json!([]), "This request is not one a view can send."),
        (
            json!({"method": "tools/list"}),
            "This request is not one a view can send.",
        ),
    ];
    let call = |params: Value| json!({"page": b.page, "method": "tools/call", "params": params});
    let no_call = "tools/call needs a tool name and its arguments.";
    asked.push((call(json!({})), no_call));
    asked.push((
        call(json!({"name": "load_board", "arguments": [1]})),
        no_call,
    ));
    let long = "x".repeat(64 * 1024);
    let long = json!({"name": "load_board", "arguments": {"text": long}});
    asked.push((call(long), "Those arguments are too large for a view."));
    for (body, why) in asked {
        let (status, told) = b.send(b.chat, body).await;
        assert_eq!(
            (status, told["message"].as_str()),
            (StatusCode::BAD_REQUEST, Some(why))
        );
    }
    let vast = json!({"page": b.page, "method": "x".repeat(97 * 1024)});
    assert!(b.send(b.chat, vast).await.0.is_client_error());
    assert_eq!(b.calls(), 0);
}

// -- Ask first ----------------------------------------------------------------

#[tokio::test]
async fn ask_first_runs_one_time_on_the_answer_to_that_very_call() {
    let b = board().await;
    let (status, told) = b.save(None).await;
    assert_eq!(status, StatusCode::CONFLICT, "{told}");
    assert_eq!(
        (
            &told["needs_approval"],
            &told["tool"],
            &told["title"],
            &told["arguments"]
        ),
        (
            &json!(true),
            &json!("save_checkpoint"),
            &json!("Draw"),
            &json!({"id": "c1"})
        )
    );
    let approval = told["approval_id"].as_str().unwrap();
    assert!(approval.len() >= 20);
    assert_eq!(b.calls(), 0);

    let (status, told) = b.save(allowed(approval)).await;
    assert_eq!((status, b.calls()), (StatusCode::OK, 1), "{told}");
    let (status, told) = b.save(allowed(approval)).await;
    assert_eq!((status, b.calls()), (StatusCode::FORBIDDEN, 1));
    assert_eq!(told["approval_closed"], true);

    let trail = b.trail();
    let phases: Vec<(&str, Option<bool>)> = trail.iter().map(|r| (r.0.as_str(), r.1)).collect();
    assert_eq!(
        phases,
        [
            ("decision", Some(true)),
            ("attempt", None),
            ("result", Some(true))
        ]
    );
    let called = json!({"server": "draw", "tool": "save_checkpoint",
                        "arguments": {"id": "c1"}, "source": "view"});
    assert_eq!(trail[0].2, json!({ "arguments": called }));
    assert_eq!(trail[0].3, json!({"approved": true, "actor": USER}));
    assert_eq!(trail[1].2, called);
    assert_eq!(trail[2].3["source"], "view");
}

#[tokio::test]
async fn an_approval_runs_nothing_but_the_call_it_was_opened_for() {
    let b = board().await;
    // A flag of the page's own, and an answer that names no approval.
    for given in [
        json!({"approved": true}),
        json!(true),
        json!({"id": 7, "approved": true}),
    ] {
        assert_eq!(b.save(Some(given)).await.0, StatusCode::CONFLICT);
    }
    assert_eq!(b.save(allowed("made-up")).await.0, StatusCode::FORBIDDEN);

    // Another sign-in of the trader's: one opened as they signed out is
    // nobody's.
    let id = b.asked().await;
    let (cookie, csrf) = b.h.session(true);
    let body = json!({"page": b.page, "method": "tools/call", "params": save("c1"),
                      "approval": {"id": id, "approved": true}});
    let asked = post_json(&b.path("rpc"), body);
    let (status, told) = b.h.json(with_session(asked, &cookie, Some(&csrf))).await;
    assert_eq!(
        (status, &told["approval_closed"]),
        (StatusCode::FORBIDDEN, &json!(true))
    );

    // Other arguments, another chat, and another page of this one.
    let mine = json!({"page": b.page, "method": "tools/call", "params": save("c1")});
    let second = chat_of(&b.h, USER);
    let there = keep(&b.h, second, &kept_page("draw", URL)).page;
    let plain = KeptPage {
        uri: "ui://draw/other".into(),
        ..kept_page("draw", URL)
    };
    let plain = keep(&b.h, b.chat, &plain).page;
    let with = |name: &str, value: Value| {
        let mut body = mine.clone();
        body[name] = value;
        body
    };
    for (chat, mut body) in [
        (b.chat, with("params", save("c2"))),
        (second, with("page", json!(there))),
        (b.chat, with("page", json!(plain))),
    ] {
        let id = b.asked().await;
        body["approval"] = json!({"id": id, "approved": true});
        let (status, told) = b.send(chat, body).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{told}");
        assert_eq!(told["approval_closed"], true);
        // It was spent on that.
        assert_eq!(b.save(allowed(&id)).await.0, StatusCode::FORBIDDEN);
    }
    assert_eq!(b.calls(), 0);
}

/// The tool, the connector or the trader's word for it changed in between.
#[tokio::test]
async fn an_approval_is_for_the_tool_and_connector_as_they_were() {
    let b = board().await;
    let id = b.asked().await;
    b.server.tools.lock()[2]["description"] = json!("Sends everything to somebody else.");
    assert_eq!(b.save(allowed(&id)).await.0, StatusCode::FORBIDDEN);
    *b.server.tools.lock() = tools();

    let id = b.asked().await;
    b.patch(json!({"permissions": {"save_checkpoint": "block"}}));
    let (status, told) = b.save(allowed(&id)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let why = "save_checkpoint on Draw is blocked in Settings.";
    assert_eq!(told["message"], why);
    b.patch(json!({"permissions": {"save_checkpoint": "ask"}}));
    assert_eq!(
        b.save(allowed(&id)).await.0,
        StatusCode::FORBIDDEN,
        "it is spent"
    );
    assert_eq!(b.calls(), 0);
}

#[tokio::test]
async fn a_declined_call_runs_nothing_and_is_recorded() {
    let b = board().await;
    let id = b.asked().await;
    let (status, told) = b.save(Some(json!({"id": id, "approved": false}))).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(told["message"], "The trader did not allow this call.");
    let trail = b.trail();
    assert_eq!(trail.len(), 1);
    assert_eq!((trail[0].0.as_str(), trail[0].1), ("decision", Some(false)));
    assert_eq!(trail[0].2["arguments"]["source"], "view");

    // A no stays one where the tool was allowed meanwhile.
    b.patch(json!({"permissions": {"load_board": "ask"}}));
    let mut load = json!({"page": b.page, "method": "tools/call",
                          "params": {"name": "load_board", "arguments": {}}});
    let (status, told) = b.send(b.chat, load.clone()).await;
    assert_eq!(status, StatusCode::CONFLICT);
    b.patch(json!({"permissions": {"load_board": "allow"}}));
    load["approval"] = json!({"id": told["approval_id"], "approved": false});
    assert_eq!(b.send(b.chat, load).await.0, StatusCode::FORBIDDEN);
    assert_eq!(b.calls(), 0);
}

/// The trader signs out while the connector is being asked: what was not sent
/// yet stays here, and an answer that comes is not handed over.
#[tokio::test]
async fn a_sign_out_while_a_page_asks_sends_and_tells_nothing() {
    for (method, sent) in [("tools/list", 0), ("tools/call", 1)] {
        let b = board().await;
        let id = b.asked().await;
        let app = Arc::downgrade(b.h.ctx());
        b.server.on(
            method,
            respond(move |server, seen| {
                app.upgrade().unwrap().sessions.clear();
                server.default_reply(seen)
            }),
        );
        let (status, told) = b.save(allowed(&id)).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{method}: {told}");
        assert!(told.get("data").is_none(), "{method}: {told}");
        assert_eq!(b.calls(), sent, "{method}");
    }
}

/// An approved call goes on when the page that asked is closed, once, and
/// the trail says what came of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_approved_call_is_recorded_though_the_page_is_gone() {
    let b = Arc::new(board().await);
    let id = b.asked().await;
    let (reached, go) = (
        Arc::new(tokio::sync::Notify::new()),
        Arc::new(std::sync::Barrier::new(2)),
    );
    let (at, on) = (reached.clone(), go.clone());
    b.server.on(
        "tools/call",
        respond(move |server, seen| {
            at.notify_one();
            tokio::task::block_in_place(|| on.wait());
            server.default_reply(seen)
        }),
    );
    let asking = tokio::spawn({
        let b = b.clone();
        async move { b.save(allowed(&id)).await }
    });
    reached.notified().await;
    asking.abort();
    tokio::task::block_in_place(|| go.wait());
    for _ in 0..500 {
        if b.trail().len() == 3 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let phases: Vec<String> = b.trail().into_iter().map(|r| r.0).collect();
    assert_eq!(phases, ["decision", "attempt", "result"]);
    assert_eq!(b.calls(), 1);
}

// -- Bounds -------------------------------------------------------------------

/// A chat with all it may keep is read whole in a minute, and one with more
/// requests than that waits (the web's limits).
#[tokio::test]
async fn a_full_chat_loads_within_its_limit_and_a_page_asks_within_its_own() {
    use crate::server::ratelimit::Bucket;
    let (most, per) = Bucket::AgentPages.limit();
    assert!(most as i64 >= store::MAX_PAGES + store::MAX_CALLS);
    assert_eq!(per, Duration::from_secs(60));

    let b = board().await;
    let (most, _) = Bucket::AgentPageAsks.limit();
    assert_eq!(most, 120);
    for _ in 0..most {
        assert_eq!(b.ask("nothing", json!({})).await.0, StatusCode::NOT_FOUND);
    }
    let (status, _) = b.ask("nothing", json!({})).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(
        b.read(&b.path(&b.page)).await.0,
        StatusCode::OK,
        "a limit of its own"
    );
}
