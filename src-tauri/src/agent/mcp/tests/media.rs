//! What a connector's answer puts in the chat, and the address the Agent
//! chooses to show (the web's `TestOnlyTheConnectorMakesMedia`,
//! `TestShowMediaGuards` and the notes of `TestKeeping`, openalgo#2709 and
//! openalgo#2733). Finding, fetching and keeping themselves are tested in
//! `agent::media`.

use super::action::note as save_note;
use super::desk::{desk, object, Desk};
use super::permissions::{agent_tool, agent_tools, turn};
use crate::agent::contract::frames::Frame;
use crate::agent::contract::tool::ToolCtx;
use crate::agent::contract::viz::VizSink;
use crate::agent::conversations::store::create_conversation;
use crate::agent::media::fetch::Reach;
use crate::agent::media::found::{by_name, Found, Source};
use crate::agent::media::links::Offered;
use crate::agent::outbound::fake::{Answer, FakeServer as Host};
use crate::agent::outbound::place::Place;
use crate::agent::providers::egress::SystemLookup;
use crate::agent::tools::mcp::ACTION;
use base64::Engine;
use serde_json::{json, Map, Value};
use std::sync::Arc;
use std::time::Instant;

const SHOW: &str = "show_media";
const OUT: &str = "https://192.0.2.20/out/day.png";

fn png() -> Vec<u8> {
    [b"\x89PNG\r\n\x1a\n".as_slice(), &[0; 200]].concat()
}

fn block() -> Value {
    let data = base64::engine::general_purpose::STANDARD.encode(png());
    json!({"type": "image", "data": data, "mimeType": "image/png"})
}

fn said(text: &str) -> Value {
    json!({"type": "text", "text": text})
}

/// "Acme" in a chat that exists, on a computer that fetches media from a
/// host of the test's own and from nowhere else.
struct Chat {
    d: Desk,
    host: Host,
    id: i64,
}

async fn chat() -> Chat {
    let d = desk();
    d.with_acme().await;
    let host = Host::start().await;
    let reach = Reach {
        lookup: Arc::new(SystemLookup),
        scheme: "http",
        port: host.port,
        place: Place::ThisComputer,
    };
    d.t.ctx.agent.media().reach_with(reach);
    let conn = d.t.ctx.sqlite.conn().unwrap();
    let made = create_conversation(&conn, "trader", None, "chat", d.t.ctx.now());
    let id = made.unwrap().id;
    Chat { d, host, id }
}

impl Chat {
    fn answers(&self, content: Value) {
        *self.d.server.call_result.lock() = json!({ "content": content });
    }

    fn turn(&self) -> ToolCtx {
        let mut turn = turn(&self.d);
        turn.conversation_id = Some(self.id);
        turn
    }

    async fn run(&self, turn: &ToolCtx, tool: &str, args: Value) -> String {
        let tools = agent_tools(&self.d);
        let tool = tools.iter().find(|t| t.spec().name == tool).unwrap();
        tool.call(turn, object(args)).await.text().to_string()
    }

    async fn search(&self, turn: &ToolCtx) -> String {
        let args = json!({"server": "acme", "tool": "search_notes",
                          "arguments": {"query": "SBIN"}});
        self.run(turn, "call_mcp_tool", args).await
    }

    async fn show(&self, turn: &ToolCtx, url: &str) -> String {
        self.run(turn, SHOW, json!({ "url": url })).await
    }

    /// A connector named `path` of the test's host earlier in this chat.
    fn named(&self, path: &str) -> String {
        let address = self.host.url(path);
        let links = self.d.t.ctx.agent.media().links();
        let offered = Offered {
            found: Found {
                media: by_name("image/gif").unwrap(),
                source: Source::Address(address.clone()),
            },
            alt: "NSE top gainers".into(),
        };
        links.record(links.generation(), self.id, vec![offered], Instant::now());
        address
    }
}

/// The items a turn put in the chat.
fn shown(turn: &ToolCtx) -> Vec<Value> {
    let frames = turn.viz.drain().into_iter();
    let items = frames.map(|frame| match frame {
        Frame::Media { items, .. } => items,
        other => panic!("{:?}", other),
    });
    items.flatten().collect()
}

#[tokio::test]
async fn what_an_answer_marks_as_media_is_in_the_chat() {
    let c = chat().await;
    let turn = c.turn();
    c.answers(json!([said("Here is the day."), block()]));
    let told = c.search(&turn).await;
    let items = shown(&turn);
    assert_eq!(items.len(), 1);
    assert_eq!(
        (&items[0]["kind"], &items[0]["state"], &items[0]["alt"]),
        (&json!("image"), &json!("ready"), &json!("Image from Acme"))
    );
    assert!(items[0]["url"]
        .as_str()
        .unwrap()
        .starts_with(&format!("/agent/api/media/{}/", c.id)));
    assert!(told.contains("The operator sees 1 image from this answer in the chat"));
    assert!(told.contains("Here is the day."));
    let data = block()["data"].as_str().unwrap().to_string();
    assert!(
        !told.contains(&data[..40]),
        "the model is not sent the bytes"
    );
}

#[tokio::test]
async fn an_address_the_answer_names_is_shown_only_when_it_is_chosen() {
    let c = chat().await;
    let turn = c.turn();
    c.answers(json!([said(
        &json!({"images": [{"url": OUT}]}).to_string()
    )]));
    let told = c.search(&turn).await;
    assert!(shown(&turn).is_empty());
    assert!(
        told.contains("Nothing from this answer is in the chat. Its text names 1 image by address, not shown."),
        "{}",
        told
    );
    // Chosen, it is fetched, which this computer may not do here.
    assert!(c.show(&turn, OUT).await.contains("could not be fetched"));
    for other in [
        "https://192.0.2.20/out/night.png",
        "https://192.0.2.20/out/day.png?size=1",
        "",
    ] {
        let told = c.show(&turn, other).await;
        assert!(told.contains("This address is not one"), "{}", told);
    }
    // Another chat was not told of it.
    let mut elsewhere = c.turn();
    elsewhere.conversation_id = Some(c.id + 1);
    let told = c.show(&elsewhere, OUT).await;
    assert!(told.contains("This address is not one"), "{}", told);
    assert!(shown(&turn).is_empty() && shown(&elsewhere).is_empty());
}

#[tokio::test]
async fn show_media_says_what_became_of_the_item() {
    let c = chat().await;
    let turn = c.turn();
    let gif = format!("GIF89a{}", "\0".repeat(3000));
    let large = format!("{}{}", gif, "\0".repeat(20 * 1024 * 1024));
    c.host
        .script("/day.gif", vec![Answer::text(200, "image/gif", gif)]);
    c.host
        .script("/large.gif", vec![Answer::text(200, "image/gif", large)]);
    c.host
        .script("/page.gif", vec![Answer::text(200, "text/html", "<p>")]);
    for (path, state, told) in [
        (
            "/day.gif",
            Some("ready"),
            "Shown in the chat: the image, 3 KB.",
        ),
        ("/large.gif", Some("too_large"), "larger than the 20 MB"),
        ("/page.gif", None, "is not an image, video or audio clip"),
        ("/missing.gif", None, "the image could not be fetched"),
    ] {
        let url = c.named(path);
        let answered = c.show(&turn, &url).await;
        assert!(answered.contains(told), "{}: {}", path, answered);
        let states: Vec<Value> = shown(&turn).iter().map(|i| i["state"].clone()).collect();
        let wanted: Vec<Value> = state.iter().map(|s| json!(s)).collect();
        assert_eq!(states, wanted, "{}", path);
    }
    // Its own description, else the one recorded with the address.
    let url = c.named("/day.gif");
    let second = c.d.t.ctx.sqlite.conn().unwrap();
    second.execute("DELETE FROM ag_media", []).unwrap();
    let args = json!({"url": format!(" {} ", url), "caption": "Gainers,\n10 Dec\u{202e}"});
    c.run(&turn, SHOW, args).await;
    assert_eq!(shown(&turn)[0]["alt"], "Gainers, 10 Dec");
    second.execute("DELETE FROM ag_media", []).unwrap();
    c.show(&turn, &url).await;
    assert_eq!(shown(&turn)[0]["alt"], "NSE top gainers");
}

/// What an approved action made is shown as well.
#[tokio::test]
async fn an_approved_request_shows_what_it_made() {
    let c = chat().await;
    c.answers(json!([block()]));
    let turn = c.turn();
    let tools = agent_tools(&c.d);
    let act = tools.iter().find(|t| t.spec().name == ACTION).unwrap();
    let asked = act.asks(&turn, &save_note()).await.unwrap();
    let out = act.call_approved(&turn, save_note(), &asked.mark).await;
    assert!(out.text().contains("The operator sees 1 image"));
    assert_eq!(shown(&turn).len(), 1);
}

/// A run with no chat, or none of whose frames is drawn, keeps nothing.
#[tokio::test]
async fn nothing_is_kept_where_nothing_is_drawn() {
    let c = chat().await;
    c.answers(json!([said(OUT), block()]));
    let (mut no_chat, mut no_page) = (c.turn(), c.turn());
    no_chat.conversation_id = None;
    no_page.viz = VizSink::none();
    for turn in [no_chat, no_page] {
        let told = c.search(&turn).await;
        assert!(!told.contains("operator sees") && !told.contains("by address"));
        let told = c.show(&turn, OUT).await;
        assert!(told.contains("has no chat to show media in"), "{}", told);
    }
    let conn = c.d.t.ctx.sqlite.conn().unwrap();
    let kept = conn.query_row("SELECT COUNT(*) FROM ag_media", [], |r| r.get::<_, i64>(0));
    assert_eq!(kept.unwrap(), 0);
}

/// A page the answer does not have is refused before its media is kept, so
/// that nothing waits to be drawn under another call.
#[tokio::test]
async fn a_page_that_is_not_there_shows_nothing() {
    let c = chat().await;
    let turn = c.turn();
    c.answers(json!([said("one page"), block()]));
    let args = json!({"server": "acme", "tool": "search_notes", "page": 4,
                      "arguments": {"query": "SBIN"}});
    let told = c.run(&turn, "call_mcp_tool", args).await;
    assert!(told.contains("this answer has 1 page(s)"), "{}", told);
    assert!(shown(&turn).is_empty());
}

/// The trader signs out while the connector answers.
#[tokio::test]
async fn an_answer_from_before_a_sign_out_names_nothing() {
    let c = chat().await;
    let turn = c.turn();
    c.answers(json!([said(OUT)]));
    let call = agent_tool(&c.d, "call_mcp_tool");
    c.d.t.ctx.agent.stop_all();
    let args = object(json!({"server": "acme", "tool": "search_notes",
                             "arguments": {"query": "SBIN"}}));
    call.call(&turn, args).await;
    let told = c.show(&turn, OUT).await;
    assert!(told.contains("This address is not one"), "{}", told);
}

/// Nothing but the connector toolkit builds the frame, so an address the
/// model writes is never fetched and never shown.
#[test]
fn only_the_connector_toolkit_puts_media_in_a_chat() {
    fn walk(folder: &std::path::Path, found: &mut Vec<String>) {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let name = path.to_string_lossy().replace('\\', "/");
            if path.is_dir() && !name.ends_with("/tests") {
                walk(&path, found);
            } else if name.ends_with(".rs") && !name.ends_with("tests.rs") {
                let text = std::fs::read_to_string(&path).unwrap();
                if text.contains("links.record(") || text.contains("media.keep(") {
                    found.push(name.split("/src/").last().unwrap().to_string());
                }
            }
        }
    }
    let mut found = Vec::new();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/agent");
    walk(&root, &mut found);
    assert_eq!(found, ["agent/tools/mcp/media.rs"]);
}

/// The tool is offered beside the others, its own words untouched, and the
/// arguments are the two it knows.
#[tokio::test]
async fn show_media_is_offered_with_the_connectors() {
    let c = chat().await;
    let tools = agent_tools(&c.d);
    let show = tools.iter().find(|t| t.spec().name == SHOW).unwrap();
    assert!(!show.spec().description.contains("Servers offered here"));
    let known: Vec<&String> = show.spec().parameters["properties"]
        .as_object()
        .map(Map::keys)
        .unwrap()
        .collect();
    assert_eq!(known, ["caption", "url"]);
    assert!(!show.changes(&object(json!({"url": OUT}))));
}
