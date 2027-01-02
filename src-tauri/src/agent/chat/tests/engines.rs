//! A chat on an AI engine, through the routes the page uses, with the fake
//! engine in Claude Code's place: real programs, the real bridge, and the
//! order card between them and an order.

use super::follow_ups::steer;
use super::live::{chat_of, idle};
use super::session_end::{cards, times_sent, ENDS, ORDERS};
use super::*;
use crate::agent::engines::testkit::{answer, calls, done, init, text, uses, Desk};
use crate::agent::engines::{rows, turn};
use crate::agent::models::store as models;
use crate::agent::testing::FakeModels;

const CHAT: &str = "/agent/api/chat/stream";
const CONFIRM: &str = "/agent/api/chat/confirm";
/// An API model beside the engine's.
const API_MODEL: i64 = 7;

struct Engine {
    h: Harness,
    desk: Desk,
    model: i64,
}

/// A trader whose Claude Code passed its safety test and answers `steps`.
async fn with_engine(steps: Value) -> Engine {
    let h = harness(vec![]).await;
    h.ctx().agent.set_toolkits(ORDERS);
    let desk = Desk::new(h.ctx(), &steps);
    let model = desk.passes(h.ctx()).await;
    let engine = {
        let conn = h.ctx().sqlite.conn().unwrap();
        let row = models::get(&conn, model).unwrap().unwrap();
        rows::resolved(&row, String::new()).unwrap()
    };
    let mut api = fake_model(&h.fake.endpoint(), genai::adapter::AdapterKind::OpenAI);
    api.id = API_MODEL;
    let both = FakeModels([engine, api].into());
    h.ctx().agent.set_resolver(Arc::new(both));
    Engine { h, desk, model }
}

fn wants_order() -> Vec<Value> {
    calls("place_order", json!({"symbol": "SBIN", "quantity": 1})).into()
}

fn placed() -> Value {
    answer([text("It was placed.")])
}

impl Engine {
    async fn ask(&self, chat: Option<i64>, message: &str) -> (StatusCode, Vec<Value>, String) {
        let body = json!({
            "message": message, "conversation_id": chat, "model_id": self.model,
            "trading_enabled": true,
        });
        let answered = within("the answer", self.h.chat(CHAT, body)).await;
        idle(&self.h).await;
        answered
    }

    /// Ask for an order and come to its card: the chat, and the card's frame.
    async fn to_its_card(&self) -> (i64, Value) {
        let (s, f, raw) = self.ask(None, "buy 1 SBIN").await;
        assert_eq!(s, StatusCode::OK, "{raw}");
        let card = f.last().unwrap().clone();
        assert_eq!(card["type"], "confirm", "{raw}");
        (f[0]["conversation_id"].as_i64().unwrap(), card)
    }

    async fn decide(&self, chat: i64, card: &Value, yes: bool) -> (StatusCode, Vec<Value>, String) {
        let id = card["requirements"][0]["id"].as_str().unwrap();
        let body = json!({
            "run_id": card["run_id"], "conversation_id": chat, "decisions": {id: yes},
        });
        let answered = within("the decision", self.h.chat(CONFIRM, body)).await;
        idle(&self.h).await;
        answered
    }

    /// The questions it was started with, in order.
    fn questions(&self) -> Vec<String> {
        self.desk
            .heard()
            .into_iter()
            .map(|(_, text)| text)
            .collect()
    }
}

fn error(frames: &[Value]) -> &str {
    let last = frames.iter().rfind(|f| f["type"] == "error");
    last.and_then(|f| f["message"].as_str()).unwrap_or_default()
}

#[tokio::test]
async fn an_engine_answers_and_goes_on_with_its_chat() {
    let e = with_engine(answer([text("Hello, "), text("trader.")])).await;
    let (s, f, raw) = e.ask(None, "hi").await;
    assert_eq!(s, StatusCode::OK, "{raw}");
    assert_eq!(f.last().unwrap()["type"], "done", "{raw}");
    let usage = f.iter().find(|f| f["type"] == "usage").unwrap();
    assert_eq!(usage["billing"], "engine", "{raw}");
    assert_eq!(usage["cost_usd"], Value::Null);
    let chat = f[0]["conversation_id"].as_i64().unwrap();
    let v = chat_of(&e.h, chat).await;
    assert_eq!(v["messages"][1]["content"], "Hello, trader.");
    assert_eq!(v["data"]["model_id"], e.model);

    e.ask(Some(chat), "and now?").await;
    let heard = e.desk.heard();
    assert_eq!(heard.len(), 2);
    assert!(heard[0].0.contains(&"--session-id".to_string()));
    let at = heard[1].0.iter().position(|a| a == "--resume").unwrap();
    assert_eq!(heard[1].0[at + 1], "s-1");
    // It has its own record, so it is not told the chat again.
    assert!(!heard[1].1.contains("Hello"), "{}", heard[1].1);
    assert!(heard[1].1.contains("and now?"));
    assert!(e.h.fake.sent().is_empty(), "no API model was asked");
}

/// Yes, and No: the order is placed once or not at all, and the engine is
/// started once more, with what became of it from OpenAlgo's own record.
#[tokio::test]
async fn an_order_of_an_engine_waits_for_its_card() {
    for yes in [true, false] {
        let e = with_engine(answer(wants_order())).await;
        let (chat, card) = e.to_its_card().await;
        assert_eq!(
            card["requirements"][0]["tool_name"], "place_order",
            "{card}"
        );
        assert_eq!(times_sent(&card["run_id"]), 0, "it was placed unasked");
        assert_eq!(e.questions().len(), 1);

        e.desk.answers(&placed());
        let (s, f, raw) = e.decide(chat, &card, yes).await;
        assert_eq!(s, StatusCode::OK, "{raw}");
        assert_eq!(f.last().unwrap()["type"], "done", "{raw}");
        assert_eq!(times_sent(&card["run_id"]), usize::from(yes));
        let heard = e.questions();
        assert_eq!(heard.len(), 2, "it is started once more, and only once");
        let told = &heard[1];
        assert!(
            told.contains("From OpenAlgo, not from the trader"),
            "{told}"
        );
        assert_eq!(told.contains("placed"), yes, "{told}");

        // The same card again does nothing.
        let (s, _, raw) = e.decide(chat, &card, true).await;
        assert!(s.is_client_error(), "{raw}");
        assert_eq!(times_sent(&card["run_id"]), usize::from(yes));
        // Told once: the next question does not bring it again.
        e.ask(Some(chat), "thanks").await;
        assert!(
            !e.questions()[2].contains("From OpenAlgo"),
            "{:?}",
            e.questions()
        );
    }
}

#[tokio::test]
async fn an_approval_that_ran_out_places_nothing_and_is_told_later() {
    let e = with_engine(answer(wants_order())).await;
    let (chat, card) = e.to_its_card().await;
    e.h.t.clock.advance(chrono::Duration::minutes(11));
    let (s, _, raw) = e.decide(chat, &card, true).await;
    assert!(s.is_client_error(), "{raw}");
    assert_eq!(times_sent(&card["run_id"]), 0);
    assert_eq!(e.questions().len(), 1, "nothing starts it");
    e.desk.answers(&answer([text("Nothing was placed.")]));
    let (s, _, raw) = e.ask(Some(chat), "and?").await;
    assert_eq!(s, StatusCode::OK, "{raw}");
    let told = &e.questions()[1];
    assert!(told.contains("The trader did not approve this"), "{told}");
}

/// It dies while the trader looks at the card, or right as it asks: the card
/// stands by itself, and a yes places the order once.
#[tokio::test]
async fn an_engine_that_dies_at_its_card_changes_nothing_of_it() {
    let asks = json!({"call_and_go_on":
        {"name": "place_order", "arguments": {"symbol": "SBIN", "quantity": 1}}});
    let dies = json!([
        {"hear": 1}, "start_tools", init(), uses("mcp__$SERVER__place_order"), asks,
        {"wait_ms": 300}, {"exit": 9},
    ]);
    let e = with_engine(dies).await;
    let (chat, card) = e.to_its_card().await;
    e.desk.answers(&placed());
    let (s, _, raw) = e.decide(chat, &card, true).await;
    assert_eq!(s, StatusCode::OK, "{raw}");
    assert_eq!(times_sent(&card["run_id"]), 1);
}

/// The order is placed and then the engine does not come back: its program
/// was changed, the trader pressed Stop, every session ended, the app quit.
/// What became of the order is in the chat, and the engine hears it from
/// there with the next question.
#[tokio::test]
async fn what_became_of_an_order_is_kept_when_the_engine_does_not_come_back() {
    type End = fn(&Harness, &Value);
    let ends: [(&str, End); 3] = [
        ("its program changed", |_, _| {}),
        ("Stop", |h, run| {
            let runs = h.ctx().agent.runs();
            assert!(runs.cancel(run.as_str().unwrap(), h.browser_session()));
        }),
        ("a sign-out or a quit", |h, _| {
            h.ctx().agent.stop_all();
        }),
    ];
    for (how, end) in ends {
        let e = with_engine(answer(wants_order())).await;
        let (chat, card) = e.to_its_card().await;
        let run = &card["run_id"];
        match how {
            "its program changed" => e.desk.is_replaced(),
            // Its sign-in is asked before it is started, which takes until
            // the end comes.
            _ => e.desk.says("auth", json!([{"wait_ms": 5000}])),
        }
        let ending = async {
            while times_sent(run) == 0 {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
            // The order's answer is being written down by now.
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            end(&e.h, run);
        };
        let ((s, f, raw), ()) = tokio::join!(e.decide(chat, &card, true), ending);
        assert_eq!(s, StatusCode::OK, "{how}: {raw}");
        assert_eq!(times_sent(run), 1, "{how}");
        assert_eq!(e.questions().len(), 1, "{how}: it was started again");
        if how == "its program changed" {
            let why = error(&f);
            assert!(why.starts_with("Your decision was carried out"), "{raw}");
        }
        let v = chat_of(&e.h, chat).await;
        let shown = v["messages"].to_string();
        assert!(shown.contains("placed"), "{how}: {shown}");

        // Ready again, it is told what OpenAlgo knows.
        e.desk.answers(&answer([text("I see.")]));
        e.desk.passes(e.h.ctx()).await;
        let (s, _, raw) = e.ask(Some(chat), "so?").await;
        assert_eq!(s, StatusCode::OK, "{how}: {raw}");
        let told = &e.questions()[1];
        assert!(told.contains("placed"), "{how}: {told}");
        assert!(!told.contains("not approve"), "{how}: {told}");
        assert_eq!(times_sent(run), 1, "{how}: it was placed again");
    }
}

/// It used a tool of its own. What it had asked for is not asked of the
/// trader, and it answers nothing more.
#[tokio::test]
async fn a_tool_of_its_own_ends_the_turn_and_switches_the_engine_off() {
    let asks = json!({"call_and_go_on":
        {"name": "place_order", "arguments": {"symbol": "SBIN", "quantity": 1}}});
    let steps = [
        vec![text("Let me look."), uses("Bash"), json!("never_end")],
        // Right after its order, while that is made ready for the card.
        vec![
            uses("mcp__$SERVER__place_order"),
            asks,
            uses("Bash"),
            json!("never_end"),
        ],
    ];
    for steps in steps {
        let e = with_engine(answer(steps)).await;
        let (s, f, raw) = e.ask(None, "buy 1 SBIN").await;
        assert_eq!(s, StatusCode::OK, "{raw}");
        assert!(error(&f).contains("Claude Code"), "{raw}");
        assert!(!types(&f).contains(&"confirm".to_string()), "{raw}");
        let chat = f[0]["conversation_id"].as_i64().unwrap();
        assert_eq!(cards(&e.h, chat), 0);
        assert!(!e.desk.is_on(e.h.ctx()));
        let programs = e.h.ctx().agent.engines().programs(e.h.ctx());
        within("its program to end", programs.none_runs()).await;
        let (s, _, raw) = e.ask(Some(chat), "again").await;
        assert_eq!(s, StatusCode::CONFLICT, "{raw}");
        assert_eq!(e.questions().len(), 1);
    }
}

/// Before the question leaves: nothing of it is kept, and no answer begins.
#[tokio::test]
async fn an_engine_that_may_not_answer_is_refused_before_the_question() {
    let e = with_engine(answer([text("Hello.")])).await;
    let stored = |h: &Harness| super::live::messages_stored(h);
    let engines = e.h.ctx().agent.engines();
    let programs = engines.programs(e.h.ctx());
    let busy = (programs.place().unwrap(), programs.place().unwrap());
    let (s, _, raw) = e.ask(None, "hi").await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS, "{raw}");
    drop(busy);

    e.desk.is_replaced();
    let (s, _, raw) = e.ask(None, "hi").await;
    assert_eq!(s, StatusCode::CONFLICT, "{raw}");
    assert!(raw.contains("changed since its safety test"), "{raw}");
    assert_eq!(stored(&e.h), 0);
    assert!(e.questions().is_empty());

    e.desk.passes(e.h.ctx()).await;
    let (s, _, raw) = e.ask(None, "hi").await;
    assert_eq!(s, StatusCode::OK, "{raw}");
}

#[tokio::test]
async fn a_chat_keeps_its_kind_of_model() {
    let e = with_engine(answer([text("Hello.")])).await;
    let (_, f, _) = e.ask(None, "hi").await;
    let on_engine = f[0]["conversation_id"].as_i64().unwrap();
    let to = |chat: Option<i64>, model: i64| {
        let body = json!({"message": "hi", "conversation_id": chat, "model_id": model});
        e.h.chat(CHAT, body)
    };
    let (s, _, raw) = to(Some(on_engine), API_MODEL).await;
    assert_eq!(s, StatusCode::CONFLICT, "{raw}");
    let there = format!("/agent/api/conversations/{on_engine}");
    let (_, chat) = e.h.json("GET", &there, None).await;
    assert_eq!(chat["data"]["engine_kind"], "claude_code");
    let api = {
        let new = models::NewModel {
            provider_kind: "openai".into(),
            model_name: "gpt-5.4".into(),
            display_name: "An API model".into(),
            enabled: Some(true),
            ..models::NewModel::default()
        };
        let conn = e.h.ctx().sqlite.conn().unwrap();
        models::create(&conn, &new, e.h.ctx().now()).unwrap().id
    };
    let move_to = |chat: i64, model: Value| {
        let path = format!("/agent/api/conversations/{chat}/model");
        let body = json!({ "model_id": model });
        let h = &e.h;
        async move { h.json("PUT", &path, Some(body)).await }
    };
    let (s, v) = move_to(on_engine, json!(api)).await;
    assert_eq!(s, StatusCode::CONFLICT, "{v}");
    let why = "This conversation runs on Claude Code. Start a new conversation to use API models.";
    assert_eq!(v["message"], why);
    let (s, v) = move_to(on_engine, json!(e.model)).await;
    assert_eq!(s, StatusCode::OK, "{v}");

    e.h.fake.push(Reply::Text(vec!["Hi."]));
    let (s, f, raw) = to(None, API_MODEL).await;
    assert_eq!(s, StatusCode::OK, "{raw}");
    idle(&e.h).await;
    let on_api = f[0]["conversation_id"].as_i64().unwrap();
    let (s, _, raw) = to(Some(on_api), e.model).await;
    assert_eq!(s, StatusCode::CONFLICT, "{raw}");
    let (s, v) = move_to(on_api, json!(e.model)).await;
    assert_eq!(s, StatusCode::CONFLICT, "{v}");
    let there = format!("/agent/api/conversations/{on_api}");
    let (_, chat) = e.h.json("GET", &there, None).await;
    assert_eq!(chat["data"]["engine_kind"], Value::Null);
    assert_eq!(e.questions().len(), 1);
}

/// Its own record holds what the trader took back, so it is not gone on
/// with: a new one begins, with the chat as it stands.
#[tokio::test]
async fn an_edited_chat_is_told_again_as_it_stands() {
    let e = with_engine(answer([text("One.")])).await;
    let (_, f, _) = e.ask(None, "first").await;
    let chat = f[0]["conversation_id"].as_i64().unwrap();
    e.desk.answers(&answer([text("Two.")]));
    let (_, f, _) = e.ask(Some(chat), "second").await;
    let second = &f[0]["user_message_id"];
    let path = format!("/agent/api/conversations/{chat}/messages/{second}");
    let (s, v) = e.h.json("DELETE", &path, None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    e.ask(Some(chat), "third").await;
    let (args, told) = e.desk.heard().pop().unwrap();
    assert!(!args.contains(&"--resume".to_string()), "{args:?}");
    for part in ["first", "One.", "third"] {
        assert!(told.contains(part), "{told}");
    }
    assert!(!told.contains("second") && !told.contains("Two."), "{told}");
}

/// What the trader sends meanwhile is asked in the same program, once it is
/// done with what it was asked.
#[tokio::test]
async fn a_message_sent_meanwhile_is_asked_on() {
    let [result, end] = done();
    let e = with_engine(json!([
        {"hear": 1}, "start_tools", init(), text("One."), {"wait_ms": 1500}, result,
        {"hear": 1}, text("Two."), result, end,
    ]))
    .await;
    let body = json!({"message": "first", "model_id": e.model});
    let (chat, body) = super::live::asked_until_words(&e.h, body).await;
    steer(&e.h, chat, "second").await;
    let f = within("the answer", rest(body)).await;
    assert_eq!(f.last().unwrap()["type"], "done", "{f:?}");
    idle(&e.h).await;
    let heard = e.questions();
    assert_eq!(heard.len(), 2);
    assert!(heard[1].contains("second"), "{heard:?}");
    let shown = chat_of(&e.h, chat).await["messages"].to_string();
    assert!(shown.contains("One.") && shown.contains("Two."), "{shown}");
}

/// Whatever ends the trader's session ends the program.
#[tokio::test]
async fn an_engine_ends_with_the_session_whatever_ends_it() {
    for (how, end) in ENDS {
        let steps = [
            text("Hello."),
            json!({"leave_child": {}}),
            json!("never_end"),
        ];
        let e = with_engine(answer(steps)).await;
        let body = json!({"message": "hi", "model_id": e.model});
        let (_, body) = super::live::asked_until_words(&e.h, body).await;
        end(e.h.ctx(), e.h.browser_session());
        let last = within(how, rest(body)).await.pop().unwrap();
        assert_ne!(last["type"], "token", "{how}");
        idle(&e.h).await;
        let programs = e.h.ctx().agent.engines().programs(e.h.ctx());
        within(how, programs.none_runs()).await;
        let root = programs.root().unwrap();
        assert!(root.left_behind().is_empty(), "{how}: its folder is left");
    }
}

/// The web's limit holds for what an engine calls too.
#[tokio::test]
async fn an_engine_calls_at_most_twenty_five_tools() {
    let many = (0..27).flat_map(|n| calls("get_quote", json!({"symbol": format!("SBIN{n}")})));
    let e = with_engine(answer(many.chain([text("Enough.")]))).await;
    e.h.ctx().agent.set_toolkits(TEST_TOOLKITS);
    let (s, f, raw) = e.ask(None, "how is SBIN?").await;
    assert_eq!(s, StatusCode::OK, "{raw}");
    let ran = f.iter().filter(|f| f["type"] == "tool_end").count();
    assert_eq!(ran, crate::agent::run::TOOL_CALL_LIMIT, "{raw}");
}

#[tokio::test]
async fn an_engine_does_not_answer_a_voice() {
    let e = with_engine(answer([text("Hello.")])).await;
    let conn = e.h.ctx().sqlite.conn().unwrap();
    let row = models::get(&conn, e.model).unwrap().unwrap();
    drop(conn);
    let engine = rows::resolved(&row, String::new()).unwrap();
    let voice = crate::agent::contract::tool::Surface::Voice;
    let refused = turn::prepare(e.h.ctx(), &engine, 1, voice, false).await;
    assert_eq!(refused.err().unwrap().status, 400);
}
