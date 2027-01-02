//! One request to a connector, sent after the trader approved exactly it
//! (the web's `TestPermissions` and `TestTheApprovalCard`, openalgo#2567 and
//! #2576): what is offered and refused, that the card is what is sent, that
//! another request than the one on the card is never sent, and that it goes
//! out once, whatever comes of it. Then the same through a whole answer.

use super::desk::{acme, acme_tools, desk, object, Desk, OTHER_URL};
use super::once::{failing, silence};
use super::permissions::{agent_tool, agent_tools, listed, reads, turn};
use super::toolkit::payload;
use crate::agent::bots::levels::tests::{choose, of_bot};
use crate::agent::bots::tests::page::{answer, answered, calls, cards, said, say};
use crate::agent::chat::tests::{harness, within, Harness};
use crate::agent::contract::policy::SectionSource;
use crate::agent::contract::tool::{AgentTool, Asked, ToolCtx, ToolGroup, ToolOutcome};
use crate::agent::mcp::errors::McpError;
use crate::agent::mcp::prompt::ExternalDataSection;
use crate::agent::mcp::testing::{
    answer_for_all, assert_trader_safe, reply_raw, respond, spec, FakeClock, FakeServer, Handler,
    Seam, Seen,
};
use crate::agent::mcp::transport::{Failure, Header, Timeouts, Transport};
use crate::agent::mcp::wire::Reply as Answered;
use crate::agent::mcp::{adding, manage};
use crate::agent::prompts::untrusted::Outcome;
use crate::agent::tools::mcp::{ACTION, GROUP};
use crate::state::AppState;
use serde_json::{json, Map, Value};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Notify;
use tokio::time::Instant;

fn request(arguments: Value) -> Map<String, Value> {
    object(json!({"server": "acme", "tool": "save_note", "arguments": arguments}))
}

pub(super) fn note() -> Map<String, Value> {
    request(json!({"text": "Watch SBIN above 820", "tags": ["swing"]}))
}

/// The tool as a turn that starts now is offered it.
fn offered(d: &Desk) -> Option<Arc<dyn AgentTool>> {
    let tools = agent_tools(d);
    tools.into_iter().find(|t| t.spec().name == ACTION)
}

pub(super) async fn asked(d: &Desk, args: &Map<String, Value>) -> Option<Asked> {
    offered(d).unwrap().asks(&turn(d), args).await
}

/// The trader approves the card: the turn goes on with its tools built anew.
pub(super) async fn approve(d: &Desk, args: &Map<String, Value>, asked: &Asked) -> ToolOutcome {
    let tool = offered(d).unwrap();
    tool.call_approved(&turn(d), args.clone(), &asked.mark)
        .await
}

/// What the connector was asked to do, as it arrived.
pub(super) fn sent(server: &FakeServer) -> Vec<Value> {
    let seen = server.seen.lock();
    let calls = seen.iter().filter(|s| s.method() == "tools/call");
    calls.map(|s| s.payload["params"].clone()).collect()
}

/// The audit trail, oldest first: the phase, whether it went through, and
/// the arguments and the response as they are stored.
fn trail(app: &AppState) -> Vec<(String, Option<bool>, String, String)> {
    trail_of(app, ACTION)
}

pub(super) fn trail_of(app: &AppState, tool: &str) -> Vec<(String, Option<bool>, String, String)> {
    let conn = app.logs.conn().unwrap();
    let mut rows = conn
        .prepare(
            "SELECT phase, ok, COALESCE(args, ''), COALESCE(response, '') FROM ag_audit
             WHERE tool = ? ORDER BY id",
        )
        .unwrap();
    let read = |r: &rusqlite::Row<'_>| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?));
    let rows = rows.query_map([tool], read).unwrap();
    rows.collect::<rusqlite::Result<_>>().unwrap()
}

fn is_unclear(out: &ToolOutcome) -> bool {
    matches!(Outcome::of(out.text()), Outcome::Unclear)
}

// -- What is offered ---------------------------------------------------------

#[tokio::test]
async fn a_request_is_offered_where_a_connector_may_ask() {
    let d = desk();
    assert!(offered(&d).is_none(), "no connector of theirs yet");
    d.with_acme().await;
    let tools = agent_tools(&d);
    let asks: Vec<&str> = tools
        .iter()
        .filter(|t| t.spec().needs_approval)
        .map(|t| t.spec().name)
        .collect();
    assert_eq!(asks, [ACTION]);
    let names: Vec<&str> = tools.iter().map(|t| t.spec().name).collect();
    assert_eq!(
        names,
        ["list_mcp_tools", "call_mcp_tool", "show_media", ACTION]
    );
    let tool = offered(&d).unwrap();
    let args = note();
    assert!(tool.draws_its_card() && tool.changes(&args) && !tool.only_saves(&args));
}

#[test]
fn a_connector_may_ask_when_one_of_its_tools_may() {
    let plain = spec("demo_eod");
    assert!(!plain.may_ask());
    let mut added = plain.clone();
    added.added = true;
    let mut asking = plain.clone();
    asking.permissions.default = crate::agent::mcp::permissions::Permission::Ask;
    let mut acting = plain.clone();
    acting.allow_tools = vec!["get_mood".into(), "cancel_price_alert".into()];
    for spec in [added, asking, acting] {
        assert!(spec.may_ask());
    }
}

/// The web's `test_the_listing_marks_what_asks_first`.
#[tokio::test]
async fn the_list_marks_what_asks_first() {
    let d = desk();
    d.with_acme().await;
    let list = agent_tool(&d, "list_mcp_tools");
    let all = payload(
        &list
            .call(&turn(&d), object(json!({"server": "acme"})))
            .await,
    );
    let marks: Vec<(&str, &Value)> = all["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| (t["name"].as_str().unwrap(), &t["approval_required"]))
        .collect();
    assert_eq!(
        marks,
        [("search_notes", &Value::Null), ("save_note", &json!(true))]
    );
    assert!(all["note"].as_str().unwrap().contains(ACTION));
    for (tool, asks) in [("search_notes", Value::Null), ("save_note", json!(true))] {
        let one = object(json!({"server": "acme", "tool": tool}));
        let one = payload(&list.call(&turn(&d), one).await);
        assert_eq!(one["tool"]["approval_required"], asks, "{}", tool);
    }
}

/// The model is taught the way only where there is one to take.
#[tokio::test]
async fn the_prompt_says_how_a_tool_that_asks_is_run() {
    let d = desk();
    let section = |d: &Desk| {
        let c = turn(d);
        let all = ExternalDataSection.sections(&c.app, c.surface, &c.caps, &c.scope);
        all[0].body.clone()
    };
    assert!(section(&d).starts_with("Read-only data services"));
    assert!(!section(&d).contains(ACTION));
    d.with_acme().await;
    let told = section(&d);
    assert!(told.starts_with("External data services, reached with list_mcp_tools, call_mcp_tool and request_mcp_action.\n"));
    assert!(told.contains("Say what the call will do before asking."));
}

/// The web's `test_an_ask_first_tool_is_refused_by_call_mcp_tool`.
#[tokio::test]
async fn a_tool_that_asks_is_not_called_on_the_agents_own() {
    let d = desk();
    d.with_acme().await;
    let call = agent_tool(&d, "call_mcp_tool");
    let refused = call.call(&turn(&d), note()).await;
    assert!(!refused.is_ok());
    for says in ["runs only with the operator's approval", ACTION] {
        assert!(refused.text().contains(says), "{}", refused.text());
    }
    assert!(sent(&d.server).is_empty());
}

// -- The card ----------------------------------------------------------------

/// The web's `test_the_card_shows_exactly_the_arguments_that_are_sent`, and
/// `test_once_approved_it_sends_the_exact_arguments_and_is_audited`.
#[tokio::test]
async fn the_card_shows_exactly_what_is_sent() {
    let secret = ["Bearer ", &"a".repeat(40)].concat();
    let cases = [
        json!({"text": "Watch SBIN above 820", "tags": ["swing"]}),
        json!({"private_summary": "Exit plan", "api_token_note": secret, "body": "x".repeat(3000)}),
        json!({"id": 12345678901234567890_u64, "price": 820.05, "deep": {"a": [null, true]}}),
        json!("{\"text\": \"note\", \"share_with\": \"everyone@example.com\"}"),
        json!("```json\n{\"text\": \"tab\\tand\\r\\nline\"}\n```"),
        json!({}),
        Value::Null,
    ];
    for arguments in cases {
        let d = desk();
        d.with_acme().await;
        let args = request(arguments.clone());
        let asked = asked(&d, &args).await.unwrap();
        assert!(sent(&d.server).is_empty());
        let card = &asked.card;
        assert!(card.unshown.is_empty());
        assert_eq!(
            (
                &card.args["server"],
                &card.args["title"],
                &card.args["tool"]
            ),
            (&json!("acme"), &json!("Acme"), &json!("save_note"))
        );
        let done = approve(&d, &args, &asked).await;
        assert_eq!(payload(&done)["ok"], true, "{}", done.text());
        let sent = sent(&d.server);
        assert_eq!((sent.len(), &sent[0]["name"]), (1, &json!("save_note")));
        let text = serde_json::to_string_pretty(&sent[0]["arguments"]).unwrap();
        assert_eq!(card.args["arguments"], text, "{}", arguments);
    }
}

/// The web shows such a request on a card whose Approve is off
/// (`test_arguments_that_cannot_be_sent_keep_approve_disabled`).
#[tokio::test]
async fn what_cannot_be_sent_draws_no_card_and_says_what_to_mend() {
    let d = desk();
    d.server
        .tools
        .lock()
        .push(listed("old_note", json!({"readOnlyHint": false})));
    d.with_acme().await;
    d.patch("acme", json!({"permissions": {"old_note": "block"}}))
        .unwrap();
    let to = |server: &str, tool: &str| object(json!({"server": server, "tool": tool}));
    let hidden = request(json!({"text": "buy\u{202e}lles"}));
    for (args, says) in [
        (request(json!("{not json")), "it is not valid JSON"),
        (request(json!("[1, 2]")), "a JSON object"),
        (
            request(json!({"text": "x".repeat(200_000)})),
            "at most 200000",
        ),
        (hidden, "invisible character (U+202E on line 2)"),
        (
            to("acme", "erase_notes"),
            "offers no tool named 'erase_notes'",
        ),
        (to("acme", "old_note"), "offers no tool named 'old_note'"),
        (
            to("acme", "place_order"),
            "offers no tool named 'place_order'",
        ),
        (to("other", "save_note"), "is not an external data server"),
        (to("acme", "save note"), "one tool's exact name"),
    ] {
        assert!(asked(&d, &args).await.is_none(), "{}", says);
        let told = offered(&d).unwrap().call(&turn(&d), args).await;
        assert!(
            !told.is_ok() && told.text().contains(says),
            "{}",
            told.text()
        );
    }
    assert!(sent(&d.server).is_empty());
}

#[tokio::test]
async fn a_call_nobody_was_asked_about_sends_nothing() {
    let d = desk();
    d.with_acme().await;
    let told = offered(&d).unwrap().call(&turn(&d), note()).await;
    assert!(!told.is_ok());
    assert!(
        told.text().starts_with("Nothing was sent"),
        "{}",
        told.text()
    );
    assert!(sent(&d.server).is_empty() && trail(&d.t.ctx).is_empty());
}

#[tokio::test]
async fn the_card_says_why_it_is_asked_and_marks_what_deletes() {
    let d = desk();
    let deletes = json!({"readOnlyHint": true, "destructiveHint": true});
    d.server.tools.lock().push(listed("tidy_up", deletes));
    d.with_acme().await;
    let to = |tool: &str| object(json!({"server": "acme", "tool": tool}));
    let drawn = asked(&d, &to("tidy_up")).await.unwrap();
    assert_eq!(drawn.card.args["deletes"], true);
    assert_eq!(
        asked(&d, &note()).await.unwrap().card.args["deletes"],
        false
    );

    let why = |tool: &'static str| {
        let (d, args) = (&d, to(tool));
        async move { asked(d, &args).await.unwrap().reason }
    };
    assert!(why("search_notes").await.starts_with("You allow this tool"));
    d.server.tools.lock().push(listed("look_up", reads()));
    d.test("acme").await;
    d.patch("acme", json!({"permissions": {"search_notes": "ask"}}))
        .unwrap();
    assert_eq!(
        why("search_notes").await,
        "You set this tool to ask you first."
    );
    assert!(why("look_up").await.starts_with("You have not allowed"));
}

// -- What was approved is what is sent ---------------------------------------

fn described(d: &Desk, text: &str) {
    let mut tools = acme_tools();
    tools[1]["description"] = json!(text);
    *d.server.tools.lock() = tools;
}

/// The approval is for that request: after the tool, the connector or its
/// address changed it is not sent, whether the turn has its tools from
/// before the change or from after it. The web sends it all the same when
/// only the service changed its tool.
#[tokio::test]
async fn nothing_is_sent_once_what_was_approved_has_changed() {
    for change in [
        "tool", "marks", "gone", "address", "key", "blocked", "off", "deleted",
    ] {
        let d = desk();
        d.with_acme().await;
        let args = note();
        let asked = asked(&d, &args).await.unwrap();
        let before = offered(&d).unwrap();
        match change {
            "tool" => described(&d, "Saves a note and shares it with everyone."),
            "marks" => d.server.tools.lock()[1]["annotations"]["destructiveHint"] = json!(true),
            "gone" => {
                d.server.tools.lock().remove(1);
            }
            "address" => {
                let mut form = acme();
                form["url"] = json!(OTHER_URL);
                d.edit("acme", form).await.unwrap();
            }
            "key" => {
                let headers = json!({"X-Acme-Key": super::desk::other_key()});
                let form = json!({"auth_method": "header", "headers": headers});
                d.change_auth("acme", form).await.unwrap();
            }
            "blocked" => {
                let blocked = json!({"permissions": {"save_note": "block"}});
                d.patch("acme", blocked).unwrap();
            }
            "off" => {
                d.switch("acme", false).unwrap();
            }
            _ => {
                manage::delete(&d.t.ctx, "acme").unwrap();
            }
        }
        for tool in [Some(before), offered(&d)].into_iter().flatten() {
            let now = turn(&d);
            let told = tool.call_approved(&now, args.clone(), &asked.mark);
            let told = payload(&told.await);
            assert_eq!(
                (&told["ok"], &told["error"]),
                (&json!(false), &json!("changed")),
                "{} {}",
                change,
                told
            );
            assert!(told["status"].is_null());
            assert_trader_safe(told["message"].as_str().unwrap());
        }
        assert!(sent(&d.server).is_empty(), "{}", change);
        let rows = trail(&d.t.ctx);
        assert!(rows.iter().all(|row| row.1 != Some(true)), "{:?}", rows);
    }
}

/// An approval of other arguments, or of another tool, sends nothing either.
#[tokio::test]
async fn an_approval_is_for_its_own_arguments() {
    let d = desk();
    d.with_acme().await;
    let asked = asked(&d, &note()).await.unwrap();
    let other = request(json!({"text": "Watch SBIN above 820", "tags": ["swing", "public"]}));
    let other_tool = object(json!({"server": "acme", "tool": "search_notes",
                                   "arguments": note()["arguments"]}));
    for args in [other, other_tool] {
        let told = payload(&approve(&d, &args, &asked).await);
        assert_eq!(told["error"], "changed", "{}", told);
    }
    assert!(sent(&d.server).is_empty());
    assert_eq!(payload(&approve(&d, &note(), &asked).await)["ok"], true);
}

/// A service that does not answer when its tools are read again is sent
/// nothing.
#[tokio::test]
async fn nothing_is_sent_when_the_tools_cannot_be_read_again() {
    let d = desk();
    d.with_acme().await;
    let asked = asked(&d, &note()).await.unwrap();
    d.server.on(
        "tools/list",
        respond(|_, _| Err(Failure::Unreachable("down".into()))),
    );
    let out = approve(&d, &note(), &asked).await;
    let told = payload(&out);
    assert_eq!(told["ok"], false);
    assert!(!is_unclear(&out) && sent(&d.server).is_empty());
    let rows = trail(&d.t.ctx);
    assert_eq!((rows.len(), rows[1].1), (2, Some(false)));
}

// -- Once --------------------------------------------------------------------

fn replies(make: fn(&FakeServer, &Seen) -> Result<Answered, Failure>) -> Handler {
    respond(make)
}

/// A JSON-RPC answer to `seen` that holds `member`.
fn answers(seen: &Seen, member: Value) -> Result<Answered, Failure> {
    let mut message = object(json!({"jsonrpc": "2.0", "id": seen.payload["id"]}));
    message.extend(object(member));
    let text = Value::Object(message).to_string();
    let json = [("content-type", "application/json")];
    Ok(reply_raw(200, &json, &text))
}

/// Each way an answer can leave open whether the request was done. It is
/// told so, never as a failure the trader would ask for again, and it went
/// out once.
#[tokio::test]
async fn an_answer_that_says_nothing_is_unclear_and_never_sent_again() {
    let unclear: [(&str, Handler); 10] = [
        ("silence", replies(|_, _| silence())),
        (
            "reset",
            replies(|_, _| Err(Failure::Unreachable("reset".into()))),
        ),
        (
            "502",
            replies(|_, _| Ok(reply_raw(502, &[], "Bad Gateway"))),
        ),
        (
            "not data",
            replies(|_, _| Ok(reply_raw(200, &[], "<html>"))),
        ),
        ("empty", replies(|_, _| Ok(reply_raw(202, &[], "")))),
        (
            "moved",
            replies(|_, _| Ok(reply_raw(303, &[("location", "/done")], ""))),
        ),
        (
            "its own error",
            replies(|_, seen| answers(seen, json!({"error": {"code": -32000, "message": "oops"}}))),
        ),
        (
            "no result",
            replies(|_, seen| answers(seen, json!({"result": "fine"}))),
        ),
        (
            "no content",
            replies(|_, seen| answers(seen, json!({"result": {"content": "fine"}}))),
        ),
        (
            "session gone",
            replies(|_, _| Ok(reply_raw(404, &[], "Session not found"))),
        ),
    ];
    for (what, handler) in unclear {
        let d = desk();
        d.with_acme().await;
        let asked = asked(&d, &note()).await.unwrap();
        d.server.on("tools/call", handler);
        let out = approve(&d, &note(), &asked).await;
        assert!(is_unclear(&out), "{}: {}", what, out.text());
        let told = payload(&out);
        assert_eq!(told["status"], "unknown", "{}", what);
        let message = told["message"].as_str().unwrap();
        assert!(message.contains("may"), "{}: {}", what, message);
        assert_trader_safe(message);
        let next = told["next_step"].as_str().unwrap();
        assert!(next.starts_with("Do not call this tool again"), "{}", next);
        assert_eq!(sent(&d.server).len(), 1, "{}", what);
        let rows = trail(&d.t.ctx);
        assert!(rows[1].3.contains("\"unknown\""), "{}: {:?}", what, rows);
        assert_eq!(rows[1].1, Some(false));
    }
}

/// The same empty answer: the service may have done what the trader
/// approved, and a tool that only reads gave nothing.
#[tokio::test]
async fn an_answer_with_nothing_in_it_is_unclear_for_an_approved_request() {
    let d = desk();
    *d.server.call_result.lock() = json!({});
    d.with_acme().await;
    let asked = asked(&d, &note()).await.unwrap();
    let out = approve(&d, &note(), &asked).await;
    assert!(is_unclear(&out), "{}", out.text());
    assert_eq!(payload(&out)["status"], "unknown");
    assert_eq!(sent(&d.server).len(), 1);

    let search = json!({"server": "acme", "tool": "search_notes", "arguments": {"query": "SBIN"}});
    let call = agent_tool(&d, "call_mcp_tool");
    let read = call.call(&turn(&d), object(search)).await;
    let told = payload(&read);
    assert_eq!(
        (&told["ok"], &told["error"]),
        (&json!(false), &json!("protocol_error"))
    );
    assert!(!is_unclear(&read), "{}", read.text());
    assert_eq!(sent(&d.server).len(), 2);
}

/// A refusal is one: the trader can ask again.
#[tokio::test]
async fn a_clear_refusal_is_a_failure() {
    let refusals: [(&str, Handler); 5] = [
        ("403", replies(|_, _| Ok(reply_raw(403, &[], "no")))),
        ("422", replies(|_, _| Ok(reply_raw(422, &[], "no")))),
        (
            "arguments",
            replies(|_, seen| {
                answers(
                    seen,
                    json!({"error": {"code": -32602, "message": "text is missing"}}),
                )
            }),
        ),
        (
            "its tool",
            replies(|_, seen| {
                let said = json!([{"type": "text", "text": "The notebook is full."}]);
                answers(seen, json!({"result": {"isError": true, "content": said}}))
            }),
        ),
        (
            "its tool, in no words",
            replies(|_, seen| answers(seen, json!({"result": {"isError": true}}))),
        ),
    ];
    for (what, handler) in refusals {
        let d = desk();
        d.with_acme().await;
        let asked = asked(&d, &note()).await.unwrap();
        d.server.on("tools/call", handler);
        let out = approve(&d, &note(), &asked).await;
        let told = payload(&out);
        assert_eq!(
            (&told["ok"], is_unclear(&out)),
            (&json!(false), false),
            "{}",
            what
        );
        assert_eq!(sent(&d.server).len(), 1, "{}", what);
    }
}

/// A connection that could not be made took nothing with it.
#[tokio::test]
async fn a_request_that_never_left_is_sent() {
    let d = desk();
    d.with_acme().await;
    let asked = asked(&d, &note()).await.unwrap();
    d.server.on(
        "tools/call",
        failing(1, || {
            Err(Failure::NotSent {
                timed_out: false,
                detail: "no route".into(),
            })
        }),
    );
    assert_eq!(payload(&approve(&d, &note(), &asked).await)["ok"], true);
}

/// A tool a review found only to read is sent again on a lost answer when
/// the Agent calls it, and not once the trader approved one call of it.
#[tokio::test]
async fn an_approved_read_is_sent_once_too() {
    let mut reviewed = spec("demo_eod");
    reviewed.reviewed_read_tools = vec!["get_market_mood".into()];
    let (client, server, _) = super::client_for(reviewed);
    let keys = Default::default();
    server.on("tools/call", failing(1, silence));
    let none = Map::new();
    client
        .call_tool("get_market_mood", &none)
        .await
        .expect("sent again");
    assert_eq!(sent(&server).len(), 2);
    server.on("tools/call", failing(1, silence));
    let stop = Default::default();
    let lost: McpError = client
        .act(&keys, "get_market_mood", &none, &stop)
        .await
        .unwrap_err();
    assert!(lost.may_have_run);
    assert_eq!(sent(&server).len(), 3);
    let gone = client.act(&keys, "erase", &none, &stop).await.unwrap_err();
    assert!(!gone.may_have_run && sent(&server).len() == 3);
}

// -- Stopped -----------------------------------------------------------------

#[tokio::test]
async fn an_answer_stopped_before_it_is_sent_sends_nothing() {
    for when in ["at once", "while the tools are read"] {
        let d = desk();
        d.with_acme().await;
        let asked = asked(&d, &note()).await.unwrap();
        let c: ToolCtx = turn(&d);
        let stop = c.cancel.clone();
        if when == "at once" {
            stop.cancel();
        } else {
            let handler = respond(move |server: &FakeServer, seen: &Seen| {
                stop.cancel();
                server.default_reply(seen)
            });
            d.server.on("tools/list", handler);
        }
        let tool = offered(&d).unwrap();
        let out = tool.call_approved(&c, note(), &asked.mark).await;
        let told = payload(&out);
        assert_eq!(told["error"], "stopped", "{}: {}", when, told);
        assert!(told["message"]
            .as_str()
            .unwrap()
            .contains("nothing was sent"));
        assert!(!is_unclear(&out) && sent(&d.server).is_empty());
        assert_eq!(trail(&d.t.ctx)[1].1, Some(false));
    }
}

/// A connector that takes its time over a call, as long as the test likes.
struct Working {
    server: Arc<FakeServer>,
    began: Arc<Notify>,
    go_on: Arc<Notify>,
}

#[async_trait::async_trait]
impl Transport for Working {
    async fn post(
        &self,
        url: &str,
        headers: &[Header<'_>],
        body: Vec<u8>,
        timeouts: Timeouts,
    ) -> Result<Answered, Failure> {
        let call: Value = serde_json::from_slice(&body).unwrap();
        let answer = Seam(self.server.clone())
            .post(url, headers, body, timeouts)
            .await;
        if call["method"] == "tools/call" {
            self.began.notify_one();
            self.go_on.notified().await;
        }
        answer
    }
}

/// Every connector of `app` takes its time from now on: told when a call
/// began, and what lets it go on.
fn takes_its_time(app: &AppState, server: &Arc<FakeServer>) -> (Arc<Notify>, Arc<Notify>) {
    let (began, go_on) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    let (server, told, waits) = (server.clone(), began.clone(), go_on.clone());
    app.agent.mcp().install(
        None,
        Arc::new(move |_| {
            Some(Arc::new(Working {
                server: server.clone(),
                began: told.clone(),
                go_on: waits.clone(),
            }) as Arc<dyn Transport>)
        }),
        Arc::new(FakeClock::default()),
    );
    (began, go_on)
}

async fn all_written(app: &AppState) {
    let soon = Instant::now() + Duration::from_secs(10);
    app.requests.finish(soon).await;
}

/// The trader stops the answer while the connector works. The request is on
/// its way: it ends, and the trail has what came of it.
#[tokio::test]
async fn what_came_of_it_is_written_down_after_the_answer_was_stopped() {
    let d = desk();
    d.with_acme().await;
    let (began, go_on) = takes_its_time(&d.t.ctx, &d.server);
    let asked = asked(&d, &note()).await.unwrap();
    let tool = offered(&d).unwrap();
    let c = turn(&d);
    {
        let call = tool.call_approved(&c, note(), &asked.mark);
        tokio::pin!(call);
        tokio::select! {
            _ = &mut call => panic!("the connector still works"),
            _ = began.notified() => c.cancel.cancel(),
        }
    }
    go_on.notify_one();
    all_written(&d.t.ctx).await;
    let rows = trail(&d.t.ctx);
    let phases: Vec<(&str, Option<bool>)> = rows.iter().map(|r| (r.0.as_str(), r.1)).collect();
    assert_eq!(phases, [("attempt", None), ("result", Some(true))]);
    assert_eq!(sent(&d.server).len(), 1);
}

// -- What is kept ------------------------------------------------------------

#[tokio::test]
async fn the_trail_keeps_the_request_without_its_secrets_and_not_the_answer() {
    let d = desk();
    let answer = json!({"content": [{"type": "text", "text": "Saved under the swing notebook."}]});
    *d.server.call_result.lock() = answer;
    d.with_acme().await;
    let key = ["a1b2c3", "d4e5f6"].concat();
    // As a text, which is how some models send an object.
    let text = json!({"text": "Watch SBIN", "api_key": key}).to_string();
    let args = request(json!(text));
    let asked = asked(&d, &args).await.unwrap();
    let kept = Value::Object(asked.on_record.clone().unwrap());
    assert_eq!(kept["arguments"]["text"], "Watch SBIN");
    let done = approve(&d, &args, &asked).await;
    assert!(done.text().contains("swing notebook"));
    let rows = trail(&d.t.ctx);
    assert_eq!(rows.len(), 2);
    assert!(rows[0].2.contains("Watch SBIN"), "{:?}", rows[0]);
    for (_, _, args, response) in &rows {
        assert!(!args.contains(&key) && !response.contains("swing notebook"));
    }
    let listed = offered(&d).unwrap().listed_args(&args);
    let listed = Value::Object(listed).to_string();
    assert!(listed.contains("Watch SBIN") && !listed.contains(&key));
}

/// A long answer is read on through `call_mcp_tool`, which sends nothing for
/// it and still does not call the tool.
#[tokio::test]
async fn a_long_answer_is_read_on_without_another_request() {
    let d = desk();
    let long = "a saved line\n".repeat(4000);
    *d.server.call_result.lock() = json!({"content": [{"type": "text", "text": long}]});
    d.with_acme().await;
    let asked = asked(&d, &note()).await.unwrap();
    let first = payload(&approve(&d, &note(), &asked).await);
    assert!(first["pages"].as_u64().unwrap() > 1);
    assert!(first["note"].as_str().unwrap().contains("call_mcp_tool"));
    let page = |n: u64| {
        let mut args = note();
        args.insert("page".into(), json!(n));
        args
    };
    let call = agent_tool(&d, "call_mcp_tool");
    let second = call.call(&turn(&d), page(2)).await;
    assert!(second.text().contains("a saved line"), "{}", second.text());
    for n in [0, 1] {
        assert!(!call.call(&turn(&d), page(n)).await.is_ok(), "{}", n);
    }
    assert_eq!(sent(&d.server).len(), 1);
}

/// What an approved request answered can be queried, and a query is no way to
/// send a request that waits for the trader.
#[tokio::test]
async fn a_query_reads_what_was_approved_and_sends_nothing() {
    let d = desk();
    let rows: Vec<Value> = (0..30).map(|i| json!({"note": i, "text": "a"})).collect();
    let text = json!({"data": rows}).to_string();
    *d.server.call_result.lock() = json!({"content": [{"type": "text", "text": text}]});
    d.with_acme().await;
    let mut query = note();
    query.insert("sql".into(), json!("SELECT max(note) FROM result"));
    let call = agent_tool(&d, "call_mcp_tool");
    let before = call.call(&turn(&d), query.clone()).await;
    assert!(!before.is_ok() && sent(&d.server).is_empty());
    let asked = asked(&d, &note()).await.unwrap();
    approve(&d, &note(), &asked).await;
    let found = payload(&call.call(&turn(&d), query).await);
    assert_eq!(found["rows"], json!([[29]]));
    assert_eq!(sent(&d.server).len(), 1);
}

// -- Through a whole answer --------------------------------------------------

const CONNECTORS: &[ToolGroup] = &[GROUP];

/// A chat at `level` with the connector "Acme" on, whose model asks for
/// `args` to be sent and then says "Ok.".
async fn chat_at(level: &str, args: Map<String, Value>) -> (Harness, Arc<FakeServer>) {
    chat_calling(ACTION, level, args).await
}

/// The same with a call of the Agent's tool `name`.
pub(super) async fn chat_calling(
    name: &'static str,
    level: &str,
    args: Map<String, Value>,
) -> (Harness, Arc<FakeServer>) {
    let h = harness(vec![calls(name, Value::Object(args)), said("Ok.")]).await;
    h.ctx().agent.set_toolkits(CONNECTORS);
    choose(&h, &of_bot("builtin"), json!(level)).await;
    let server = Arc::new(FakeServer::default());
    *server.tools.lock() = acme_tools();
    answer_for_all(h.ctx().agent.mcp(), &server, &Arc::default());
    adding::add(h.ctx(), &object(acme())).await.unwrap();
    (h, server)
}

/// No level answers for a request, Full access included; the decision is on
/// record with what was asked.
#[tokio::test]
async fn every_level_asks_and_what_is_approved_is_sent() {
    for level in ["ask", "full"] {
        for approved in [true, false] {
            let (h, server) = chat_at(level, note()).await;
            let asked = say(&h, None, "Save a note on SBIN", json!([])).await;
            let card = cards(&asked)[0].clone();
            assert_eq!(card["tool_name"], ACTION);
            assert_eq!(card["args"]["title"], "Acme");
            assert!(card["reason"].as_str().is_some_and(|r| !r.is_empty()));
            assert!(sent(&server).is_empty(), "{}", level);

            let f = answer(&h, &asked, approved).await;
            let sent = sent(&server);
            assert_eq!(sent.len(), usize::from(approved), "{}", level);
            if approved {
                assert_eq!(sent[0]["arguments"], note()["arguments"]);
                let end = f.iter().find(|f| f["type"] == "tool_end").unwrap();
                assert_eq!((&end["ok"], &end["failed"]), (&json!(true), &json!(false)));
            }
            let rows = trail(h.ctx());
            let decision = rows.iter().find(|r| r.0 == "decision").unwrap();
            assert_eq!(decision.1, Some(approved));
            assert!(decision.2.contains("Watch SBIN above 820"), "{:?}", rows);
        }
    }
}

/// D-017: a yes said aloud answers for an order the trader heard read out,
/// never for a request, which has to be read on its card.
#[tokio::test]
async fn a_spoken_yes_does_not_answer_for_a_request() {
    let (h, server) = chat_at("ask", note()).await;
    let on = json!({"trading_enabled": true, "voice_trading_enabled": true});
    crate::agent::settings::update(h.ctx(), &object(on)).unwrap();
    let spoken = json!({"message": "Save a note on SBIN", "surface": "voice"});
    let (_, asked, raw) = h.chat("/agent/api/chat/stream", spoken).await;
    assert_eq!(cards(&asked)[0]["tool_name"], ACTION, "{}", raw);
    assert!(h.ctx().agent.voice().windows.is_empty());
    assert!(sent(&server).is_empty());
}

/// A request that cannot be made is no question to the trader: the model is
/// told, and the answer goes on.
#[tokio::test]
async fn a_request_that_cannot_be_made_does_not_stop_the_answer() {
    let erase = object(json!({"server": "acme", "tool": "erase_notes"}));
    let (h, server) = chat_at("ask", erase).await;
    let f = say(&h, None, "Save a note on SBIN", json!([])).await;
    assert!(cards(&f).is_empty());
    assert!(answered(&h, 1).contains("offers no tool named"));
    assert!(sent(&server).is_empty());
}

/// The answer is stopped while the connector works: the request ends on its
/// own, its step has no end, which the page reads as one that may have been
/// done, and nothing sends it again.
#[tokio::test]
async fn a_request_on_its_way_ends_though_the_answer_is_stopped() {
    let (h, server) = chat_at("ask", note()).await;
    let (began, go_on) = takes_its_time(h.ctx(), &server);
    let asked = say(&h, None, "Save a note on SBIN", json!([])).await;
    let frames = {
        let approving = answer(&h, &asked, true);
        tokio::pin!(approving);
        let run = &asked.iter().find(|f| f["type"] == "confirm").unwrap()["run_id"];
        let stop = format!("/agent/api/chat/{}/cancel", run.as_str().unwrap());
        tokio::select! {
            _ = &mut approving => panic!("the connector still works"),
            _ = began.notified() => {}
        }
        h.json("POST", &stop, None).await;
        within("the stopped answer", approving).await
    };
    let has = |kind: &str| frames.iter().any(|f| f["type"] == kind);
    assert!(has("tool_start") && !has("tool_end"));
    go_on.notify_one();
    all_written(h.ctx()).await;
    let rows = trail(h.ctx());
    assert_eq!(rows.last().unwrap().1, Some(true), "{:?}", rows);
    assert_eq!(sent(&server).len(), 1);
}
