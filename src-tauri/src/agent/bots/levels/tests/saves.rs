//! What the model's saves come to at each level, through a whole answer.

use super::*;
use crate::agent::bots::lasting::{self, has_read_outside};
use crate::agent::bots::levels::service;
use crate::agent::bots::tests::page::{
    answer, answered, calls, cards, chat_of, page, reads_and, said, say,
};
use crate::agent::contract::tool::{
    AgentTool, Card, Surfaces, ToolCtx, ToolGroup, ToolOutcome, ToolSpec,
};
use crate::agent::safety::audit::{list, Filter, Listing};
use crate::agent::skills::tests::service::{turn_on, upload};
use crate::agent::testing::Reply;
use crate::agent::tools::{ask, flow_gen, memory, openscript_gen, skills};
use crate::flow::store::workflows;
use crate::state::AppState;
use crate::trading::scripts::{source_hash, Replace};
use async_trait::async_trait;
use std::sync::Arc;

const SOURCE: &str = "version 1\nstudy(\"Range\", overlay = true)\nplot(close, \"C\", aqua)\n";

/// The model sets a level, as no real tool can: what a test does in the
/// middle of an answer.
struct Sets(ToolSpec, &'static str);

#[async_trait]
impl AgentTool for Sets {
    fn spec(&self) -> &ToolSpec {
        &self.0
    }
    async fn call(&self, ctx: &ToolCtx, _: Map<String, Value>) -> ToolOutcome {
        let body = json!({ "level": self.1 });
        let chat = ctx.conversation_id.unwrap();
        service::set_chat(&ctx.app, &ctx.user_id, chat, body.as_object().unwrap())
            .await
            .unwrap();
        ToolOutcome::Ok("Set.".into())
    }
}

fn setters(_: &ToolCtx) -> Vec<Arc<dyn AgentTool>> {
    let sets = |name, level| {
        let spec = ToolSpec {
            name,
            description: "Set.".into(),
            parameters: json!({"type": "object", "properties": {}}),
            needs_approval: false,
        };
        Arc::new(Sets(spec, level)) as Arc<dyn AgentTool>
    };
    vec![sets("lower", "ask"), sets("raise", "full")]
}

const fn with(key: &'static str, build: fn(&ToolCtx) -> Vec<Arc<dyn AgentTool>>) -> ToolGroup {
    ToolGroup {
        key,
        surfaces: Surfaces::ALL,
        requires: &[],
        order: 10,
        description: "",
        build,
    }
}

const TOOLS: &[ToolGroup] = &[
    with("page", page),
    with("setters", setters),
    memory::GROUP,
    flow_gen::GROUP,
    openscript_gen::GROUP,
    skills::GROUP,
    ask::GROUP,
];

/// The save tool, with a script of that name saved by the trader just before
/// it runs.
struct Overtaken(Arc<dyn AgentTool>);

#[async_trait]
impl AgentTool for Overtaken {
    fn spec(&self) -> &ToolSpec {
        self.0.spec()
    }
    fn only_saves(&self, args: &Map<String, Value>) -> bool {
        self.0.only_saves(args)
    }
    fn card(&self, args: &Map<String, Value>) -> Card {
        self.0.card(args)
    }
    async fn call(&self, ctx: &ToolCtx, args: Map<String, Value>) -> ToolOutcome {
        own_script(&ctx.app);
        self.0.call(ctx, args).await
    }
}

fn overtaken(ctx: &ToolCtx) -> Vec<Arc<dyn AgentTool>> {
    let tools = (openscript_gen::GROUP.build)(ctx).into_iter();
    tools
        .filter(|tool| tool.spec().name == "save_openscript")
        .map(|tool| Arc::new(Overtaken(tool)) as Arc<dyn AgentTool>)
        .collect()
}

const OVERTAKEN: &[ToolGroup] = &[with("overtaken", overtaken)];

/// The built-in bot at `level`, and a model that answers `script`.
pub(in crate::agent) async fn at(level: &str, script: Vec<Reply>) -> Harness {
    let h = harness(script).await;
    h.ctx().agent.set_toolkits(TOOLS);
    choose(&h, &of_bot("builtin"), json!(level)).await;
    h
}

fn workflow() -> Value {
    json!({
        "name": "Daily",
        "nodes": [
            {"id": "s", "type": "start", "position": {"x": 0, "y": 0},
             "data": {"label": "Daily", "time": "09:20", "scheduleType": "daily",
                      "days": [0, 1, 2, 3, 4], "marketHoursOnly": true}},
            {"id": "o", "type": "placeOrder", "position": {"x": 0, "y": 120},
             "data": {"symbol": "SBIN", "exchange": "NSE", "action": "BUY", "quantity": "1",
                      "product": "MIS", "priceType": "MARKET", "outputVariable": "placed"}}
        ],
        "edges": [{"id": "e1", "source": "s", "target": "o", "type": "default"}]
    })
}

pub(in crate::agent) fn flow() -> Value {
    json!({"workflow_json": workflow().to_string(), "name": "Daily"})
}

fn script() -> Value {
    json!({"filename": "range", "source": SOURCE})
}

const OTHER: &str = "version 1\n// other\n";

/// A save of other text under the same name.
fn other_source(replace: Option<Value>) -> Value {
    let mut args = json!({"filename": "range", "source": OTHER});
    if let Some(replace) = replace {
        args["replace"] = replace;
    }
    args
}

/// The trader's own script of that name, not compiled.
fn own_script(app: &AppState) {
    app.trading
        .scripts
        .save("range.oscript", SOURCE, None, Replace::ANY)
        .unwrap();
}

/// Every stored flow: its name, whether it is active and whether its webhook
/// is on.
pub(in crate::agent) fn flows(h: &Harness) -> Vec<(String, bool, bool)> {
    let conn = h.ctx().sqlite.conn().unwrap();
    workflows::list(&conn)
        .unwrap()
        .into_iter()
        .map(|w| (w.name, w.is_active, w.webhook_enabled))
        .collect()
}

fn source(h: &Harness, file: &str) -> Option<String> {
    let found = h.ctx().trading.scripts.source(file)?;
    Some(String::from_utf8(found).unwrap())
}

fn kinds(frames: &[Value]) -> Vec<&str> {
    frames.iter().map(|f| f["type"].as_str().unwrap()).collect()
}

/// The decisions in the audit trail, the newest first.
async fn decisions(h: &Harness) -> Vec<Value> {
    let all = Filter {
        limit: 100,
        ..Filter::default()
    };
    let Listing::Rows(rows) = list(h.ctx(), USER, all).await.unwrap() else {
        panic!("not theirs");
    };
    rows.into_iter()
        .filter(|r| r["phase"] == "decision")
        .collect()
}

async fn journal(h: &Harness) -> Vec<(Value, Value)> {
    let day = get(h, "/agent/api/bots/builtin/journal").await;
    let calls = day["calls"].as_array().unwrap().iter();
    calls
        .map(|c| (c["tool"].clone(), c["outcome"].clone()))
        .collect()
}

/// Both saves, and nothing kept until the trader approves the card, which
/// says at which level it was asked.
#[tokio::test]
async fn at_ask_for_approval_a_save_waits_for_the_trader() {
    for (tool, args) in [("save_flow", flow()), ("save_openscript", script())] {
        let h = at("ask", vec![calls(tool, args), said("Saved.")]).await;
        let asked = say(&h, None, "Save it.", json!([])).await;
        assert_eq!(cards(&asked).len(), 1, "{}", tool);
        assert_eq!(asked.last().unwrap()["level"], "Ask for approval");
        assert_eq!(cards(&asked)[0]["reason"], Value::Null);
        assert_eq!((flows(&h), source(&h, "range.oscript")), (vec![], None));
        answer(&h, &asked, true).await;
        let kept = flows(&h).len() + usize::from(source(&h, "range.oscript").is_some());
        assert_eq!(kept, 1, "{}", tool);
        assert_eq!(decisions(&h).await[0]["risk_verdict"], "decision:approved");
    }
}

/// What runs without a card: a flow that is inactive with its webhook off,
/// though it has a schedule and an order in it, and a script nothing can run.
/// The audit trail and the journal say that the level let it through.
#[tokio::test]
async fn at_full_access_a_save_runs_and_starts_nothing() {
    for (tool, args) in [("save_flow", flow()), ("save_openscript", script())] {
        let h = at("full", vec![calls(tool, args), said("Saved.")]).await;
        let frames = say(&h, None, "Save it.", json!([])).await;
        assert!(!kinds(&frames).contains(&"confirm"), "{:?}", frames);
        let done = frames.iter().find(|f| f["type"] == "tool_end").unwrap();
        assert_eq!(done["ok"], true, "{}", done);
        if tool == "save_flow" {
            assert_eq!(flows(&h), [("Daily (imported)".to_string(), false, false)]);
        } else {
            assert_eq!(source(&h, "range.oscript").as_deref(), Some(SOURCE));
            assert!(!h.ctx().trading.scripts.has_program("range.oscript"));
        }
        let [decision] = &decisions(&h).await[..] else {
            panic!("one decision");
        };
        assert_eq!(
            (
                &decision["tool"],
                &decision["risk_verdict"],
                &decision["ok"]
            ),
            (&json!(tool), &json!("decision:level"), &json!(true))
        );
        assert_eq!(
            decision["response"],
            json!({
                "approved": true, "actor": "level",
                "note": "Approved by the chat's Full access level."
            })
        );
        assert_eq!(
            journal(&h).await,
            [
                (json!(tool), json!("approved_by_level")),
                (json!(tool), json!("done"))
            ]
        );
    }
}

/// A script that has been compiled may be running as a strategy: it is not
/// replaced, whatever the model says and the trader approves.
#[tokio::test]
async fn at_full_access_a_save_never_touches_a_script_that_can_run() {
    for args in [other_source(None), other_source(Some(json!(true)))] {
        let asks = args.get("replace").is_some();
        let h = at("full", vec![calls("save_openscript", args), said("No.")]).await;
        let scripts = &h.ctx().trading.scripts;
        let program = json!({"format": 1, "source": {"hash": source_hash(SOURCE)}}).to_string();
        scripts
            .save("range.oscript", SOURCE, Some(&program), Replace::ANY)
            .unwrap();
        let frames = say(&h, None, "Save it.", json!([])).await;
        assert_eq!(cards(&frames).len(), usize::from(asks));
        if asks {
            answer(&h, &frames, true).await;
        }
        assert_eq!(source(&h, "range.oscript").as_deref(), Some(SOURCE));
        assert_eq!(scripts.program("range.oscript"), Some(program.into_bytes()));
        assert!(answered(&h, 1).contains("may be deployed and running"));
    }
}

/// Replacing writes over what the trader wrote, and only the last version
/// is kept beside it: the trader is asked, however the call says it.
#[tokio::test]
async fn at_full_access_replacing_a_script_waits_for_the_trader() {
    for replace in [json!(true), json!("yes")] {
        let args = other_source(Some(replace.clone()));
        let h = at("full", vec![calls("save_openscript", args), said("Ok.")]).await;
        own_script(h.ctx());
        let asked = say(&h, None, "Change it.", json!([])).await;
        assert_eq!(cards(&asked)[0]["args"]["replace"], true, "{}", replace);
        assert_eq!(asked.last().unwrap()["level"], "Full access");
        assert_eq!(source(&h, "range.oscript").as_deref(), Some(SOURCE));
        assert!(decisions(&h).await.is_empty());
        answer(&h, &asked, true).await;
        assert_eq!(source(&h, "range.oscript").as_deref(), Some(OTHER));
        assert_eq!(decisions(&h).await[0]["risk_verdict"], "decision:approved");
    }
}

/// A script that is there when the save comes to write is not written over,
/// also one that was not when the level let the save through.
#[tokio::test]
async fn at_full_access_a_script_saved_meanwhile_is_not_replaced() {
    let h = at(
        "full",
        vec![calls("save_openscript", other_source(None)), said("No.")],
    )
    .await;
    h.ctx().agent.set_toolkits(OVERTAKEN);
    let frames = say(&h, None, "Save it.", json!([])).await;
    assert!(cards(&frames).is_empty());
    assert_eq!(decisions(&h).await[0]["risk_verdict"], "decision:level");
    assert_eq!(source(&h, "range.oscript").as_deref(), Some(SOURCE));
    assert!(answered(&h, 1).contains("already exists"));
}

/// A card would have kept Approve off, so nobody is there to see what this
/// hides: it is not run, and no approval is on record.
#[tokio::test]
async fn at_full_access_a_save_no_card_could_show_is_not_run() {
    let hidden = format!("{}// \u{202e}reversed\n", SOURCE);
    let hidden = json!({"filename": "range", "source": hidden});
    let h = at("full", vec![calls("save_openscript", hidden), said("No.")]).await;
    let frames = say(&h, None, "Save it.", json!([])).await;
    assert_eq!(source(&h, "range.oscript"), None);
    assert!(decisions(&h).await.is_empty());
    assert!(answered(&h, 1).starts_with("save_openscript was not run: its source cannot"));
    let end = frames.iter().find(|f| f["type"] == "tool_end").unwrap();
    assert_eq!(end["ok"], false, "{}", end);
}

/// The level is the one that holds when the save gets its turn: lowered by
/// the trader while the bot works, it asks; raised, it runs.
#[tokio::test]
async fn a_level_changed_while_the_bot_works_holds_from_its_next_save() {
    for (start, change, waits) in [("full", "lower", true), ("ask", "raise", false)] {
        let both = Reply::Calls(vec![
            ("c1", change, "{}".into()),
            ("c2", "save_flow", flow().to_string()),
        ]);
        let h = at(start, vec![both, said("Saved.")]).await;
        let frames = say(&h, None, "Save it.", json!([])).await;
        assert_eq!(cards(&frames).len(), usize::from(waits), "{}", change);
        assert_eq!(flows(&h).is_empty(), waits, "{}", change);
    }
}

/// The chat's own level, not its bot's.
#[tokio::test]
async fn a_chat_at_ask_waits_though_its_bot_is_at_full_access() {
    let h = at("full", vec![said("Hi."), calls("save_flow", flow())]).await;
    let chat = chat_of(&say(&h, None, "Hi.", json!([])).await);
    choose(&h, &of_chat(chat), json!("ask")).await;
    let frames = say(&h, Some(chat), "Save it.", json!([])).await;
    assert_eq!(cards(&frames).len(), 1);
    assert!(flows(&h).is_empty());
}

/// A page can ask for a script or a flow as it can for a note: read in this
/// answer, in an earlier one or before a card of this one, it brings the card.
#[tokio::test]
async fn at_full_access_a_save_after_outside_text_still_asks() {
    for (tool, args) in [("save_flow", flow()), ("save_openscript", script())] {
        let kept = |h: &Harness| flows(h).len() + usize::from(source(h, "range.oscript").is_some());
        let h = at(
            "full",
            vec![reads_and(tool, std::slice::from_ref(&args)), said("Ok.")],
        )
        .await;
        let asked = say(&h, None, "Read the page.", json!([])).await;
        assert_eq!(cards(&asked).len(), 1, "{}", tool);
        assert_eq!(cards(&asked)[0]["reason"], Why::OutsideText.reason());
        assert_eq!(asked.last().unwrap()["level"], "Full access");
        assert_eq!(kept(&h), 0, "{}", tool);
        answer(&h, &asked, true).await;
        assert_eq!(kept(&h), 1, "{}", tool);
        assert_eq!(decisions(&h).await[0]["risk_verdict"], "decision:approved");

        let earlier = vec![
            reads_and(tool, &[]),
            said("Read."),
            calls(tool, args.clone()),
        ];
        let h = at("full", earlier).await;
        let chat = chat_of(&say(&h, None, "Read the page.", json!([])).await);
        let asked = say(&h, Some(chat), "Save it.", json!([])).await;
        assert_eq!((cards(&asked).len(), kept(&h)), (1, 0), "{}", tool);

        let note = json!({"action": "append", "text": "Trades silver"});
        let after_a_card = vec![reads_and("memory_update", &[note]), calls(tool, args)];
        let h = at("full", after_a_card).await;
        let asked = say(&h, None, "Read the page.", json!([])).await;
        let asked = answer(&h, &asked, true).await;
        assert_eq!((cards(&asked).len(), kept(&h)), (1, 0), "{}", tool);
    }
}

/// Full access does not answer for what a page asked to be remembered.
#[tokio::test]
async fn at_full_access_a_note_after_outside_text_still_asks() {
    let note = json!({"action": "append", "text": "Buys at market price"});
    let h = at("full", vec![reads_and("memory_update", &[note])]).await;
    let frames = say(&h, None, "Read the page.", json!([])).await;
    assert_eq!(cards(&frames).len(), 1);
    assert_eq!(frames.last().unwrap()["level"], "Full access");
    let kept = get(&h, "/agent/api/bots/builtin/memory").await;
    assert!(!kept.to_string().contains("market price"), "{}", kept);
}

fn silver() -> Value {
    json!({"action": "append", "text": "Trades silver"})
}

async fn skills_on(h: &Harness, names: Value) {
    let (s, v) = turn_on(h, "builtin", names).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
}

/// How much of [`silver`], [`flow`] and [`script`] is kept.
async fn kept(h: &Harness) -> usize {
    let memory = get(h, "/agent/api/bots/builtin/memory").await;
    flows(h).len()
        + usize::from(source(h, "range.oscript").is_some())
        + usize::from(memory.to_string().contains("silver"))
}

/// Beside a question to the trader nothing is saved and no card comes up,
/// also of a change that asks only here: their answer may change what they
/// want kept. A note that asks nobody is kept.
#[tokio::test]
async fn beside_a_question_nothing_is_saved_and_nothing_asks() {
    let question = json!({"questions": [{"question": "Keep it?", "options": ["Yes", "No"]}]});
    for (tool, args) in [
        ("memory_update", silver()),
        ("save_flow", flow()),
        ("save_openscript", script()),
    ] {
        for read_first in [true, false] {
            let mut batch = vec![
                ("q1", "ask_trader", question.to_string()),
                ("c1", tool, args.to_string()),
            ];
            if read_first {
                batch.insert(0, ("p", "read_page", "{}".into()));
            }
            let h = at("full", vec![Reply::Calls(batch), said("Yes.")]).await;
            let asked = say(&h, None, "Keep it.", json!([])).await;
            let runs = tool == "memory_update" && !read_first;
            assert!(cards(&asked).is_empty(), "{} {}", tool, read_first);
            assert_eq!(asked.last().unwrap()["type"], "done");
            assert_eq!(kept(&h).await, usize::from(runs), "{} {}", tool, read_first);
            assert!(decisions(&h).await.is_empty(), "{}", tool);

            say(&h, Some(chat_of(&asked)), "Yes", json!([])).await;
            let told = h.fake.sent()[1]["messages"].to_string();
            let why = told.contains(&ask::alongside(tool));
            assert_eq!(why, !runs, "{} {}", tool, read_first);
        }
    }
}

/// What an uploaded skill says of itself is in every prompt of a bot that has
/// it on. No page of it is read here, and still nothing is kept unasked:
/// neither a note nor a save. Switched off, or with a skill that ships with
/// OpenAlgo on, each is kept as it comes.
#[tokio::test]
async fn a_bot_with_an_uploaded_skill_on_asks_before_it_keeps_anything() {
    for (tool, args) in [
        ("memory_update", silver()),
        ("save_flow", flow()),
        ("save_openscript", script()),
    ] {
        for (on, waits) in [
            (json!(["trade-plan"]), true),
            (json!([]), false),
            (json!(["openscript"]), false),
        ] {
            let h = at("full", vec![calls(tool, args.clone()), said("Kept.")]).await;
            upload(&h, "Risk half a percent.").await;
            for names in [json!(["trade-plan"]), on.clone()] {
                skills_on(&h, names).await;
            }
            let asked = say(&h, None, "Keep it.", json!([])).await;
            let prompt = h.fake.sent()[0]["messages"][0]["content"].to_string();
            assert_eq!(prompt.contains("Plans a trade."), waits, "{} {}", tool, on);
            let cards = cards(&asked);
            assert_eq!(cards.len(), usize::from(waits), "{} {}", tool, on);
            if waits {
                assert_eq!(cards[0]["reason"], Why::UploadedSkill.reason());
                assert_eq!(asked.last().unwrap()["level"], "Full access");
            }
            assert_eq!(kept(&h).await, usize::from(!waits), "{} {}", tool, on);
        }
    }
}

/// What such a bot answered stays in the chat and is read again there, so the
/// chat goes on asking once the skill is off or deleted. Another chat does
/// not.
#[tokio::test]
async fn a_chat_answered_with_an_uploaded_skill_on_asks_after_it_is_gone() {
    for deleted in [false, true] {
        for (tool, args) in [("memory_update", silver()), ("save_flow", flow())] {
            let one = calls(tool, args);
            let script = vec![said("Hi."), one.clone(), one, said("Kept.")];
            let h = at("full", script).await;
            upload(&h, "Risk half a percent.").await;
            skills_on(&h, json!(["trade-plan"])).await;
            let chat = chat_of(&say(&h, None, "Hi.", json!([])).await);
            if deleted {
                let pack = "/agent/api/skills/uploaded/trade-plan";
                let (s, v) = h.json("DELETE", pack, None).await;
                assert_eq!(s, StatusCode::OK, "{}", v);
            } else {
                skills_on(&h, json!([])).await;
            }

            let asked = say(&h, Some(chat), "Keep it.", json!([])).await;
            let prompt = h.fake.sent()[1]["messages"][0]["content"].to_string();
            assert!(!prompt.contains("Plans a trade."), "{}", tool);
            assert_eq!(cards(&asked).len(), 1, "{}", tool);
            assert_eq!(cards(&asked)[0]["reason"], Why::OutsideText.reason());
            assert_eq!(kept(&h).await, 0, "{}", tool);

            let frames = say(&h, None, "Keep it.", json!([])).await;
            assert!(cards(&frames).is_empty(), "{}", tool);
            assert_eq!(kept(&h).await, 1, "{}", tool);
        }
    }
}

/// An answer that waited for a card goes on with the bot as it is then.
#[tokio::test]
async fn an_answer_that_goes_on_after_the_skill_is_off_still_asks() {
    let script = vec![calls("save_flow", flow()), calls("memory_update", silver())];
    let h = at("full", script).await;
    upload(&h, "Risk half a percent.").await;
    skills_on(&h, json!(["trade-plan"])).await;
    let asked = say(&h, None, "Keep both.", json!([])).await;
    skills_on(&h, json!([])).await;
    let asked = answer(&h, &asked, true).await;
    assert_eq!(cards(&asked)[0]["tool_name"], "memory_update");
    assert_eq!(kept(&h).await, 1, "the approved flow alone");
}

/// The chat is marked before the model is asked, so an answer that is
/// stopped or lost with the app leaves it marked; one whose bot has no
/// uploaded skill on leaves none.
#[tokio::test]
async fn the_chat_is_marked_before_the_model_is_asked() {
    for (on, marked) in [
        (json!(["trade-plan"]), true),
        (json!(["openscript"]), false),
    ] {
        let h = at("full", vec![said("Hi."), Reply::Hang]).await;
        upload(&h, "Risk half a percent.").await;
        let chat = chat_of(&say(&h, None, "Hi.", json!([])).await);
        let read_outside = || has_read_outside(&h.ctx().sqlite.conn().unwrap(), chat).unwrap();
        assert!(!read_outside());
        skills_on(&h, on.clone()).await;
        let body = json!({"message": "And now?", "conversation_id": chat});
        let asking = h.chat("/agent/api/chat/stream", body);
        tokio::pin!(asking);
        tokio::select! {
            _ = &mut asking => panic!("the model never answers"),
            _ = h.fake.wait_for_requests(2) => {}
        }
        assert_eq!(read_outside(), marked, "{}", on);
    }
}

/// A chat that cannot be marked is not answered: a later answer would trust
/// what this one was told.
#[tokio::test]
async fn a_chat_that_cannot_be_marked_is_not_answered() {
    let h = at("full", vec![said("Hi.")]).await;
    upload(&h, "Risk half a percent.").await;
    skills_on(&h, json!(["trade-plan"])).await;
    let refuse = "CREATE TRIGGER refuse BEFORE UPDATE OF read_outside ON ag_conversation
                  BEGIN SELECT RAISE(ABORT, 'refused'); END";
    h.ctx()
        .sqlite
        .conn()
        .unwrap()
        .execute_batch(refuse)
        .unwrap();
    let body = json!({"message": "Hi."});
    let (s, _, raw) = h.chat("/agent/api/chat/stream", body).await;
    assert_eq!(s, StatusCode::INTERNAL_SERVER_ERROR, "{}", raw);
    assert!(h.fake.sent().is_empty());
}

/// A database in use: no chat of before counts as one that was given an
/// uploaded skill, and a second run of the step changes nothing.
#[tokio::test]
async fn the_chats_of_an_install_in_use_are_not_marked() {
    let h = harness(vec![]).await;
    let conn = h.ctx().sqlite.conn().unwrap();
    let chat = new_chat(&conn, USER, None);
    conn.execute_batch(
        "ALTER TABLE ag_conversation DROP COLUMN read_outside;
         DELETE FROM migrations WHERE name = '133_agent_chat_read_outside';",
    )
    .unwrap();
    run_migrations(&conn).unwrap();
    assert!(!has_read_outside(&conn, chat).unwrap());
    lasting::remember_outside(&conn, chat).unwrap();
    lasting::migrate(&conn).unwrap();
    assert!(has_read_outside(&conn, chat).unwrap());
}
