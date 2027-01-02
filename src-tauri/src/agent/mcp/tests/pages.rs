//! The page a connector's tool comes with (MCP Apps; the web's
//! `TestTheCatalog`, `TestReadingAPage` and `TestShowingTheView`): what a
//! tool and a page say of themselves, the call its page may make, and what an
//! answer shows and tells the model. What is kept and served is tested in
//! `agent::apps::tests` and `server::tests::agent_apps`.

use super::action::{asked, sent};
use super::desk::{acme_tools, desk, key, names, object, Desk, URL};
use super::permissions::{agent_tool, turn};
use super::toolkit::payload;
use crate::agent::apps::store::{self, origin_of};
use crate::agent::contract::frames::{Frame, ShownPage};
use crate::agent::contract::tool::ToolCtx;
use crate::agent::contract::viz::{VizSink, MAX_TURN_APPS};
use crate::agent::conversations::store::create_conversation;
use crate::agent::mcp::apps::page::{call_data, Unreadable, MAX_CALL_BYTES, MAX_HTML_BYTES};
use crate::agent::mcp::apps::{resource_uri, APP_MIME, MAX_URI_CHARS};
use crate::agent::mcp::testing::{respond, FakeServer, Handler};
use crate::agent::tools::mcp::ACTION;
use base64::Engine;
use serde_json::{json, Map, Value};
use tokio_util::sync::CancellationToken;

const ADDRESS: &str = "ui://draw/app.html";
const PAGE: &str = "<!DOCTYPE html><html><body>board</body></html>";
const NEVER_SAY: &str = "never say a card, view or diagram appeared";

/// "Acme" whose two first tools come with a page, with a tool for that page
/// and one that has none.
fn tools() -> Vec<Value> {
    let mut tools = acme_tools();
    for tool in tools.iter_mut().take(2) {
        tool["_meta"] = json!({"ui": {"resourceUri": ADDRESS}});
    }
    let board = json!({"name": "load_board", "description": "Loads.",
        "inputSchema": {"type": "object", "properties": {}},
        "annotations": {"readOnlyHint": true}, "_meta": {"ui": {"visibility": ["app"]}}});
    let plain = json!({"name": "list_notes", "description": "Lists.",
        "inputSchema": {"type": "object", "properties": {}},
        "annotations": {"readOnlyHint": true}});
    tools.extend([board, plain]);
    tools
}

fn item() -> Value {
    let hosts =
        json!({"resourceDomains": ["https://esm.sh"], "connectDomains": ["https://a.example.com"]});
    json!({"uri": ADDRESS, "mimeType": APP_MIME, "text": PAGE, "_meta": {"ui": {"csp": hosts}}})
}

fn sends(items: Value) -> Handler {
    respond(move |server: &FakeServer, seen| {
        Ok(server.reply(&seen.payload["id"], items.clone(), &[]))
    })
}

/// "Acme" in a chat that exists, its page what `item` says.
struct Chat {
    d: Desk,
    id: i64,
}

async fn chat_with(item: Value) -> Chat {
    let d = desk();
    *d.server.tools.lock() = tools();
    *d.server.call_result.lock() = json!({
        "content": [{"type": "text", "text": "Diagram displayed."}],
        "structuredContent": {"checkpoint": "c1"},
    });
    d.server
        .on("resources/read", sends(json!({ "contents": [item] })));
    d.with_acme().await;
    let conn = d.t.ctx.sqlite.conn().unwrap();
    let made = create_conversation(&conn, "trader", None, "chat", d.t.ctx.now());
    let id = made.unwrap().id;
    drop(conn);
    Chat { d, id }
}

impl Chat {
    fn turn(&self) -> ToolCtx {
        let mut turn = turn(&self.d);
        turn.conversation_id = Some(self.id);
        turn
    }

    fn reads(&self) -> usize {
        self.d.server.count("resources/read")
    }

    /// Call the tool with a page; the note beside its answer.
    async fn draw(&self, turn: &ToolCtx) -> String {
        let args =
            json!({"server": "acme", "tool": "search_notes", "arguments": {"query": "SBIN"}});
        let told = agent_tool(&self.d, "call_mcp_tool")
            .call(turn, object(args))
            .await;
        assert!(
            told.text().contains("Diagram displayed."),
            "{}",
            told.text()
        );
        payload(&told)["note"]
            .as_str()
            .unwrap_or_default()
            .to_string()
    }
}

fn shown(turn: &ToolCtx) -> Vec<ShownPage> {
    let frames = turn.viz.drain().into_iter();
    let pages = frames.map(|frame| match frame {
        Frame::McpApp { tool_id, shown } => {
            assert_eq!(tool_id, "", "the run addresses it to its call");
            shown
        }
        other => panic!("{:?}", other),
    });
    pages.collect()
}

// -- What a tool and a page say -----------------------------------------------

#[test]
fn a_page_is_named_in_either_key_and_only_as_a_ui_address() {
    let named = |meta: Value| {
        let tool = object(json!({"name": "draw", "_meta": meta}));
        resource_uri(&tool).map(str::to_string)
    };
    let long = format!("ui://{}", "a".repeat(MAX_URI_CHARS));
    assert_eq!(
        named(json!({"ui": {"resourceUri": ADDRESS}})).unwrap(),
        ADDRESS
    );
    assert_eq!(named(json!({"ui/resourceUri": ADDRESS})).unwrap(), ADDRESS);
    for nothing in [
        json!({"ui": {"resourceUri": "https://x.example/a"}}),
        json!({"ui": {"resourceUri": long}}),
        json!({"ui": {"resourceUri": 7}}),
        json!({"ui": {}}),
        Value::Null,
    ] {
        assert_eq!(named(nothing.clone()), None, "{}", nothing);
    }
}

#[tokio::test]
async fn a_session_starts_by_saying_that_pages_are_shown() {
    let c = chat_with(item()).await;
    let seen = c.d.server.seen.lock();
    let start = seen.iter().find(|s| s.method() == "initialize").unwrap();
    assert_eq!(
        start.payload["params"]["capabilities"]["extensions"],
        json!({"io.modelcontextprotocol/ui": {"mimeTypes": [APP_MIME]}})
    );
}

/// What the client reads at the page's address.
async fn read(c: &Chat) -> Result<crate::agent::mcp::apps::page::Page, Unreadable> {
    let app = &c.d.t.ctx;
    let spec = c.d.connector("acme").spec;
    let (client, credentials) = app.agent.mcp().open(app, &spec).await.unwrap();
    client.read_page(&credentials, ADDRESS).await.unwrap()
}

#[tokio::test]
async fn a_page_is_read_with_the_hosts_it_names() {
    let c = chat_with(item()).await;
    let page = read(&c).await.unwrap();
    let declared = page.declared.unwrap();
    assert_eq!((page.html.as_str(), page.uri.as_str()), (PAGE, ADDRESS));
    assert_eq!(declared.resources, ["https://esm.sh"]);
    assert_eq!(declared.connect, ["https://a.example.com"]);
    assert!(declared.border);
    assert_eq!(c.d.server.count("resources/list"), 0);

    let blob = base64::engine::general_purpose::STANDARD.encode(PAGE);
    let c = chat_with(json!({"uri": ADDRESS, "mimeType": APP_MIME, "blob": blob})).await;
    let listed = json!({"ui": {"csp": {"connectDomains": ["https://b.example.com"]},
                               "prefersBorder": false}});
    let listed = json!({"resources": [{"uri": ADDRESS, "name": "app", "_meta": listed}]});
    c.d.server.on("resources/list", sends(listed));
    let page = read(&c).await.unwrap();
    let declared = page.declared.unwrap();
    assert_eq!(page.html, PAGE);
    assert_eq!(
        (declared.connect[0].as_str(), declared.border),
        ("https://b.example.com", false)
    );

    // A server with no list has a page that names nothing.
    let c = chat_with(json!({"uri": ADDRESS, "mimeType": APP_MIME, "text": PAGE})).await;
    assert!(read(&c).await.unwrap().declared.is_none());
}

#[tokio::test]
async fn what_is_no_page_or_is_too_large_is_said_to_be() {
    let big = "x".repeat(MAX_HTML_BYTES + 1);
    let blob = base64::engine::general_purpose::STANDARD.encode(&big);
    for (item, why) in [
        (
            json!({"uri": ADDRESS, "mimeType": "text/html", "text": PAGE}),
            Unreadable::Unavailable,
        ),
        (
            json!({"uri": ADDRESS, "mimeType": "text/html;profile=other", "text": PAGE}),
            Unreadable::Unavailable,
        ),
        (
            json!({"uri": ADDRESS, "text": PAGE}),
            Unreadable::Unavailable,
        ),
        (
            json!({"uri": ADDRESS, "mimeType": APP_MIME}),
            Unreadable::Unavailable,
        ),
        (
            json!({"uri": ADDRESS, "mimeType": APP_MIME, "blob": "%%"}),
            Unreadable::Unavailable,
        ),
        (
            json!({"uri": ADDRESS, "mimeType": APP_MIME, "text": big}),
            Unreadable::TooLarge,
        ),
    ] {
        let c = chat_with(item).await;
        assert_eq!(read(&c).await.unwrap_err(), why);
    }
    // As base64 it is already more than any answer may be.
    let item = json!({"uri": ADDRESS, "mimeType": APP_MIME, "blob": blob});
    let answer = json!({"contents": [item]});
    let read = crate::agent::mcp::apps::page::read(&answer, ADDRESS);
    assert_eq!(read.unwrap_err(), Unreadable::TooLarge);
}

// -- What one call gives its page ----------------------------------------------

#[test]
fn what_is_too_much_for_a_page_goes_in_turn() {
    let huge = "y".repeat(MAX_CALL_BYTES);
    let text = json!({"type": "text", "text": "ok"});
    let image = json!({"type": "image", "data": huge, "mimeType": "image/png"});
    let (input, none) = (object(json!({"a": 1})), Map::new());
    let result = object(json!({"content": [text], "structuredContent": {"big": huge}}));
    assert_eq!(
        call_data(&input, &result).unwrap(),
        json!({"input": {"a": 1}, "result": {"content": [text]}})
    );
    let result = object(json!({"content": [text, image]}));
    assert_eq!(
        call_data(&none, &result).unwrap()["result"]["content"],
        json!([text])
    );
    let vast = object(json!({ "x": huge }));
    assert!(call_data(&vast, &object(json!({"content": [text]}))).is_none());
}

/// The page is a stranger's: it is given what the model is, with every secret
/// hidden in the input and the result alike. The bytes of an image are not
/// spoilt.
#[test]
fn what_a_page_is_given_has_no_secret_in_it() {
    let token = ["sk", "fake", &"a1b2c3d4".repeat(4)].join("-");
    let data = "A".repeat(400);
    let arguments = object(json!({"query": "SBIN", "api_key": token}));
    let result = object(json!({
        "content": [{"type": "text", "text": format!("Authorization: Bearer {token}")},
                    {"type": "image", "data": data, "mimeType": "image/png"}],
        "structuredContent": {"password": token, "close": 812.5},
    }));
    let given = call_data(&arguments, &result).unwrap();
    assert!(!given.to_string().contains(&token), "{}", given);
    assert_eq!(given["input"]["query"], "SBIN");
    assert_eq!(given["result"]["structuredContent"]["close"], 812.5);
    assert_eq!(given["result"]["content"][1]["data"], json!(data));
}

// -- What its page may call ----------------------------------------------------

/// The client itself holds a page to what it may call, whatever asks it.
#[tokio::test]
async fn the_client_calls_for_a_page_only_what_the_trader_let_it() {
    let c = chat_with(item()).await;
    let (app, stop, none) = (&c.d.t.ctx, CancellationToken::new(), Map::new());
    let runs = |name: &'static str, approved: bool| {
        let (stop, none) = (&stop, &none);
        let spec = c.d.connector("acme").spec;
        async move {
            let (client, sent) = app.agent.mcp().open(app, &spec).await.unwrap();
            let approved = approved.then_some(stop);
            client
                .call_for_page(&sent, name, none, approved)
                .await
                .is_ok()
        }
    };
    assert!(runs("load_board", false).await);
    assert!(!runs("save_note", false).await, "it asks first");
    assert!(runs("save_note", true).await);
    for approved in [false, true] {
        assert!(!runs("place_order", approved).await, "a name of OpenAlgo's");
        assert!(!runs("nope", approved).await);
    }
    c.d.patch("acme", json!({"permissions": {"load_board": "block"}}))
        .unwrap();
    assert!(!runs("load_board", false).await && !runs("load_board", true).await);
    let called: Vec<Value> = sent(&c.d.server)
        .iter()
        .map(|s| s["name"].clone())
        .collect();
    assert_eq!(called, ["load_board", "save_note"]);
}

// -- What an answer shows --------------------------------------------------------

#[tokio::test]
async fn an_answer_shows_the_page_and_the_model_still_reads_the_text() {
    let c = chat_with(item()).await;
    let turn = c.turn();
    let note = c.draw(&turn).await;
    assert!(
        note.contains("The trader sees Acme's own view of this answer in the chat"),
        "{note}"
    );
    let pages = shown(&turn);
    assert_eq!(pages.len(), 1);
    let page = &pages[0];
    assert_eq!(
        (page.server.as_str(), page.server_title.as_str()),
        ("acme", "Acme")
    );
    assert_eq!(
        (page.tool.as_str(), page.tool_title.as_str()),
        ("search_notes", "Search notes")
    );
    let app = &c.d.t.ctx;
    let kept = store::page(app, c.id, &page.page).unwrap().unwrap();
    assert_eq!((kept.html.as_str(), kept.origin), (PAGE, origin_of(URL)));
    assert_eq!(kept.resources, ["https://esm.sh"]);
    let given = store::call(app, c.id, &page.call).unwrap().unwrap();
    assert_eq!(given["input"], json!({"query": "SBIN"}));
    assert_eq!(
        given["result"]["structuredContent"],
        json!({"checkpoint": "c1"})
    );
    assert!(!given.to_string().contains(&key()));
}

#[tokio::test]
async fn a_tool_with_no_page_reads_none() {
    let c = chat_with(item()).await;
    let turn = c.turn();
    let args = object(json!({"server": "acme", "tool": "list_notes"}));
    let told = agent_tool(&c.d, "call_mcp_tool").call(&turn, args).await;
    assert!(payload(&told).get("note").is_none());
    assert_eq!((c.reads(), shown(&turn).len()), (0, 0));
}

/// No more than a stored answer keeps, and the page of one more is not read.
#[tokio::test]
async fn an_answer_shows_so_many_pages() {
    let c = chat_with(item()).await;
    let turn = c.turn();
    for _ in 0..MAX_TURN_APPS {
        c.draw(&turn).await;
        assert_eq!(shown(&turn).len(), 1);
    }
    let reads = c.reads();
    let note = c.draw(&turn).await;
    assert!(
        note.contains("already shows 8 views") && note.contains(NEVER_SAY),
        "{note}"
    );
    assert_eq!((c.reads(), shown(&turn).len()), (reads, 0));
}

#[tokio::test]
async fn an_approved_action_shows_its_page_too() {
    let c = chat_with(item()).await;
    let args = object(json!({"server": "acme", "tool": "save_note", "arguments": {"text": "x"}}));
    let (turn, request) = (c.turn(), asked(&c.d, &args).await.unwrap());
    let tool = agent_tool(&c.d, ACTION);
    let told = tool.call_approved(&turn, args.clone(), &request.mark).await;
    let note = payload(&told)["note"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    assert!(note.contains("The trader sees Acme's own view"), "{note}");
    assert_eq!(shown(&turn)[0].tool_title, "save_note");
}

#[tokio::test]
async fn where_no_page_can_show_the_model_is_told_it_is_not_seen() {
    let c = chat_with(item()).await;
    let mut no_chat = c.turn();
    no_chat.conversation_id = None;
    let mut no_screen = c.turn();
    no_screen.viz = VizSink::none();
    let mut on_the_phone = c.turn();
    on_the_phone.chat_app = true;
    for turn in [no_chat, no_screen, on_the_phone] {
        let note = c.draw(&turn).await;
        assert!(
            note.contains("cannot show Acme's view") && note.contains(NEVER_SAY),
            "{note}"
        );
        assert!(shown(&turn).is_empty());
    }
    c.d.patch("acme", json!({"show_views": false})).unwrap();
    let off = c.turn();
    let note = c.draw(&off).await;
    assert!(
        note.contains("switched off in Settings") && note.contains(NEVER_SAY),
        "{note}"
    );
    assert_eq!((c.reads(), shown(&off).len()), (0, 0));
}

#[tokio::test]
async fn a_page_that_cannot_show_is_said_so() {
    let big = json!({"uri": ADDRESS, "mimeType": APP_MIME, "text": "x".repeat(MAX_HTML_BYTES + 1)});
    let plain = json!({"uri": ADDRESS, "mimeType": "text/html", "text": PAGE});
    for (item, why) in [
        (plain, "did not send this view's page"),
        (big, "too large to show"),
        (Value::Null, "did not send this view's page"),
    ] {
        let c = chat_with(item).await;
        let turn = c.turn();
        let note = c.draw(&turn).await;
        assert!(note.contains(why) && note.contains(NEVER_SAY), "{note}");
        assert!(shown(&turn).is_empty());
    }
    // A chat that was deleted while it answered keeps nothing.
    let c = chat_with(item()).await;
    let mut turn = c.turn();
    turn.conversation_id = Some(c.id + 50);
    let note = c.draw(&turn).await;
    assert!(note.contains("could not keep this view"), "{note}");
    assert!(shown(&turn).is_empty());
}

// -- The switch in the settings ------------------------------------------------

#[tokio::test]
async fn the_settings_say_which_tool_has_a_page_and_switch_them() {
    let c = chat_with(item()).await;
    let shown = c.d.shown("acme");
    assert_eq!(
        (&shown["has_views"], &shown["show_views"]),
        (&json!(true), &json!(true))
    );
    let with: Vec<Value> = shown["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["view"].clone())
        .collect();
    assert_eq!(names(&shown["tools"])[..2], ["search_notes", "save_note"]);
    assert_eq!(with, [json!(true), json!(true), json!(false), json!(false)]);

    let before = c.d.connector("acme").spec.version.revision;
    c.d.patch("acme", json!({"show_views": false})).unwrap();
    assert_eq!(c.d.shown("acme")["show_views"], false);
    assert_eq!(
        c.d.connector("acme").spec.version.revision,
        before,
        "a running chat goes on"
    );
    c.d.patch("acme", json!({"show_views": true})).unwrap();
    assert_eq!(c.d.shown("acme")["show_views"], true);
    for wrong in [json!("no"), json!(0), Value::Null] {
        assert!(c.d.patch("acme", json!({ "show_views": wrong })).is_err());
    }

    let plain = desk();
    plain.with_acme().await;
    assert_eq!(plain.shown("acme")["has_views"], false);
}
