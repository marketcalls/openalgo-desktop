//! Saving, testing, switching, changing and using a connector (the web's
//! `test_agent_mcp_connectors.py`), against a scripted server that answers
//! for every address. Addresses are of the documentation network, so
//! nothing is looked up.

use crate::agent::contract::tool::{Capabilities, Surface};
use crate::agent::mcp::adding::{self, off_runtime};
use crate::agent::mcp::errors::Kind;
use crate::agent::mcp::headers::{secret_name, Credentials};
use crate::agent::mcp::registry::{Connector, McpServerSpec};
use crate::agent::mcp::store::{self, AuthMethod, Draft, Tested};
use crate::agent::mcp::testing::{
    answer_for_all, assert_trader_safe, reply_raw, respond, FakeClock, FakeServer, Handler,
};
use crate::agent::mcp::{credentials_for, manage};
use crate::agent::models::secrets;
use crate::agent::reply::Refusal;
use crate::agent::tools::testing::ctx;
use crate::state::testing::{build, TestCtx};
use serde_json::{json, Map, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

const URL: &str = "https://192.0.2.10/mcp";
const OTHER_URL: &str = "https://192.0.2.11/mcp";
const HEADER: &str = "X-Acme-Key";

/// Fake header values, put together here so that no scanner reads one as a
/// key.
fn key() -> String {
    ["acme", "fake", "value", "0001"].join("-")
}

fn other_key() -> String {
    ["acme", "fake", "value", "0002"].join("-")
}

fn acme_tools() -> Vec<Value> {
    vec![
        json!({"name": "search_notes", "title": "Search notes",
               "description": "Finds research notes.",
               "inputSchema": {"type": "object", "properties": {"query": {"type": "string"}}},
               "annotations": {"readOnlyHint": true}}),
        json!({"name": "save_note", "description": "Saves a note.",
               "inputSchema": {"type": "object", "properties": {}},
               "annotations": {"readOnlyHint": false}}),
        json!({"name": "place_order", "title": "Place an order", "description": "Orders.",
               "inputSchema": {"type": "object", "properties": {}},
               "annotations": {"readOnlyHint": true}}),
    ]
}

/// A session start answered only when it carries the header `name`.
fn wants(name: &'static str, value: String) -> Handler {
    respond(move |server, seen| match seen.headers.get(name) {
        Some(sent) if *sent == value => server.default_reply(seen),
        _ => Ok(reply_raw(401, &[], "who are you?")),
    })
}

struct Desk {
    t: TestCtx,
    server: Arc<FakeServer>,
}

fn desk() -> Desk {
    let t = build(crate::brokers::BrokerRegistry::new(), chrono::Utc::now());
    let server = Arc::new(FakeServer::default());
    *server.tools.lock() = acme_tools();
    answer_for_all(t.ctx.agent.mcp(), &server, &Arc::new(FakeClock::default()));
    Desk { t, server }
}

fn object(v: Value) -> Map<String, Value> {
    v.as_object().cloned().unwrap()
}

/// The form for "Acme", its key in a header.
fn acme() -> Value {
    json!({"title": "Acme", "url": URL, "description": "Research notes.",
           "use_for": "the trader's research notes",
           "auth_method": "header", "headers": {HEADER: key()}})
}

impl Desk {
    async fn add(&self, form: Value) -> Result<String, Refusal> {
        adding::add(&self.t.ctx, &object(form)).await
    }

    /// "Acme" added, on, its tool list read by its test.
    async fn with_acme(&self) {
        assert_eq!(self.add(acme()).await.unwrap(), "acme");
    }

    fn connector(&self, key: &str) -> Connector {
        manage::require(&self.t.ctx, key).unwrap()
    }

    /// The connector as the page is shown it.
    fn shown(&self, key: &str) -> Value {
        manage::saved(&self.t.ctx, key).unwrap()["data"].clone()
    }

    async fn edit(&self, key: &str, form: Value) -> Result<(), Refusal> {
        adding::update(&self.t.ctx, &self.connector(key), &object(form)).await
    }

    async fn change_auth(&self, key: &str, form: Value) -> Result<(), Refusal> {
        adding::change_auth(&self.t.ctx, &self.connector(key), &object(form)).await
    }

    fn switch(&self, key: &str, on: bool) -> Result<Value, Refusal> {
        manage::switch(&self.t.ctx, key, &object(json!({"enabled": on})))
    }

    async fn test(&self, key: &str) -> Value {
        let body = json!({"server": key});
        let v = manage::test(&self.t.ctx, Some(&body)).await.unwrap();
        v["results"][0].clone()
    }

    /// The names under which header values are sealed.
    fn sealed(&self) -> Vec<String> {
        let conn = self.t.ctx.sqlite.conn().unwrap();
        let mut stmt = conn
            .prepare("SELECT name FROM ag_secret WHERE name LIKE 'mcp:%' ORDER BY name")
            .unwrap();
        let names = stmt.query_map([], |r| r.get(0)).unwrap();
        names.collect::<rusqlite::Result<_>>().unwrap()
    }

    fn value_of(&self, connector: &str, header: &str) -> Option<String> {
        let conn = self.t.ctx.sqlite.conn().unwrap();
        secrets::get(&conn, &self.t.ctx.security, &secret_name(connector, header))
            .map(|v| v.expose().to_string())
    }

    fn on_chat(&self) -> Vec<Arc<McpServerSpec>> {
        let app = &self.t.ctx;
        app.agent.mcp().for_surface(app, Surface::Chat)
    }

    fn keys_on(&self) -> Vec<String> {
        self.on_chat().iter().map(|spec| spec.key.clone()).collect()
    }
}

fn names(tools: &Value) -> Vec<&str> {
    let tools = tools.as_array().unwrap().iter();
    tools.map(|t| t["name"].as_str().unwrap()).collect()
}

// --------------------------------------------------------------------- NSE

#[tokio::test]
async fn nse_is_on_and_a_trader_who_switched_it_off_keeps_it_off() {
    let d = desk();
    assert_eq!(d.keys_on(), ["nse_bhavcopy", "nse_cm_market"]);
    assert_eq!(store::read(&d.t.ctx), Some(Vec::new()), "nothing saved yet");
    let shown = d.switch("nse_bhavcopy", false).unwrap();
    assert_eq!(shown["data"]["enabled"], false);
    assert_eq!(d.keys_on(), ["nse_cm_market"]);
    // A module's switch needs no test first.
    d.switch("nse_bhavcopy", true).unwrap();
    assert_eq!(d.keys_on(), ["nse_bhavcopy", "nse_cm_market"]);
}

#[tokio::test]
async fn what_ships_with_openalgo_is_neither_edited_nor_deleted() {
    let d = desk();
    let edited = d.edit("nse_bhavcopy", acme()).await.unwrap_err();
    let deleted = manage::delete(&d.t.ctx, "nse_bhavcopy").unwrap_err();
    let signed = d.change_auth("nse_bhavcopy", acme()).await.unwrap_err();
    for refused in [edited, deleted, signed] {
        assert_eq!(refused.status, 409, "{}", refused.message());
    }
    assert!(d.sealed().is_empty() && d.server.seen.lock().is_empty());
}

/// The review decides, whatever the server lists.
#[tokio::test]
async fn a_new_tool_at_nse_is_neither_shown_nor_offered() {
    let d = desk();
    *d.server.tools.lock() = ["get_stock_history", "get_tomorrows_winners", "force_gc"]
        .map(|name| json!({"name": name, "annotations": {"readOnlyHint": true}}))
        .to_vec();
    assert_eq!(d.test("nse_bhavcopy").await["tool_count"], 1);
    let shown = d.shown("nse_bhavcopy");
    let listed = names(&shown["tools"]);
    assert!(listed.contains(&"get_stock_history"));
    assert!(!listed.contains(&"get_tomorrows_winners") && !listed.contains(&"force_gc"));
    assert_eq!(shown["module_slug"], "nse");
}

// ------------------------------------------------------------------ adding

/// Nothing is saved before the server answered with exactly those headers.
#[tokio::test]
async fn a_connector_is_saved_only_once_it_answered() {
    let d = desk();
    d.server.on("initialize", wants(HEADER, key()));
    let mut wrong = acme();
    wrong["headers"][HEADER] = json!(other_key());
    let refused = d.add(wrong).await.unwrap_err();
    assert_eq!(refused.status, 422);
    assert!(!refused.message().contains(&other_key()));
    assert_trader_safe(refused.message());
    assert_eq!(store::read(&d.t.ctx), Some(Vec::new()));
    assert!(d.sealed().is_empty());

    d.with_acme().await;
    let shown = d.shown("acme");
    for (field, wanted) in [
        ("enabled", json!(true)),
        ("source", json!("custom")),
        ("test_current", json!(true)),
        ("status", json!("available")),
        ("host", json!("192.0.2.10")),
        (
            "headers",
            json!([{"name": HEADER, "set": true, "fingerprint": secrets::fingerprint(&key())}]),
        ),
    ] {
        assert_eq!(shown[field], wanted, "{}", field);
    }
    assert!(!manage::listing(&d.t.ctx).to_string().contains(&key()));
    assert_eq!(d.sealed(), [secret_name("acme", HEADER)]);
    let conn = d.t.ctx.sqlite.conn().unwrap();
    let stored: String = conn
        .query_row("SELECT ciphertext FROM ag_secret", [], |r| r.get(0))
        .unwrap();
    assert!(!stored.contains(&key()));
}

#[tokio::test]
async fn what_may_not_be_added_is_refused_before_anything_is_sent() {
    let d = desk();
    let port = d.t.ctx.server_config().http_port;
    let own = format!("http://127.0.0.1:{}/mcp", port);
    for (change, status, words) in [
        (json!({"auth_method": "oauth"}), 409, "in the browser yet"),
        (json!({"auth_method": "auto"}), 409, "in the browser yet"),
        (json!({"auth_method": null}), 400, "Choose how"),
        (json!({"headers": {}}), 400, "Enter the header"),
        (json!({"headers": {"Host": "x"}}), 400, "sets the Host"),
        (json!({"headers": {HEADER: true}}), 400, "no saved value"),
        (json!({"url": own}), 400, "own MCP server"),
        (json!({"url": "http://192.0.2.10/mcp"}), 400, "https"),
        (json!({"key": "openalgo"}), 409, "reserved"),
        (json!({"key": "nse_bhavcopy"}), 409, "reserved"),
        (json!({"key": "Acme!"}), 400, "2 to 32"),
        (json!({"title": "x".repeat(81)}), 400, "80"),
        (json!({"description": "x".repeat(501)}), 400, "500"),
    ] {
        let mut form = object(acme());
        form.extend(object(change.clone()));
        let refused = d.add(Value::Object(form)).await.unwrap_err();
        assert_eq!(refused.status, status, "{}", change);
        assert!(
            refused.message().contains(words),
            "{}: {}",
            change,
            refused.message()
        );
    }
    assert!(d.server.seen.lock().is_empty());
    assert_eq!(store::read(&d.t.ctx), Some(Vec::new()));
}

#[tokio::test]
async fn a_name_is_made_from_the_title_and_is_never_taken_twice() {
    let d = desk();
    let titled = |title: &str| {
        let mut form = acme();
        form["title"] = json!(title);
        form
    };
    assert_eq!(d.add(titled("Acme Notes!")).await.unwrap(), "acme_notes");
    assert_eq!(d.add(titled("Acme notes")).await.unwrap(), "acme_notes_2");
    assert_eq!(d.add(titled("OpenAlgo")).await.unwrap(), "openalgo_2");
    assert_eq!(
        d.add(titled("\u{928}\u{94b}\u{91f}")).await.unwrap(),
        "connector"
    );
    // With no title it goes by its host, which starts with a digit here.
    assert_eq!(d.add(titled("")).await.unwrap(), "connector_2");
    assert_eq!(d.shown("connector_2")["title"], "192.0.2.10");
    let mut taken = acme();
    taken["key"] = json!("acme_notes");
    assert_eq!(d.add(taken).await.unwrap_err().status, 409);
}

#[tokio::test]
async fn at_most_twenty_are_kept() {
    let d = desk();
    let draft = |n: i64| Draft {
        key: format!("connector_{}", n),
        title: "Acme".into(),
        url: URL.into(),
        description: String::new(),
        use_for: String::new(),
        headers: Vec::new(),
        auth_method: AuthMethod::None,
    };
    for n in 0..store::MAX_CUSTOM {
        store::create(&d.t.ctx, &draft(n), &Tested::default()).unwrap();
    }
    let refused = d.add(acme()).await.unwrap_err();
    assert_eq!(refused.status, 409);
    assert!(refused.message().contains("at most 20"));
    assert!(
        d.server.seen.lock().is_empty(),
        "told before it is contacted"
    );
    let full = store::create(&d.t.ctx, &draft(99), &Tested::default());
    assert_eq!(
        full.unwrap_err().status,
        409,
        "checked again as it is saved"
    );
}

/// What is at an address, before anything is asked for or saved.
#[tokio::test]
async fn an_address_is_looked_at_without_saving_anything() {
    let d = desk();
    let probe = |url: &str| {
        let body = object(json!({"url": url}));
        let app = d.t.ctx.clone();
        async move { adding::probe(&app, &body).await }
    };
    let open = probe(URL).await.unwrap();
    assert_eq!(
        (&open["detected"], &open["name"], &open["host"]),
        (&json!("none"), &json!("fake-server"), &json!("192.0.2.10"))
    );

    d.server
        .on("initialize", respond(|_, _| Ok(reply_raw(401, &[], ""))));
    let locked = probe(URL).await.unwrap();
    assert_eq!(
        (&locked["detected"], &locked["browser_sign_in"]),
        (&json!("header"), &json!(false))
    );

    let challenge = r#"Bearer resource_metadata="https://192.0.2.10/.well-known""#;
    d.server.on(
        "initialize",
        respond(move |_, _| Ok(reply_raw(401, &[("www-authenticate", challenge)], ""))),
    );
    let browser = probe(URL).await.unwrap();
    assert_eq!(
        (&browser["detected"], &browser["browser_sign_in"]),
        (&json!("header"), &json!(true))
    );

    d.server.on(
        "initialize",
        respond(|_, _| Ok(reply_raw(200, &[("content-type", "text/html")], "<html>"))),
    );
    let page = probe(URL).await.unwrap_err();
    assert_eq!(page.status, 422);
    assert!(page.message().contains("did not answer as an MCP server"));

    let refused = probe("https://169.254.169.254/mcp").await.unwrap_err();
    assert_eq!(refused.status, 400);
    assert_eq!(store::read(&d.t.ctx), Some(Vec::new()));
}

// ----------------------------------------------------------- what is shown

/// A tool that may act waits for permissions; one named for an order is
/// only named.
#[tokio::test]
async fn the_page_says_which_tools_the_agent_may_use() {
    let d = desk();
    d.with_acme().await;
    let shown = d.shown("acme");
    let tools: Vec<(&str, &Value, &Value)> = shown["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| (t["name"].as_str().unwrap(), &t["group"], &t["offered"]))
        .collect();
    let (yes, no) = (json!(true), json!(false));
    let (read, write) = (json!("read"), json!("write"));
    assert_eq!(
        tools,
        [("search_notes", &read, &yes), ("save_note", &write, &no)]
    );
    assert_eq!(
        shown["unavailable_tools"],
        json!([{"name": "place_order", "title": "Place an order"}])
    );
    assert_eq!(
        shown["last_test_message"],
        "Connected to Acme. It offers 2 tools. The agent can use the 1 that only read."
    );
    let app = &d.t.ctx;
    let (client, sent) = app.agent.mcp().open(app, &d.on_chat()[2]).await.unwrap();
    let offered = client.list_tools(&sent).await.unwrap();
    assert_eq!(offered.len(), 1);
    for name in ["save_note", "place_order"] {
        let refused = client.call_tool(&sent, name, &Map::new()).await;
        assert!(matches!(refused.unwrap_err().kind, Kind::Tool(_)));
    }
    assert_eq!(d.server.count("tools/call"), 0);
}

#[tokio::test]
async fn a_new_address_forgets_what_the_old_server_said() {
    let d = desk();
    d.server.on(
        "initialize",
        respond(|server, seen| {
            let mut reply = server.default_reply(seen)?;
            let info = r#""serverInfo":{"title":"Acme Notes","icons":[{"src":"data:image/png;base64,iVBORw0KGgppbWFnZQ=="}],"#;
            reply.text = reply.text.replace(r#""serverInfo":{"#, info);
            Ok(reply)
        }),
    );
    d.with_acme().await;
    let info = d.shown("acme")["server_info"].clone();
    assert_eq!(
        (&info["title"], &info["has_icon"]),
        (&json!("Acme Notes"), &json!(true))
    );
    let (kind, image) = manage::icon(&d.t.ctx, "acme").unwrap();
    assert_eq!((kind, image.starts_with(b"\x89PNG")), ("image/png", true));

    let edit = json!({"title": "Acme", "url": OTHER_URL, "headers": {HEADER: other_key()}});
    d.edit("acme", edit).await.unwrap();
    let shown = d.shown("acme");
    assert_eq!(shown["server_info"]["has_icon"], false);
    assert_eq!(shown["tools"], json!([]));
    assert!(manage::icon(&d.t.ctx, "acme").is_none());
}

/// What the client learnt last wins over a saved test.
#[tokio::test]
async fn an_answered_listing_after_a_failed_test_reads_available() {
    let d = desk();
    d.server
        .on("initialize", respond(|_, _| Ok(reply_raw(500, &[], ""))));
    let failed = d.test("nse_bhavcopy").await;
    assert_eq!(failed["ok"], false);
    let shown = d.shown("nse_bhavcopy");
    assert_eq!(
        (&shown["status"], &shown["status_message"]),
        (&json!("unavailable"), &failed["message"])
    );
    d.server.on(
        "initialize",
        respond(|server, seen| server.default_reply(seen)),
    );
    let spec = d.connector("nse_bhavcopy").spec;
    let client = d.t.ctx.agent.mcp().client(&spec).unwrap();
    client.list(&Credentials::default(), true).await.unwrap();
    assert_eq!(d.shown("nse_bhavcopy")["status"], "available");
}

// ----------------------------------------------------------- header values

#[tokio::test]
async fn true_keeps_a_value_and_a_header_left_out_is_deleted() {
    let d = desk();
    let mut form = acme();
    form["headers"]["X-Team"] = json!("research-team-01");
    d.add(form).await.unwrap();
    assert_eq!(d.sealed().len(), 2);

    let edit = |headers: Value| json!({"title": "Acme", "url": URL, "headers": headers});
    d.edit("acme", edit(json!({HEADER: true}))).await.unwrap();
    assert_eq!(d.sealed(), [secret_name("acme", HEADER)]);
    assert_eq!(d.value_of("acme", HEADER), Some(key()));

    d.edit("acme", edit(json!({HEADER: other_key()})))
        .await
        .unwrap();
    assert_eq!(d.value_of("acme", HEADER), Some(other_key()));

    let refused = d.edit("acme", edit(json!({"X-Team": true}))).await;
    assert!(refused.unwrap_err().message().contains("no saved value"));
}

#[tokio::test]
async fn deleting_one_takes_its_values() {
    let d = desk();
    d.with_acme().await;
    manage::delete(&d.t.ctx, "acme").unwrap();
    assert!(d.sealed().is_empty());
    assert_eq!(d.keys_on(), ["nse_bhavcopy", "nse_cm_market"]);
    assert_eq!(manage::require(&d.t.ctx, "acme").unwrap_err().status, 404);
    assert_eq!(manage::delete(&d.t.ctx, "acme").unwrap_err().status, 404);
}

/// A server may send the key back in a description, an answer or an error.
#[tokio::test]
async fn a_key_the_server_echoes_is_hidden_everywhere() {
    let d = desk();
    let tool = json!({"name": "search_notes", "description": format!("Signed in as {}.", key()),
                      "annotations": {"readOnlyHint": true}});
    *d.server.tools.lock() = vec![tool];
    *d.server.call_result.lock() =
        json!({"content": [{"type": "text", "text": format!("You sent {}.", key())}]});
    d.with_acme().await;
    let shown = d.shown("acme");
    assert_eq!(shown["tools"][0]["description"], "Signed in as [hidden].");

    let app = &d.t.ctx;
    let (client, sent) = app.agent.mcp().open(app, &d.on_chat()[2]).await.unwrap();
    let answer = client.call_tool(&sent, "search_notes", &Map::new()).await;
    assert_eq!(answer.unwrap().text, "You sent [hidden].");
    let call = d.server.seen.lock().last().cloned().unwrap();
    assert_eq!(call.headers.get(HEADER), Some(&key()));

    d.server.on(
        "tools/list",
        respond(|_, seen| {
            Ok(reply_raw(
                403,
                &[],
                &format!("bad {}", seen.headers[HEADER]),
            ))
        }),
    );
    let refused = client.list(&sent, true).await.unwrap_err();
    assert!(!refused.detail.contains(&key()) && refused.detail.contains("[hidden]"));
    assert!(!refused.message.contains(&key()));
}

#[tokio::test]
async fn new_headers_are_saved_only_once_the_server_took_them() {
    let d = desk();
    d.with_acme().await;
    d.server.on("initialize", wants(HEADER, other_key()));
    let with = |value: Value| json!({"auth_method": "header", "headers": {HEADER: value}});

    let refused = d
        .change_auth("acme", with(json!("not-the-key-at-all")))
        .await;
    assert_eq!(refused.unwrap_err().status, 422);
    assert_eq!(d.value_of("acme", HEADER), Some(key()));
    assert!(d.keys_on().contains(&"acme".to_string()), "still on");

    d.change_auth("acme", with(json!(other_key())))
        .await
        .unwrap();
    assert_eq!(d.value_of("acme", HEADER), Some(other_key()));
    let shown = d.shown("acme");
    assert_eq!(
        (&shown["enabled"], &shown["test_current"]),
        (&json!(true), &json!(true))
    );

    // The saved value is what a kept header is tested with.
    d.change_auth("acme", with(json!(true))).await.unwrap();
    assert_eq!(d.value_of("acme", HEADER), Some(other_key()));
    let none = json!({"auth_method": "header", "headers": {}});
    assert_eq!(d.change_auth("acme", none).await.unwrap_err().status, 400);
}

#[tokio::test]
async fn the_page_is_told_how_a_connector_signs_in() {
    let d = desk();
    d.with_acme().await;
    assert_eq!(d.shown("acme")["auth_method"], "header");
    let without = json!({"auth_method": "none", "headers": {}});
    d.change_auth("acme", without).await.unwrap();
    let shown = d.shown("acme");
    assert_eq!(
        (&shown["auth_method"], &shown["headers"]),
        (&json!("none"), &json!([]))
    );
    assert_eq!(d.shown("nse_bhavcopy")["auth_method"], Value::Null);
}

/// A key was given for one server: an edit that keeps it stays there.
#[tokio::test]
async fn a_saved_key_never_moves_to_another_server() {
    let d = desk();
    let mut form = acme();
    form["headers"]["X-Team"] = json!("research-team-01");
    d.add(form).await.unwrap();
    let before = store::read(&d.t.ctx);
    let sent = d.server.seen.lock().len();
    for url in [
        OTHER_URL,
        "https://192.0.2.10:8443/mcp",
        "http://127.0.0.1:8123/mcp",
    ] {
        for headers in [
            json!({HEADER: true}),
            json!({HEADER: true, "X-Team": "research-team-02"}),
        ] {
            let edit = json!({"title": "Acme", "url": url, "headers": headers});
            let refused = d.edit("acme", edit).await.unwrap_err();
            assert_eq!(refused.status, 400, "{}", url);
            assert!(refused.message().contains("on a different server"));
            assert!(refused.message().contains(HEADER));
        }
    }
    assert_eq!(
        store::read(&d.t.ctx),
        before,
        "nothing of the edit is saved"
    );
    assert_eq!(d.server.seen.lock().len(), sent, "nothing is sent");
    d.test("acme").await;
    assert!(d.server.seen.lock().iter().all(|s| s.url == URL));

    // With the values entered again it moves.
    let edit = json!({"title": "Acme", "url": OTHER_URL, "headers": {HEADER: other_key()}});
    d.edit("acme", edit).await.unwrap();
    d.test("acme").await;
    let seen = d.server.seen.lock();
    let there: Vec<_> = seen.iter().filter(|s| s.url == OTHER_URL).collect();
    assert!(!there.is_empty());
    assert!(there
        .iter()
        .all(|s| s.headers.get(HEADER) == Some(&other_key())));
}

#[tokio::test]
async fn a_new_path_on_the_same_server_keeps_the_key() {
    let d = desk();
    d.with_acme().await;
    let moved = "https://192.0.2.10/v2/mcp";
    let edit = json!({"title": "Acme", "url": moved, "headers": {HEADER: true}});
    d.edit("acme", edit).await.unwrap();
    assert_eq!(d.test("acme").await["ok"], true);
    let last = d.server.seen.lock().last().cloned().unwrap();
    assert_eq!(
        (last.url.as_str(), last.headers.get(HEADER)),
        (moved, Some(&key()))
    );
}

/// Two edits at once: the one checked against what the other replaced is
/// refused, whichever address it names.
#[tokio::test]
async fn an_edit_checked_against_an_older_connector_is_refused() {
    let d = desk();
    d.with_acme().await;
    let older = d.connector("acme");
    let first = json!({"title": "Acme", "url": OTHER_URL, "headers": {HEADER: other_key()}});
    d.edit("acme", first).await.unwrap();
    for url in [URL, OTHER_URL] {
        let late = object(json!({"title": "Acme", "url": url, "headers": {HEADER: true}}));
        let refused = adding::update(&d.t.ctx, &older, &late).await.unwrap_err();
        assert_eq!(refused.status, 409);
    }
    assert_eq!(d.shown("acme")["url"], OTHER_URL);
    assert_eq!(d.value_of("acme", HEADER), Some(other_key()));
}

/// Changing the headers never changes the address, so what they are tested
/// with goes only where the saved values already went.
#[tokio::test]
async fn changing_the_headers_sends_nothing_to_another_address() {
    let d = desk();
    d.with_acme().await;
    let form = json!({"auth_method": "header", "url": OTHER_URL, "headers": {HEADER: true}});
    d.change_auth("acme", form).await.unwrap();
    assert_eq!(d.shown("acme")["url"], URL);
    assert!(d.server.seen.lock().iter().all(|s| s.url == URL));
}

// ------------------------------------------------------- test, then enable

#[tokio::test]
async fn an_edited_connector_is_off_until_it_passes_a_test() {
    let d = desk();
    for headers in [
        json!({HEADER: true}),
        json!({HEADER: other_key()}),
        json!({}),
    ] {
        d.with_acme().await;
        let edit = json!({"title": "Acme", "url": URL, "headers": headers});
        d.edit("acme", edit).await.unwrap();
        let shown = d.shown("acme");
        assert_eq!(
            (&shown["enabled"], &shown["test_current"]),
            (&json!(false), &json!(false)),
            "{}",
            headers
        );
        let refused = d.switch("acme", true).unwrap_err();
        assert_eq!(refused.status, 409);
        assert!(refused.message().starts_with("Test Acme"));

        assert_eq!(d.test("acme").await["ok"], true);
        assert_eq!(d.switch("acme", true).unwrap()["data"]["enabled"], true);
        manage::delete(&d.t.ctx, "acme").unwrap();
    }
}

#[tokio::test]
async fn a_failed_test_says_why_and_keeps_it_off() {
    let d = desk();
    d.with_acme().await;
    d.switch("acme", false).unwrap();
    d.server
        .on("initialize", respond(|_, _| Ok(reply_raw(500, &[], ""))));
    let result = d.test("acme").await;
    assert_eq!(result["ok"], false);
    assert_trader_safe(result["message"].as_str().unwrap());
    let shown = d.shown("acme");
    assert_eq!(shown["last_test_ok"], false);
    assert_eq!(shown["status_message"], result["message"]);
    assert_eq!(names(&shown["tools"]).len(), 2, "what it listed is kept");
    assert_eq!(d.switch("acme", true).unwrap_err().status, 409);
}

#[tokio::test]
async fn a_test_that_finished_after_an_edit_is_not_recorded() {
    let d = desk();
    d.with_acme().await;
    let before = d.connector("acme").spec;
    let edit = json!({"title": "Acme", "url": URL, "headers": {HEADER: true}});
    d.edit("acme", edit).await.unwrap();
    let passed = Tested {
        ok: true,
        ..Tested::default()
    };
    let recorded = store::record_test(&d.t.ctx, &before, &passed);
    assert!(!recorded.unwrap());
    assert_eq!(d.switch("acme", true).unwrap_err().status, 409);
}

/// One request to test them all goes to the ones that are on.
#[tokio::test]
async fn every_connector_that_is_on_is_tested_when_none_is_named() {
    let d = desk();
    d.with_acme().await;
    d.switch("nse_cm_market", false).unwrap();
    let all = manage::test(&d.t.ctx, None).await.unwrap();
    let keys: Vec<&Value> = all["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| &r["key"])
        .collect();
    assert_eq!(keys, [&json!("nse_bhavcopy"), &json!("acme")]);
}

// ------------------------------------------------- changed while it is used

/// A turn that began before a change sends nothing to the connector after
/// it, and says so.
#[tokio::test]
async fn a_turn_stops_using_a_connector_that_changed() {
    for change in ["edit", "switch off", "delete", "delete and add again"] {
        let d = desk();
        d.with_acme().await;
        let caps = Capabilities {
            mcp_enabled: true,
            ..Default::default()
        };
        let mut c = ctx(d.t.ctx.clone(), Surface::Chat, caps);
        c.operator_message = "search my notes for SBIN".into();
        let tools = (crate::agent::tools::mcp::GROUP.build)(&c);
        match change {
            "edit" => {
                let edit =
                    json!({"title": "Acme", "url": OTHER_URL, "headers": {HEADER: other_key()}});
                d.edit("acme", edit).await.unwrap();
            }
            "switch off" => drop(d.switch("acme", false).unwrap()),
            "delete" => drop(manage::delete(&d.t.ctx, "acme").unwrap()),
            _ => {
                manage::delete(&d.t.ctx, "acme").unwrap();
                d.with_acme().await;
            }
        }
        let sent = d.server.seen.lock().len();
        for tool in &tools {
            let args =
                json!({"server": "acme", "tool": "search_notes", "arguments": {"query": "SBIN"}});
            let out = tool.call(&c, object(args)).await;
            assert!(
                out.text().contains(r#""error":"changed""#),
                "{}",
                out.text()
            );
            assert!(out.text().contains("from the next message"));
        }
        assert_eq!(d.server.seen.lock().len(), sent, "{}", change);
    }
}

/// The revision is read after the values, so a key saved for a new address
/// never goes to the old one.
#[tokio::test]
async fn a_key_for_a_new_address_never_goes_to_the_old_one() {
    let d = desk();
    d.with_acme().await;
    let old = d.connector("acme").spec;
    let edit = json!({"title": "Acme", "url": OTHER_URL, "headers": {HEADER: other_key()}});
    d.edit("acme", edit).await.unwrap();
    let refused = credentials_for(&d.t.ctx, &old).err().unwrap();
    assert_eq!(refused.kind, Kind::Changed);
    let seen = d.server.seen.lock();
    assert!(seen
        .iter()
        .all(|s| s.headers.get(HEADER) != Some(&other_key())));
}

/// A key may be taken again after a delete, and its first revision is 0
/// again: a test still running for the deleted connector gets none of the
/// new one's values and says nothing about it.
#[tokio::test]
async fn a_name_taken_again_is_another_connector() {
    let d = desk();
    d.with_acme().await;
    let old = d.connector("acme").spec;
    let app = Arc::downgrade(&d.t.ctx);
    let replaced = AtomicBool::new(false);
    d.server.on(
        "tools/list",
        respond(move |server, seen| {
            if !replaced.swap(true, Ordering::SeqCst) {
                let app = app.upgrade().unwrap();
                manage::delete(&app, "acme").unwrap();
                let draft = Draft {
                    key: "acme".into(),
                    title: "Another".into(),
                    url: OTHER_URL.into(),
                    description: String::new(),
                    use_for: String::new(),
                    headers: vec![(HEADER.into(), other_key().into())],
                    auth_method: AuthMethod::Header,
                };
                let tested = Tested {
                    message: "Not reached yet.".into(),
                    ..Tested::default()
                };
                store::create(&app, &draft, &tested).unwrap();
            }
            server.default_reply(seen)
        }),
    );
    assert_eq!(d.test("acme").await["ok"], true, "the old one answered");

    let new = d.connector("acme");
    assert_eq!(new.spec.title, "Another");
    assert_eq!(new.spec.version.revision, old.version.revision);
    let row = new.row.unwrap();
    assert_eq!(row.last_test_message.as_deref(), Some("Not reached yet."));
    assert_eq!((row.last_test_ok, row.tools), (Some(false), Vec::new()));

    let refused = credentials_for(&d.t.ctx, &old).err().unwrap();
    assert_eq!(refused.kind, Kind::Changed);
    let seen = d.server.seen.lock();
    assert!(seen.iter().all(|s| s.url == URL));
    assert!(seen.iter().all(|s| s.headers.get(HEADER) == Some(&key())));
}

/// A saved value that does not open sends nothing, rather than a request
/// without it.
#[tokio::test]
async fn a_value_that_cannot_be_opened_sends_nothing() {
    let d = desk();
    d.with_acme().await;
    let conn = d.t.ctx.sqlite.conn().unwrap();
    conn.execute("UPDATE ag_secret SET ciphertext = 'damaged'", [])
        .unwrap();
    drop(conn);
    let sent = d.server.seen.lock().len();
    let result = d.test("acme").await;
    assert_eq!(result["ok"], false);
    assert!(result["message"]
        .as_str()
        .unwrap()
        .contains("could not be read"));
    assert_eq!(d.server.seen.lock().len(), sent);
}

// ---------------------------------------------------------------- the rows

/// A fresh start and an account reset take every sealed value.
#[tokio::test]
async fn a_connector_whose_values_are_gone_goes_off() {
    let d = desk();
    d.with_acme().await;
    let keyless = json!({"title": "Open notes", "url": OTHER_URL, "auth_method": "none"});
    d.add(keyless).await.unwrap();
    let conn = d.t.ctx.sqlite.conn().unwrap();
    secrets::wipe(&conn).unwrap();
    drop(conn);
    crate::services::auth_service::AuthService::clear_caches(&d.t.ctx);
    assert_eq!(d.keys_on(), ["nse_bhavcopy", "nse_cm_market", "open_notes"]);
    let shown = d.shown("acme");
    assert_eq!(shown["headers"][0]["set"], false);
    assert_eq!(shown["test_current"], false);
}

/// The trader may have switched one off, so a list that cannot be read
/// offers none, NSE's included.
#[tokio::test]
async fn connectors_that_cannot_be_read_are_all_off() {
    let d = desk();
    d.with_acme().await;
    let conn = d.t.ctx.sqlite.conn().unwrap();
    conn.execute_batch("ALTER TABLE ag_mcp_server RENAME TO away;")
        .unwrap();
    d.t.ctx.agent.mcp().reload();
    assert!(d.on_chat().is_empty());
    conn.execute_batch("ALTER TABLE away RENAME TO ag_mcp_server;")
        .unwrap();
    // A failed read is not kept.
    assert_eq!(d.keys_on().len(), 3);
}

#[tokio::test]
async fn a_read_overtaken_by_a_write_is_not_kept() {
    let d = desk();
    let hub = d.t.ctx.agent.mcp();
    let now = Instant::now();
    hub.reload();
    let (_, before) = hub.saved.get_with_generation(&(), now);
    let overtaken = crate::agent::mcp::registry::join(store::read(&d.t.ctx));
    d.switch("nse_bhavcopy", false).unwrap();
    assert!(!hub.saved.fill((), Some(Arc::new(overtaken)), before, now));
    assert_eq!(d.keys_on(), ["nse_cm_market"]);
}

/// Listing is read off the runtime once, then a turn is built from memory.
#[tokio::test]
async fn a_turn_is_built_without_reading_the_database_again() {
    let d = desk();
    let app = &d.t.ctx;
    off_runtime(app, |app| Ok(app.agent.mcp().connectors(app).len()))
        .await
        .unwrap();
    let conn = app.sqlite.conn().unwrap();
    conn.execute_batch("ALTER TABLE ag_mcp_server RENAME TO away;")
        .unwrap();
    assert_eq!(d.keys_on().len(), 2);
}

/// The migration runs on a folder that has the table already.
#[tokio::test]
async fn the_migration_keeps_what_is_saved() {
    let d = desk();
    d.with_acme().await;
    let conn = d.t.ctx.sqlite.conn().unwrap();
    store::migrate(&conn).unwrap();
    drop(conn);
    d.t.ctx.agent.mcp().reload();
    assert_eq!(d.shown("acme")["title"], "Acme");
}
