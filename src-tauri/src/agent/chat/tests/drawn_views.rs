//! What `render_ui` draws, beside what else a chat does: a question to the
//! trader, a message taken into the answer, the tool directory, a summary, a
//! fresh start, and a bot that is archived, deleted or cannot be read. A view
//! is stored with its answer, and reads and keeps picks for its chat's bot
//! for as long as the chat is there.

use super::bots::{change, live, made, said, Live};
use super::follow_ups::{answered, steer};
use super::live::{asked_until_words, chat_of, held, idle};
use super::*;
use crate::agent::tools::{ask, openui, show_data};

const VIEW: &str = "root = Col([t])\nt = Title(\"Moves\")";
const PAGE: &str = "https://www.nseindia.com/a";
const STREAM: &str = "/agent/api/chat/stream";

/// A call of `render_ui` with `program`.
fn draw(id: &'static str, program: &str) -> (&'static str, &'static str, String) {
    (id, "render_ui", json!({"markup": program}).to_string())
}

/// A view that cites [`PAGE`].
fn citing() -> String {
    format!("root = Col([t, s])\nt = Title(\"Moves\")\ns = WebSources([{{url: \"{PAGE}\", title: \"NSE\"}}])")
}

/// The views among the entries of a stream or of a stored answer.
fn views(entries: &Value) -> Vec<Value> {
    let entries = entries.as_array().cloned().unwrap_or_default();
    entries.into_iter().filter(|e| e["type"] == "ui").collect()
}

/// What the model was answered to the calls of its last message.
fn told(h: &Harness) -> Vec<String> {
    let sent = h.fake.sent();
    let messages = sent.last().unwrap()["messages"].as_array().unwrap().clone();
    let mut told: Vec<String> = messages
        .iter()
        .rev()
        .take_while(|m| m["role"] == "tool")
        .map(|m| m["content"].as_str().unwrap().to_string())
        .collect();
    told.reverse();
    told
}

/// Opens a page, which a view of the same answer may cite.
struct Open(ToolSpec);

#[async_trait]
impl AgentTool for Open {
    fn spec(&self) -> &ToolSpec {
        &self.0
    }
    async fn call(&self, ctx: &ToolCtx, _: Map<String, Value>) -> ToolOutcome {
        ctx.pages.note(PAGE);
        ToolOutcome::json(&json!({"opened": PAGE}))
    }
}

fn open(_: &ToolCtx) -> Vec<Arc<dyn AgentTool>> {
    vec![Arc::new(Open(ToolSpec {
        name: "open_page",
        description: "Opens a page.".into(),
        parameters: json!({"type": "object", "properties": {}, "required": []}),
        needs_approval: false,
    }))]
}

const WITH_QUESTIONS: &[ToolGroup] = &[openui::GROUP, ask::GROUP];

/// `draw` of [`TEST_TOOLKITS`] stands behind the directory.
pub(super) const WITH_DIRECTORY: &[ToolGroup] = &[
    ToolGroup { ..TEST_TOOLKITS[0] },
    openui::GROUP,
    show_data::GROUP,
];

const WITH_PAGES: &[ToolGroup] = &[
    ToolGroup {
        build: open,
        ..TEST_TOOLKITS[0]
    },
    openui::GROUP,
];

/// Both are shown and stored, in the order the model asked for them, and the
/// answer ends with the question.
#[tokio::test]
async fn a_view_and_a_question_in_one_answer_are_both_shown_and_kept() {
    let question =
        json!({"questions": [{"question": "Which one?", "options": ["SBIN", "INFY"]}]}).to_string();
    let calls = vec![draw("c1", VIEW), ("c2", "ask_trader", question)];
    let h = harness(vec![Reply::Calls(calls)]).await;
    h.ctx().agent.set_toolkits(WITH_QUESTIONS);
    let (_, f, raw) = h.chat(STREAM, json!({"message": "Who moved?"})).await;
    idle(&h).await;
    let shown: Vec<String> = types(&f)
        .into_iter()
        .filter(|t| ["ui", "question", "done"].contains(&t.as_str()))
        .collect();
    assert_eq!(shown, ["ui", "question", "done"], "{}", raw);
    let chat = f[0]["conversation_id"].as_i64().unwrap();
    let stored = chat_of(&h, chat).await;
    let notices = &stored["messages"][1]["notices"];
    let drawn = views(&json!(f));
    assert_eq!(
        views(notices),
        [json!({"type": "ui", "content": VIEW, "view": drawn[0]["view"]})]
    );
    let asked = notices.as_array().unwrap().iter();
    assert_eq!(asked.filter(|n| n["type"] == "question").count(), 1);
    assert_eq!(h.fake.sent().len(), 1, "the model is asked nothing more");
}

/// `draw` has a line in the directory beside the view tools, which are sent
/// whole: `call_tool` finds neither, so no view comes that way, and one asked
/// for by its own name goes through the check like any other.
#[tokio::test]
async fn no_view_is_drawn_through_the_directory() {
    let through =
        |tool: &str, arguments: Value| json!({"name": tool, "arguments": arguments}).to_string();
    let map = "root = Dashboard([Section(\"\", [Row([Card(\"\", [GeoMap([\"India\"], [1])], \"full\")])])])";
    let calls = vec![
        (
            "c1",
            "call_tool",
            through("render_ui", json!({"markup": VIEW})),
        ),
        (
            "c2",
            "call_tool",
            through("show_data", json!({"shape": "change"})),
        ),
        draw("c3", map),
        draw("c4", VIEW),
    ];
    let h = harness(vec![Reply::Calls(calls), said("Drawn.")]).await;
    h.ctx().agent.set_toolkits(WITH_DIRECTORY);
    let (_, f, raw) = h.chat(STREAM, json!({"message": "Who moved?"})).await;
    assert_eq!(views(&json!(f)).len(), 1, "{}", raw);
    assert!(!types(&f).contains(&"viz".to_string()), "{}", raw);
    let told = told(&h);
    for (n, tool) in ["render_ui", "show_data"].into_iter().enumerate() {
        let why =
            format!("There is no tool named {tool} behind call_tool. The ones there are: draw.");
        assert_eq!(told[n], why);
    }
    assert!(
        told[2].contains("OpenAlgo Desktop shows none"),
        "{}",
        told[2]
    );
    assert!(told[3].contains("Rendered the view"), "{}", told[3]);
}

/// A chart is counted once for the answer, by whichever name it was asked.
#[tokio::test]
async fn charts_asked_for_by_name_and_through_the_directory_share_one_count() {
    let symbol = json!({"symbol": "INFY"});
    let through = json!({"name": "draw", "arguments": symbol}).to_string();
    let calls = ["c1", "c2", "c3", "c4", "c5", "c6"]
        .into_iter()
        .enumerate()
        .map(|(n, id)| match n % 2 {
            0 => (id, "call_tool", through.clone()),
            _ => (id, "draw", symbol.to_string()),
        })
        .collect();
    let h = harness(vec![Reply::Calls(calls), said("Drawn.")]).await;
    h.ctx().agent.set_toolkits(TEST_TOOLKITS);
    let (_, f, raw) = h.chat(STREAM, json!({"message": "draw INFY"})).await;
    let of = |kind: &str| types(&f).iter().filter(|t| *t == kind).count();
    assert_eq!((of("tool_end"), of("viz")), (6, 4), "{}", raw);
}

/// A message taken in carries the same answer on: a page opened before it may
/// still be cited, and each stored half has the views it drew. A page of an
/// earlier answer is no page of this one.
#[tokio::test]
async fn a_message_taken_in_keeps_the_pages_and_an_answer_after_it_does_not() {
    let (words, go_on) = held("One", said("."));
    let opens = ("c1", "open_page", "{}".to_string());
    let h = harness(vec![
        Reply::Calls(vec![opens, draw("c2", VIEW)]),
        words,
        Reply::Calls(vec![draw("c3", &citing()), draw("c4", VIEW)]),
        said("Two."),
        Reply::Calls(vec![draw("c5", &citing())]),
        said("I cannot."),
    ])
    .await;
    h.ctx().agent.set_toolkits(WITH_PAGES);
    let (chat, body) = asked_until_words(&h, json!({"message": "Who moved?"})).await;
    assert_eq!(steer(&h, chat, "And the source?").await["action"], "steer");
    go_on.notify_one();
    within("the answer", rest(body)).await;
    answered(&h, chat, 2).await;
    let stored = chat_of(&h, chat).await;
    let of = |n: usize| views(&stored["messages"][n]["notices"]);
    assert_eq!((of(1).len(), of(3).len()), (1, 2), "{}", stored);
    assert_eq!(of(3)[0]["pages"], json!([PAGE]));

    let again = json!({"message": "Again", "conversation_id": chat});
    let (_, f, raw) = h.chat(STREAM, again).await;
    assert_eq!(views(&json!(f)).len(), 0, "{}", raw);
    let told = told(&h);
    assert!(told[0].contains(PAGE), "{}", told[0]);
}

/// The status of a view's read, and its answer.
async fn read(h: &Harness, chat: i64, name: &str, args: Value) -> (u16, Value) {
    let body = json!({"conversation_id": chat, "tool": name, "args": args});
    let (status, v) = h.json("POST", "/agent/api/view-data", Some(body)).await;
    (status.as_u16(), v)
}

/// The view still reads SBIN at the broker, and what is picked in it is
/// stored with the answer that drew it.
async fn works(h: &Harness, chat: i64, view: &str, interval: &str) {
    let sbin = json!({"symbol": "SBIN", "exchange": "NSE"});
    let (status, v) = read(h, chat, "quotes", sbin).await;
    assert_eq!(
        (status, &v["data"]["quote"]["ltp"]),
        (200, &json!(800.0)),
        "{}",
        v
    );
    let picked = json!({"$tf": interval});
    let path = format!("/agent/api/views/{}/{}/state", chat, view);
    let (status, v) = h.json("PUT", &path, Some(json!({"state": picked}))).await;
    assert_eq!(status, StatusCode::OK, "{}", v);
    let stored = chat_of(h, chat).await;
    let kept = views(&stored["messages"][1]["notices"]);
    assert_eq!(kept[0]["state"], picked, "{}", stored);
}

/// A chat of `bot` whose first answer drew a view: the chat and the view.
async fn drawn_in(live: &Live, bot: Option<i64>) -> (i64, String) {
    let h = &live.h;
    let asked = json!({"message": "Who moved?", "bot_id": bot});
    let (_, f, raw) = h.chat(STREAM, asked).await;
    idle(h).await;
    let drawn = views(&json!(f));
    assert_eq!(drawn.len(), 1, "{}", raw);
    let view = drawn[0]["view"].as_str().unwrap().to_string();
    (f[0]["conversation_id"].as_i64().unwrap(), view)
}

fn drawing(then: Vec<Reply>) -> Vec<Reply> {
    let mut script = vec![Reply::Calls(vec![draw("c1", VIEW)]), said("Here it is.")];
    script.extend(then);
    script
}

/// The model reads nothing from before the divider; the trader's view above
/// it is still the trader's.
#[tokio::test]
async fn a_view_above_a_summary_or_a_fresh_start_still_reads_and_keeps_picks() {
    for way in ["compact", "fresh-start"] {
        let live = live(drawing(vec![said("Yes."), said("They spoke of SBIN.")])).await;
        let h = &live.h;
        let (chat, view) = drawn_in(&live, None).await;
        let more = json!({"message": "Sure?", "conversation_id": chat});
        h.chat(STREAM, more).await;
        idle(h).await;
        works(h, chat, &view, "5m").await;

        let path = format!("/agent/api/conversations/{}/{}", chat, way);
        let (s, v) = h.json("POST", &path, Some(json!({}))).await;
        assert_eq!(s, StatusCode::OK, "{}", v);
        works(h, chat, &view, "15m").await;
        if way == "fresh-start" {
            let divider = json!({"message_id": v["data"]["id"]});
            let (s, v) = h
                .json("POST", &format!("{}/undo", path), Some(divider))
                .await;
            assert_eq!(s, StatusCode::OK, "{}", v);
            works(h, chat, &view, "1h").await;
        }
    }
}

/// An archived bot's chat is read as it was, with its bot's own tools. A
/// deleted bot's chats are the built-in bot's, and so is what a view in them
/// reads: it has every tool, and the account of OpenAlgo's own mode.
#[tokio::test]
async fn a_view_reads_for_an_archived_bot_and_for_the_builtin_one_after_a_delete() {
    let live = live(drawing(vec![])).await;
    let h = &live.h;
    let desk = json!({"name": "Desk", "toolkits": ["market", "openui"], "paper": true});
    let bot = made(h, desk).await;
    let (chat, view) = drawn_in(&live, Some(bot)).await;
    change(h, bot, json!({"archived": true})).await;
    works(h, chat, &view, "5m").await;
    let (status, v) = read(h, chat, "positions", json!({})).await;
    assert_eq!(
        (status, v["message"].as_str().unwrap()),
        (
            403,
            "Desk has its account tools off, so this card cannot read positions."
        )
    );
    assert_eq!(live.at_the_broker(), []);

    let path = format!("/agent/api/bots/{}", bot);
    assert_eq!(h.json("DELETE", &path, None).await.0, StatusCode::OK);
    works(h, chat, &view, "15m").await;
    let (status, v) = read(h, chat, "positions", json!({})).await;
    assert_eq!((status, &v["data"]["mode"]), (200, &json!("live")), "{}", v);
    assert_eq!(v["source"], "Positions");
    assert_eq!(h.fake.sent().len(), 2, "no view asks the model anything");
}

/// Never as the built-in bot, which may read everything.
#[tokio::test]
async fn a_view_reads_nothing_for_a_bot_that_cannot_be_read() {
    for broken in [
        "DELETE FROM ag_bot",
        "UPDATE ag_bot SET toolkits = 'not a list'",
    ] {
        let live = live(drawing(vec![])).await;
        let h = &live.h;
        let desk = json!({"name": "Desk", "toolkits": ["market", "openui"]});
        let bot = made(h, desk).await;
        let (chat, _) = drawn_in(&live, Some(bot)).await;
        h.ctx().sqlite.conn().unwrap().execute(broken, []).unwrap();
        for name in ["positions", "funds"] {
            let (status, v) = read(h, chat, name, json!({})).await;
            assert_eq!(status, 500, "{}: {}", broken, v);
        }
        assert_eq!(live.at_the_broker(), [], "{}", broken);
    }
}
