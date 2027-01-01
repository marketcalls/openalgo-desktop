//! An answer without its page (web openalgo#2604, #2749, #2821): it goes on
//! when the page is left, can be followed again, never places an order
//! nobody approved, and ends with its chat, the session and the app.

use super::*;
use crate::agent::chat::{hold, Caller};
use crate::agent::contract::model::{ModelError, ModelResolver, ResolvedModel};
use crate::agent::contract::tool::Surface;
use crate::agent::conversations::{self, store};
use futures_util::FutureExt;
use tokio::sync::Notify;

pub(crate) fn held(first: &'static str, rest: Reply) -> (Reply, Arc<Notify>) {
    let go_on = Arc::new(Notify::new());
    (Reply::Held(first, go_on.clone(), Box::new(rest)), go_on)
}

pub(crate) fn order() -> Reply {
    Reply::Calls(vec![(
        "c9",
        "place_order",
        r#"{"symbol":"SBIN","quantity":1}"#.into(),
    )])
}

/// Ask, and read until the model's first words: the conversation and the
/// rest of the body.
pub(super) async fn asked_until_words(h: &Harness, body: Value) -> (i64, Body) {
    let resp = crate::server::app(h.ctx().clone())
        .oneshot(h.request("POST", "/agent/api/chat/stream", Some(body)))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let mut body = resp.into_body();
    let mut text = String::new();
    loop {
        let chunk = body.frame().await.unwrap().unwrap().into_data().unwrap();
        text.push_str(&String::from_utf8_lossy(&chunk));
        let seen = frames(&text);
        if seen.iter().any(|f| f["type"] == "token") {
            let start = seen.iter().find(|f| f["type"] == "start").unwrap();
            return (start["conversation_id"].as_i64().unwrap(), body);
        }
    }
}

pub(super) async fn chat_of(h: &Harness, conv: i64) -> Value {
    let (s, v) = h
        .json("GET", &format!("/agent/api/conversations/{}", conv), None)
        .await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    v
}

pub(crate) async fn idle(h: &Harness) {
    within("the answer to end", h.ctx().agent.runs().wait_idle()).await;
}

pub(super) fn messages_stored(h: &Harness) -> i64 {
    let conn = h.ctx().sqlite.conn().unwrap();
    conn.query_row("SELECT COUNT(*) FROM ag_message", [], |r| r.get(0))
        .unwrap()
}

/// The answers the chats hold, oldest first.
fn answers_stored(h: &Harness) -> Vec<String> {
    let conn = h.ctx().sqlite.conn().unwrap();
    let mut st = conn
        .prepare("SELECT content FROM ag_message WHERE role = 'assistant' ORDER BY id")
        .unwrap();
    let rows = st.query_map([], |r| r.get(0)).unwrap();
    rows.collect::<rusqlite::Result<_>>().unwrap()
}

#[tokio::test]
async fn an_answer_goes_on_when_the_page_is_left() {
    let (reply, go_on) = held("Hel", Reply::Text(vec!["lo"]));
    let h = harness(vec![reply]).await;
    let (conv, body) = asked_until_words(&h, json!({"message": "hi"})).await;
    drop(body);
    // The page that comes back is told it still answers, and has only the
    // question so far.
    let v = chat_of(&h, conv).await;
    assert_eq!(v["data"]["running"], true);
    assert_eq!(v["messages"].as_array().unwrap().len(), 1);
    let (_, list) = h.json("GET", "/agent/api/conversations", None).await;
    assert_eq!(list["data"][0]["running"], true);
    // It follows: what it missed, then the rest as it comes.
    go_on.notify_one();
    let path = format!("/agent/api/conversations/{}/live", conv);
    let (s, f, raw) = within("following", h.chat(&path, json!({"after": 0}))).await;
    assert_eq!(s, StatusCode::OK, "{}", raw);
    assert!(raw.starts_with(": heartbeat\n\n"));
    assert_eq!(types(&f), ["start", "token", "token", "usage", "done"]);
    idle(&h).await;
    let v = chat_of(&h, conv).await;
    assert_eq!(v["data"]["running"], false);
    assert_eq!(v["messages"][1]["content"], "Hello");
    assert_eq!(h.fake.sent().len(), 1, "following asks the model nothing");
}

#[tokio::test]
async fn following_starts_nothing_and_says_when_there_is_nothing_to_follow() {
    let h = harness(vec![Reply::Text(vec!["Hi."])]).await;
    let (_, f, _) = h
        .chat("/agent/api/chat/stream", json!({"message": "hi"}))
        .await;
    let conv = f[0]["conversation_id"].as_i64().unwrap();
    let path = format!("/agent/api/conversations/{}/live", conv);
    // Just ended: a page that asked while it ran misses nothing.
    let (s, f, _) = h.chat(&path, json!({"after": 1})).await;
    assert_eq!((s, types(&f)[0].as_str()), (StatusCode::OK, "token"));
    h.ctx().agent.stop_all();
    let (s, body) = h
        .call(h.request("POST", &path, Some(json!({"after": 0}))))
        .await;
    assert_eq!((s, body.as_str()), (StatusCode::NO_CONTENT, ""));
    for after in [json!(-1), json!(1.5), json!(true), json!("2")] {
        let (s, v) = h.json("POST", &path, Some(json!({"after": after}))).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{}", after);
        assert_eq!(v["message"], "after must be a whole number");
    }
    let (s, _) = h
        .json(
            "POST",
            "/agent/api/conversations/999/live",
            Some(json!({"after": 0})),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert_eq!(h.fake.sent().len(), 1);
}

#[tokio::test]
async fn a_chat_that_answers_refuses_an_edit_and_leaves_the_others_free() {
    let (reply, go_on) = held("One", Reply::Text(vec!["."]));
    let h = harness(vec![reply, Reply::Text(vec!["Other."])]).await;
    let (conv, body) = asked_until_words(&h, json!({"message": "first"})).await;
    let first = chat_of(&h, conv).await["messages"][0]["id"].clone();
    let edit = format!("/agent/api/conversations/{}/messages/{}", conv, first);
    let (s, v) = h.json("DELETE", &edit, None).await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(
        (v["kind"].as_str(), v["message"].as_str()),
        (Some("busy"), Some(crate::agent::chat::STILL_ANSWERING))
    );
    // Another chat is free meanwhile.
    let (s, f, _) = h
        .chat("/agent/api/chat/stream", json!({"message": "elsewhere"}))
        .await;
    assert_eq!(
        (s, f[1]["delta"].as_str()),
        (StatusCode::OK, Some("Other."))
    );
    go_on.notify_one();
    rest(body).await;
    let (s, v) = h.json("DELETE", &edit, None).await;
    assert_eq!((s, v["removed"].as_i64()), (StatusCode::OK, Some(2)));
}

/// The trader pressed Stop to ask something else.
#[tokio::test]
async fn a_question_right_after_stop_waits_for_the_stopped_answer() {
    let h = harness(vec![Reply::Hang, Reply::Text(vec!["Second."])]).await;
    let (start, body) = open_until_start(&h, json!({"message": "first"})).await;
    let run = start["run_id"].as_str().unwrap();
    let conv = start["conversation_id"].as_i64().unwrap();
    // Stopped sooner, the first question never reaches the model and the
    // second one is given the reply that never ends.
    h.fake.wait_for_requests(1).await;
    h.json("POST", &format!("/agent/api/chat/{}/cancel", run), None)
        .await;
    drop(body);
    let (s, f, raw) = h
        .chat(
            "/agent/api/chat/stream",
            json!({"message": "second", "conversation_id": conv}),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{}", raw);
    assert_eq!(f[1]["delta"], "Second.");
}

/// The brief's rule for every new path: an approval nobody gives places
/// nothing. The answer ends when the model asks for the order; the card
/// waits in the chat for ten minutes and is not offered after that.
#[tokio::test]
async fn an_order_asked_for_with_nobody_there_is_never_placed() {
    let (reply, go_on) = held("Buying.", order());
    let h = harness(vec![reply]).await;
    h.ctx().agent.set_toolkits(TEST_TOOLKITS);
    let (conv, body) = asked_until_words(
        &h,
        json!({"message": "buy 1 SBIN", "trading_enabled": true}),
    )
    .await;
    drop(body);
    go_on.notify_one();
    idle(&h).await;
    assert_eq!(h.fake.sent().len(), 1, "no tool answer went back");
    let v = chat_of(&h, conv).await;
    assert_eq!(v["data"]["running"], false);
    assert_eq!(v["messages"][1]["tools"], json!([]), "no tool ran");
    let waiting = v["open_requests"].as_array().unwrap();
    assert_eq!(waiting.len(), 1, "{}", v);
    assert_eq!(waiting[0]["kind"], "approval");
    let run = waiting[0]["run_id"].clone();
    h.t.clock.advance(chrono::Duration::minutes(10));
    assert_eq!(chat_of(&h, conv).await["open_requests"], json!([]));
    let late = json!({"run_id": run, "conversation_id": conv, "decisions": {"c9": true}});
    let (s, v) = h.json("POST", "/agent/api/chat/confirm", Some(late)).await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(v["message"], crate::agent::chat::approval::EXPIRED);
    assert_eq!(h.fake.sent().len(), 1);
}

/// Refused before the pause is claimed, so the card still works.
#[tokio::test]
async fn an_approval_given_while_the_chat_answers_can_be_given_again() {
    let h = harness(vec![order(), Reply::Text(vec!["Placed."])]).await;
    h.ctx().agent.set_toolkits(TEST_TOOLKITS);
    let (confirm, conv) = paused(&h).await;
    idle(&h).await;
    let caller = Caller {
        user: USER.into(),
        session: h.browser_session().to_string(),
        app: None,
    };
    let answers = hold(h.ctx(), &caller, conv, "", Surface::Chat).await;
    let approve =
        json!({"run_id": confirm["run_id"], "conversation_id": conv, "decisions": {"c9": true}});
    let (s, v) = h
        .json("POST", "/agent/api/chat/confirm", Some(approve.clone()))
        .await;
    assert_eq!(
        (s, v["kind"].as_str()),
        (StatusCode::CONFLICT, Some("busy"))
    );
    drop(answers.unwrap());
    let (s, f, raw) = h.chat("/agent/api/chat/confirm", approve).await;
    assert_eq!(s, StatusCode::OK, "{}", raw);
    assert_eq!(
        types(&f),
        ["start", "tool_start", "tool_end", "token", "usage", "done"]
    );
}

/// The trader approved and left: the order's outcome is in the chat.
#[tokio::test]
async fn an_approved_order_is_finished_and_stored_without_its_page() {
    let h = harness(vec![order(), Reply::Text(vec!["Placed."])]).await;
    h.ctx().agent.set_toolkits(TEST_TOOLKITS);
    let (confirm, conv) = paused(&h).await;
    let approve =
        json!({"run_id": confirm["run_id"], "conversation_id": conv, "decisions": {"c9": true}});
    let resp = crate::server::app(h.ctx().clone())
        .oneshot(h.request("POST", "/agent/api/chat/confirm", Some(approve)))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    drop(resp);
    idle(&h).await;
    let v = chat_of(&h, conv).await;
    let last = v["messages"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(last["content"], "Placed.");
    assert_eq!(last["tools"][0]["name"], "place_order");
    assert_eq!(v["open_requests"], json!([]));
}

/// Six answers are written at once, so one that kept its place after its end
/// would leave a place fewer until the app is started again. The ends of its
/// session are in `session_end`.
#[tokio::test]
async fn an_answer_gives_its_place_back_however_it_ends() {
    let h = harness(vec![
        Reply::Text(vec!["Hi."]),
        Reply::Fail(500, "{}"),
        order(),
        Reply::Text(vec!["Placed."]),
        Reply::Hang,
        Reply::Hang,
        Reply::Hang,
    ])
    .await;
    h.ctx().agent.set_toolkits(TEST_TOOLKITS);
    let taken = || h.ctx().agent.slots().open();
    let ask = "/agent/api/chat/stream";

    h.chat(ask, json!({"message": "hi"})).await;
    assert_eq!(taken(), 0, "finished");
    h.chat(ask, json!({"message": "hi"})).await;
    assert_eq!(taken(), 0, "refused by the provider");
    let (confirm, conv) = paused(&h).await;
    assert_eq!(taken(), 0, "waiting for an approval");
    let mut decided =
        json!({"run_id": confirm["run_id"], "conversation_id": conv, "decisions": {"c9": true}});
    h.chat("/agent/api/chat/confirm", decided.clone()).await;
    assert_eq!(taken(), 0, "approved and finished");

    // Turned away before anything is asked: an approval already given, and
    // a model that is not there.
    decided["decisions"] = json!({"c9": false});
    let (s, _) = h
        .json("POST", "/agent/api/chat/confirm", Some(decided))
        .await;
    assert!(s.is_client_error(), "{}", s);
    let unknown = json!({"message": "hi", "model_id": 999});
    let (s, _) = h.json("POST", ask, Some(unknown)).await;
    assert!(s.is_client_error(), "{}", s);
    assert_eq!(taken(), 0, "turned away");

    let (start, body) = open_until_start(&h, json!({"message": "think"})).await;
    let chat = start["conversation_id"].clone();
    let second = json!({"message": "and?", "conversation_id": chat, "surface": "voice"});
    let (s, _) = h.json("POST", ask, Some(second)).await;
    assert_eq!(s, StatusCode::CONFLICT);
    drop(body);
    assert_eq!(taken(), 1, "the answer goes on, and keeps its place");
    // An answer stopped sooner leaves its reply to the next question.
    within("the request", h.fake.wait_for_requests(5)).await;
    let stop = format!(
        "/agent/api/chat/{}/cancel",
        start["run_id"].as_str().unwrap()
    );
    h.json("POST", &stop, None).await;
    idle(&h).await;
    assert_eq!(taken(), 0, "stopped");

    let (start, body) = open_until_start(&h, json!({"message": "think"})).await;
    within("the request", h.fake.wait_for_requests(6)).await;
    let chat = format!("/agent/api/conversations/{}", start["conversation_id"]);
    h.json("DELETE", &chat, None).await;
    rest(body).await;
    assert_eq!(taken(), 0, "its chat deleted");

    h.ctx()
        .agent
        .set_turn_limit(std::time::Duration::from_millis(50));
    let slow = h.chat(ask, json!({"message": "slow"}));
    within("the cut-off", slow).await;
    assert_eq!(taken(), 0, "cut off");
}

/// The web's `test_the_stopped_answer_of_a_deleted_chat_is_stored_in_no_chat`.
#[tokio::test]
async fn deleting_a_chat_stops_its_answer_and_stores_it_nowhere() {
    for surface in ["chat", "chart"] {
        let (reply, _go_on) = held("Hel", Reply::Text(vec!["lo"]));
        let h = harness(vec![reply]).await;
        let (conv, body) =
            asked_until_words(&h, json!({"message": "hi", "surface": surface})).await;
        let path = format!("/agent/api/conversations/{}", conv);
        let (s, _) = h.json("DELETE", &path, None).await;
        assert_eq!(s, StatusCode::OK);
        let (_, later) = h
            .json("POST", "/agent/api/conversations", Some(json!({})))
            .await;
        assert!(later["data"]["id"].as_i64().unwrap() > conv, "a new number");
        assert_eq!(rest(body).await.last().unwrap()["reason"], "cancelled");
        idle(&h).await;
        within("the provider to be let go", h.fake.wait_all_closed()).await;
        assert_eq!(messages_stored(&h), 0, "{}", surface);
        let (s, _) = h
            .json("POST", &format!("{}/live", path), Some(json!({})))
            .await;
        assert_eq!(s, StatusCode::NOT_FOUND);
    }
}

/// What happens to the app while a run is being built.
struct Meanwhile<G, B> {
    model: ResolvedModel,
    gate: G,
    building: B,
}

#[async_trait]
impl<G, B> ModelResolver for Meanwhile<G, B>
where
    G: Fn(&AppState) + Send + Sync,
    B: Fn(&AppState) + Send + Sync,
{
    fn is_configured(&self, app: &AppState) -> bool {
        (self.gate)(app);
        true
    }
    async fn resolve(
        &self,
        app: &Arc<AppState>,
        _: Option<i64>,
    ) -> Result<ResolvedModel, ModelError> {
        (self.building)(app);
        Ok(self.model.clone())
    }
}

/// Run `gate` as a request's first checks do, and `building` once its chat
/// is held.
pub(super) fn meanwhile(
    h: &Harness,
    gate: impl Fn(&AppState) + Send + Sync + 'static,
    building: impl Fn(&AppState) + Send + Sync + 'static,
) {
    let model = fake_model(&h.fake.endpoint(), genai::adapter::AdapterKind::OpenAI);
    h.ctx().agent.set_resolver(Arc::new(Meanwhile {
        model,
        gate,
        building,
    }));
}

/// The web's `test_an_api_turn_whose_chat_is_deleted_before_its_question_is_stored_stops`.
#[tokio::test]
async fn a_chat_deleted_before_its_question_is_stored_asks_nothing() {
    let h = harness(vec![]).await;
    let (_, made) = h
        .json("POST", "/agent/api/conversations", Some(json!({})))
        .await;
    let conv = made["data"]["id"].as_i64().unwrap();
    meanwhile(
        &h,
        |_| {},
        |app| {
            let conn = app.sqlite.conn().unwrap();
            assert!(store::delete_conversation(&conn, 1, USER).unwrap());
        },
    );
    assert_eq!(conv, 1);
    let (s, v) = h
        .json(
            "POST",
            "/agent/api/chat/stream",
            Some(json!({"message": "hi", "conversation_id": conv})),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert_eq!(v["message"], crate::agent::chat::build::CONVERSATION_GONE);
    assert!(h.fake.sent().is_empty());
    assert_eq!(messages_stored(&h), 0);
    assert_eq!(h.ctx().agent.slots().open(), 0);
}

/// A chat read while its answer ends: the first look at the messages has only
/// the question, and the answer is stored before that look is told. It is
/// read again, or the page would be told that nothing is being written and
/// show no answer.
#[tokio::test]
async fn a_chat_read_while_its_answer_ends_has_the_whole_answer_once() {
    let (reply, go_on) = held("Hel", Reply::Text(vec!["lo"]));
    let h = harness(vec![reply]).await;
    let (conv, _page) = asked_until_words(&h, json!({"message": "hi"})).await;
    let read = || Box::pin(conversations::get(h.ctx(), USER, conv, None));
    let mut reading = read();
    // Looked at once, it has seen the answer running and its read is under
    // way. One that is over by then has met no end, and is begun again.
    while reading.as_mut().now_or_never().is_some() {
        reading = read();
    }
    // The read is done, and nobody has looked at what it found.
    h.ctx().drain_blocking_work().await;
    go_on.notify_one();
    idle(&h).await;
    assert_eq!(answers_stored(&h), ["Hello"]);
    let v = within("the read", reading).await.unwrap();
    assert_eq!(v["data"]["running"], false);
    let said: Vec<&Value> = v["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| &m["content"])
        .collect();
    assert_eq!(said, ["hi", "Hello"]);
}

/// An answer goes on without its page, so the end of the day must end it.
#[tokio::test]
async fn the_daily_boundary_ends_an_answer_from_before_it() {
    let h = harness(vec![Reply::Hang]).await;
    let before = h.ctx().now();
    let (_, body) = open_until_start(&h, json!({"message": "think"})).await;
    h.t.clock.advance(chrono::Duration::hours(17));
    assert!(crate::session::expire_if_crossed(h.ctx(), before).await);
    let f = within("the answer to end", rest(body)).await;
    assert_eq!(f.last().unwrap()["reason"], "cancelled");
}

/// What the answer had is in the chat after a quit.
#[tokio::test]
async fn a_quit_stores_what_the_answer_had() {
    let (reply, _go_on) = held("Half an answer", Reply::Text(vec!["."]));
    let h = harness(vec![reply]).await;
    let (_, body) = asked_until_words(&h, json!({"message": "hi"})).await;
    within("the quit", h.ctx().shutdown()).await;
    let f = rest(body).await;
    assert_eq!(f[0]["message"], crate::agent::run::CLOSING_MESSAGE);
    assert_eq!(answers_stored(&h), ["Half an answer"]);
}

/// The Agent's own part of the quit waits for it: nothing else of the
/// shutdown, which happens to take longer, is left to do so. Nothing is
/// awaited between the wait and the look.
#[tokio::test]
async fn the_agent_is_finished_once_its_answer_is_stored() {
    let (reply, _go_on) = held("Half an answer", Reply::Text(vec!["."]));
    let h = harness(vec![reply]).await;
    let (_, _page) = asked_until_words(&h, json!({"message": "hi"})).await;
    let agent = &h.ctx().agent;
    assert_eq!(agent.stop_all(), 1);
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(15);
    agent.finish(deadline).await;
    assert_eq!(answers_stored(&h), ["Half an answer"]);
}
