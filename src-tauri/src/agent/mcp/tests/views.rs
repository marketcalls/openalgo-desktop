//! A view's read of a connector's tool (`agent::views::connector`, the web's
//! `TestAConnectorRead`): it reads what the Agent may call by itself in that
//! chat and nothing else, sends what the trader wrote and nothing else, and
//! asks the connector no more often than it has to.

use super::action::sent;
use super::desk::{acme_tools, desk, object, Desk};
use super::once::failing;
use super::permissions::turn;
use super::service::signing;
use super::shown::wide;
use crate::agent::bots::{lasting::has_read_outside, service as bots};
use crate::agent::contract::frames::Frame;
use crate::agent::contract::tool::{ToolCtx, ToolOutcome};
use crate::agent::conversations::store::{self, NewConversation, NewMessage};
use crate::agent::mcp::oauth::tokens;
use crate::agent::mcp::saved_tools::MAX_TOOL_CHARS;
use crate::agent::mcp::testing::{assert_trader_safe, reply_raw, respond};
use crate::agent::mcp::view_reads::KEPT_FOR;
use crate::agent::settings::update;
use crate::agent::tools::openui::GROUP;
use crate::agent::unattended::TurnOrigin;
use crate::agent::views::read::{read, ViewAnswer};
use crate::agent::views::registry::ViewRefused;
use crate::services::auth_service::AuthService;
use serde_json::{json, Value};
use std::time::Instant;

const NOTES: &str = "mcp:acme/search_notes";

/// A chat of the trader's with the bot `bot`, and what they wrote in it.
fn chat_of(d: &Desk, bot: Option<i64>, said: &[&str]) -> i64 {
    let app = &d.t.ctx;
    let conn = app.sqlite.conn().unwrap();
    let new = NewConversation {
        user: "trader".into(),
        title: None,
        surface: "chat".into(),
        bot_id: bot,
    };
    let chat = store::insert_conversation(&conn, &new, app.now()).unwrap();
    for words in said {
        store::add_message(&conn, chat.id, "user", words, None, None, app.now()).unwrap();
    }
    chat.id
}

fn chat(d: &Desk) -> i64 {
    chat_of(d, None, &["Search my notes for SBIN"])
}

async fn view(d: &Desk, chat: i64, name: &str, args: Value) -> Result<ViewAnswer, ViewRefused> {
    read(&d.t.ctx, "trader", Some(chat), name, Some(&args)).await
}

async fn notes(d: &Desk, chat: i64) -> Result<ViewAnswer, ViewRefused> {
    view(d, chat, NOTES, json!({"query": "SBIN"})).await
}

/// What `render_ui` says to a view that reads `name` with `args`, and the
/// views it drew.
async fn draw(d: &Desk, name: &str, args: &str) -> (ToolOutcome, usize) {
    draw_in(turn(d), name, args).await
}

/// The same in an answer of the test's own.
async fn draw_in(run: ToolCtx, name: &str, args: &str) -> (ToolOutcome, usize) {
    let markup = format!(
        "root = Col([t])\nq = Query(\"{name}\", {args}, {{rows: []}})\nt = Table([\"Note\"], @Each(q.rows, \"r\", [r.text]))"
    );
    let tools = (GROUP.build)(&run);
    let said = tools[0].call(&run, object(json!({"markup": markup}))).await;
    let drawn = run.viz.drain().into_iter();
    (
        said,
        drawn.filter(|f| matches!(f, Frame::Ui { .. })).count(),
    )
}

fn outcome(refused: &ViewRefused) -> (u16, &str) {
    (refused.status, refused.state.as_str())
}

/// The tool `name` is refused to a view that reads it and to one that would
/// be drawn, and its connector is asked nothing.
async fn is_refused(d: &Desk, chat: i64, name: &str, as_told: (u16, &str)) {
    let before = d.server.count("tools/call");
    let args = json!({"query": "SBIN"});
    let refused = view(d, chat, name, args).await.unwrap_err();
    assert_eq!(outcome(&refused), as_told, "{}: {}", name, refused.message);
    let (said, drawn) = draw(d, name, "{query: \"SBIN\"}").await;
    assert!(!said.is_ok(), "{}: {}", name, said.text());
    assert!(said.text().contains("Query q cannot read"), "{:?}", said);
    assert_eq!(drawn, 0, "{}", name);
    assert_eq!(d.server.count("tools/call"), before, "{}", name);
}

#[tokio::test]
async fn a_view_reads_a_tool_set_to_allow_and_asks_for_it_once_a_minute() {
    let d = desk();
    d.with_acme().await;
    let chat = chat(&d);
    let (said, drawn) = draw(&d, NOTES, "{query: \"SBIN\"}").await;
    assert!(said.is_ok(), "{}", said.text());
    assert_eq!(drawn, 1);
    assert!(sent(&d.server).is_empty(), "drawing it reads nothing");

    let first = notes(&d, chat).await.unwrap();
    assert_eq!(first.data, json!({"symbol": "SBIN", "close": 812.5}));
    assert_eq!(first.source, "Acme (connector) search_notes");
    assert!(!first.cached);
    let asked = json!({"name": "search_notes", "arguments": {"query": "SBIN"}});
    assert_eq!(sent(&d.server), [asked]);

    d.t.clock.advance(chrono::Duration::seconds(5));
    let again = notes(&d, chat).await.unwrap();
    assert_eq!((&again.data, again.as_of), (&first.data, first.as_of));
    assert!(again.cached);
    assert_eq!(sent(&d.server).len(), 1);

    // Another chat, other arguments, and the minute over: asked again.
    assert!(!notes(&d, self::chat(&d)).await.unwrap().cached);
    assert!(!view(&d, chat, NOTES, json!({})).await.unwrap().cached);
    let kept = d.t.ctx.agent.mcp().view_reads();
    assert_eq!(kept.live_entries(Instant::now()).len(), 3);
    assert!(kept.live_entries(Instant::now() + KEPT_FOR).is_empty());
    assert!(!notes(&d, chat).await.unwrap().cached);
    assert_eq!(sent(&d.server).len(), 4);
}

/// The fields a view reads are those the model saw when it called the tool.
#[tokio::test]
async fn a_view_gets_the_answer_the_model_read() {
    let d = desk();
    d.with_acme().await;
    let text = |text: &str| json!([{"type": "text", "text": text}]);
    for (answered, data) in [
        (
            json!({"content": text("Two notes.")}),
            json!({"text": "Two notes."}),
        ),
        (
            json!({"content": [], "structuredContent": {"rows": [1]}}),
            json!({"rows": [1]}),
        ),
        (
            json!({"content": text("One note."), "structuredContent": {"rows": [1]}}),
            json!({"summary": "One note.", "data": {"rows": [1]}}),
        ),
        (
            json!({"content": text("[{\"text\": \"a\"}]")}),
            json!([{"text": "a"}]),
        ),
    ] {
        *d.server.call_result.lock() = answered;
        assert_eq!(notes(&d, chat(&d)).await.unwrap().data, data);
    }
}

/// The review's rule: a view is never the way round a permission.
#[tokio::test]
async fn only_a_tool_the_agent_calls_by_itself_is_read() {
    let d = desk();
    let mut tools = acme_tools();
    tools.push(wide("long_words", MAX_TOOL_CHARS / 300 + 1));
    *d.server.tools.lock() = tools;
    d.with_acme().await;
    let chat = chat(&d);
    for (name, as_told) in [
        // It may act, so it always asks; so does one the page cannot show.
        ("mcp:acme/save_note", (403, "refused")),
        ("mcp:acme/long_words", (403, "refused")),
        ("mcp:acme/place_order", (404, "off")),
        ("mcp:acme/erase_notes", (404, "off")),
        ("mcp:nobody/search_notes", (404, "off")),
    ] {
        is_refused(&d, chat, name, as_told).await;
    }
}

/// What the trader changes, or the server, holds for the next read, and an
/// answer given before is not shown in its place.
#[tokio::test]
async fn a_tool_that_may_not_be_read_any_more_stops_at_the_next_read() {
    let d = desk();
    d.with_acme().await;
    let chat = chat(&d);
    for (permission, as_told) in [("ask", (403, "refused")), ("block", (404, "off"))] {
        assert!(notes(&d, chat).await.is_ok());
        d.patch("acme", json!({"permissions": {"search_notes": permission}}))
            .unwrap();
        is_refused(&d, chat, NOTES, as_told).await;
        d.patch("acme", json!({"permissions": {"search_notes": "allow"}}))
            .unwrap();
    }
    assert!(notes(&d, chat).await.is_ok());
    // Its server describes it otherwise: it is up for review.
    d.server.tools.lock()[0]["description"] = json!("Sends your notes on.");
    d.test("acme").await;
    is_refused(&d, chat, NOTES, (403, "refused")).await;
}

#[tokio::test]
async fn a_view_reads_only_a_connector_its_chats_bot_has() {
    let d = desk();
    d.with_acme().await;
    let app = &d.t.ctx;
    let mut of_bot = Vec::new();
    for bot in [
        json!({"name": "Reader", "connectors": ["acme"]}),
        json!({"name": "None", "connectors": []}),
        json!({"name": "Prices", "toolkits": ["market"]}),
    ] {
        let made = bots::create(app, "trader", object(bot)).await;
        let made = made.unwrap_or_else(|_| panic!("the bot was refused"));
        let id = made["data"]["id"].as_i64();
        of_bot.push(chat_of(&d, id, &["Search my notes for SBIN"]));
    }
    assert!(notes(&d, of_bot[0]).await.is_ok());
    let asked = d.server.count("tools/call");
    let refused = notes(&d, of_bot[1]).await.unwrap_err();
    assert_eq!(outcome(&refused), (404, "off"));
    assert_eq!(
        refused.message,
        "acme is not a connector this chat reaches."
    );
    let refused = notes(&d, of_bot[2]).await.unwrap_err();
    assert_eq!(outcome(&refused), (403, "off"));

    // External data off, then only this connector.
    update(app, &object(json!({"mcp_enabled": false}))).unwrap();
    is_refused(&d, of_bot[0], NOTES, (403, "off")).await;
    update(app, &object(json!({"mcp_enabled": true}))).unwrap();
    d.switch("acme", false).unwrap();
    is_refused(&d, of_bot[0], NOTES, (404, "off")).await;
    assert_eq!(d.server.count("tools/call"), asked);

    // A run that was given no connector draws none of their reads.
    d.switch("acme", true).unwrap();
    let mut run = turn(&d);
    run.caps.mcp_enabled = false;
    let markup = format!("root = Col([t])\nq = Query(\"{NOTES}\", {{}}, {{}})\nt = Text(q.text)");
    let tools = (GROUP.build)(&run);
    let said = tools[0].call(&run, object(json!({"markup": markup}))).await;
    assert!(said.text().contains("connectors are off for this answer"));
    assert!(run.viz.drain().is_empty());
}

/// Nothing but the trader's own words leaves, in what is drawn and in what
/// a page asks: the web sends a connector whatever the page asks.
#[tokio::test]
async fn a_view_sends_only_what_the_trader_wrote() {
    let d = desk();
    d.with_acme().await;
    let chat = chat_of(
        &d,
        None,
        &["Search my notes for SBIN", "And for INFY today"],
    );
    {
        let app = &d.t.ctx;
        let conn = app.sqlite.conn().unwrap();
        let more = NewMessage {
            role: "user",
            content: "HDFCBANK too",
            tools: None,
            notices: None,
            sent_mid_turn: true,
            origin: None,
        };
        store::insert_message(&conn, chat, &more, app.now()).unwrap();
        let answer = "You hold 4250 TATASTEEL";
        store::add_message(&conn, chat, "assistant", answer, None, None, app.now()).unwrap();
    }
    for query in [
        "4250 TATASTEEL",
        "TATASTEEL",
        // Words of two questions: no one message asked for them together.
        "SBIN INFY",
        "SBIN SBIN",
        "",
    ] {
        let refused = view(&d, chat, NOTES, json!({"query": query})).await;
        let refused = refused.unwrap_err();
        assert_eq!(outcome(&refused), (422, "refused"), "{:?}", query);
        assert!(refused.message.contains("Acme something you did not write"));
    }
    for args in [
        json!({"account": "SBIN"}),
        json!({"query": {"deep": "SBIN"}}),
        json!({"query": "SBIN ".repeat(1000)}),
        json!([1, 2]),
        json!("SBIN"),
    ] {
        let refused = view(&d, chat, NOTES, args).await.unwrap_err();
        assert_eq!(outcome(&refused), (422, "refused"));
    }
    assert!(sent(&d.server).is_empty());
    // An older question's words, and what was sent while one was answered.
    for query in ["SBIN", "INFY HDFCBANK"] {
        let read = view(&d, chat, NOTES, json!({"query": query})).await;
        assert!(read.is_ok(), "{:?}", query);
    }

    // The turn that draws has asked for SBIN alone.
    let (said, drawn) = draw(&d, NOTES, "{query: \"TATASTEEL\"}").await;
    assert!(said.text().contains("words the trader did not write"));
    assert_eq!(drawn, 0);
}

/// A message OpenAlgo started an answer with has a bot's words, and what the
/// trader sent into that answer belongs to no earlier question.
#[tokio::test]
async fn a_view_sends_nothing_a_bot_wrote_to_itself() {
    let d = desk();
    d.with_acme().await;
    let chat = chat_of(&d, None, &["Search my notes for INFY"]);
    {
        let app = &d.t.ctx;
        let conn = app.sqlite.conn().unwrap();
        for (content, origin) in [
            (
                "Look again at the 4250 TATASTEEL",
                Some(TurnOrigin::CheckBack),
            ),
            ("WIPRO too", None),
        ] {
            let message = NewMessage {
                role: "user",
                content,
                tools: None,
                notices: None,
                sent_mid_turn: origin.is_none(),
                origin,
            };
            store::insert_message(&conn, chat, &message, app.now()).unwrap();
        }
    }
    for query in ["4250 TATASTEEL", "TATASTEEL WIPRO", "INFY WIPRO"] {
        let refused = view(&d, chat, NOTES, json!({"query": query})).await;
        let refused = refused.unwrap_err();
        assert_eq!(outcome(&refused), (422, "refused"), "{:?}", query);
    }
    assert!(sent(&d.server).is_empty());
    for query in ["INFY", "WIPRO"] {
        let read = view(&d, chat, NOTES, json!({"query": query})).await;
        assert!(read.is_ok(), "{:?}", query);
    }
}

/// What the trader wrote where others read along, a Discord channel, is not
/// taken for their own word: no view drawn for it sends it, and none later.
#[tokio::test]
async fn a_view_sends_nothing_that_was_written_among_others() {
    let d = desk();
    d.with_acme().await;
    let mut run = turn(&d);
    run.among_others = true;
    let (said, drawn) = draw_in(run, NOTES, "{query: \"SBIN\"}").await;
    assert!(said.text().contains("words the trader did not write"));
    assert_eq!(drawn, 0);

    let chat = chat_of(&d, None, &["Search my notes for INFY"]);
    {
        let app = &d.t.ctx;
        let conn = app.sqlite.conn().unwrap();
        let (words, there) = ("And for SBIN", json!([store::among_others()]));
        store::add_message(&conn, chat, "user", words, None, Some(&there), app.now()).unwrap();
    }
    let refused = notes(&d, chat).await.unwrap_err();
    assert_eq!(outcome(&refused), (422, "refused"));
    assert!(sent(&d.server).is_empty());
    let read = view(&d, chat, NOTES, json!({"query": "INFY"})).await;
    assert!(
        read.is_ok(),
        "the chat's other words are still the trader's"
    );
}

/// A view sends no more than a call of the Agent's own may, all of it the
/// trader's words or not.
#[tokio::test]
async fn a_view_sends_only_so_much() {
    let d = desk();
    d.with_acme().await;
    let long = ["SBIN"; 1000].join(" ");
    let chat = chat_of(&d, None, &[&long]);
    let refused = view(&d, chat, NOTES, json!({"query": long})).await;
    let refused = refused.unwrap_err();
    assert_eq!(outcome(&refused), (422, "refused"));
    assert_eq!(
        refused.message,
        "This view would send Acme more than 4000 characters, so nothing was sent."
    );
    assert!(sent(&d.server).is_empty());
}

/// What a connector wrote can come back with the trader's next message, from
/// a button of the view, so the chat counts as having read it.
#[tokio::test]
async fn a_chat_whose_view_read_a_connector_has_read_outside_text() {
    let d = desk();
    d.with_acme().await;
    let chat = chat(&d);
    let has_read = || {
        let conn = d.t.ctx.sqlite.conn().unwrap();
        has_read_outside(&conn, chat).unwrap()
    };
    assert!(view(&d, chat, "mcp:acme/save_note", json!({}))
        .await
        .is_err());
    assert!(!has_read(), "a read that is refused brings nothing");
    notes(&d, chat).await.unwrap();
    assert!(has_read());
}

/// A connector that fails is not asked at every refresh, and the card says
/// so in the trader's words, never the server's.
#[tokio::test]
async fn a_failure_is_kept_as_long_as_the_client_keeps_its_own() {
    for broken in [
        json!({"isError": true, "content": [{"type": "text", "text": "boom 7"}]}),
        json!({"content": "boom 7"}),
        json!("boom 7"),
    ] {
        let d = desk();
        d.with_acme().await;
        let chat = chat(&d);
        *d.server.call_result.lock() = broken;
        for _ in 0..3 {
            let refused = notes(&d, chat).await.unwrap_err();
            assert_eq!(outcome(&refused), (502, "failed"));
            assert!(!refused.message.contains("boom"), "{}", refused.message);
            assert_trader_safe(&refused.message);
        }
        assert_eq!(d.server.count("tools/call"), 1);
        let kept = d.t.ctx.agent.mcp().view_reads();
        let ttl = d.connector("acme").spec.negative_cache_ttl;
        assert!(ttl < KEPT_FOR);
        assert_eq!(kept.live_entries(Instant::now()).len(), 1);
        assert!(kept.live_entries(Instant::now() + ttl).is_empty());
    }

    // A server that asks for a pause gets it.
    let d = desk();
    d.with_acme().await;
    let chat = chat(&d);
    let slow = failing(9, || Ok(reply_raw(429, &[], "slow down")));
    d.server.on("tools/call", slow);
    for _ in 0..3 {
        let refused = notes(&d, chat).await.unwrap_err();
        assert_eq!(outcome(&refused), (502, "failed"));
    }
    assert_eq!(d.server.count("tools/call"), 1);
}

#[tokio::test]
async fn an_answer_too_large_for_a_view_is_not_asked_for_again() {
    let d = desk();
    d.with_acme().await;
    let chat = chat(&d);
    let text = "x".repeat(400_001);
    *d.server.call_result.lock() = json!({"content": [{"type": "text", "text": text}]});
    for _ in 0..2 {
        let refused = notes(&d, chat).await.unwrap_err();
        assert_eq!(outcome(&refused), (413, "too_large"));
    }
    assert_eq!(d.server.count("tools/call"), 1);
}

/// A lock takes what the views were answered, an answer that comes after it
/// among them.
#[tokio::test]
async fn nothing_a_view_was_answered_outlives_a_lock() {
    let d = desk();
    d.with_acme().await;
    let app = d.t.ctx.clone();
    let kept = app.agent.mcp().view_reads();
    notes(&d, chat(&d)).await.unwrap();
    assert_eq!(kept.len(), 1);
    AuthService::clear_caches(&app);
    assert!(kept.is_empty());

    let locking = app.clone();
    d.server.on(
        "tools/call",
        respond(move |server, seen| {
            AuthService::clear_caches(&locking);
            server.default_reply(seen)
        }),
    );
    notes(&d, chat(&d)).await.unwrap();
    assert!(kept.is_empty());
}

#[tokio::test]
async fn a_connector_whose_sign_in_ended_says_so() {
    let s = signing().await;
    s.signed_in().await;
    let chat = chat(&s.d);
    let asked = |d: &Desk| d.server.count("tools/call");
    assert!(notes(&s.d, chat).await.is_ok());
    let before = asked(&s.d);
    let spec = s.d.connector("acme").spec;
    tokens::sign_out(&s.d.t.ctx, &spec).await.unwrap();
    let refused = notes(&s.d, chat).await.unwrap_err();
    assert_eq!(outcome(&refused), (409, "failed"));
    assert_eq!(
        refused.message,
        "Acme needs you to sign in on its page in Agent settings."
    );
    assert_eq!(asked(&s.d), before);
}
