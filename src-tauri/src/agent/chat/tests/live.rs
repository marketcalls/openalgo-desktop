//! An answer without its page (web openalgo#2604, #2749, #2821): it goes on
//! when the page is left, can be followed again, never places an order
//! nobody approved, and ends with its chat, the session and the app.

use super::*;
use crate::agent::contract::model::{ModelError, ModelResolver, ResolvedModel};
use crate::agent::conversations::store;
use tokio::sync::Notify;

fn held(first: &'static str, rest: Reply) -> (Reply, Arc<Notify>) {
    let go_on = Arc::new(Notify::new());
    (Reply::Held(first, go_on.clone(), Box::new(rest)), go_on)
}

fn order() -> Reply {
    Reply::Calls(vec![(
        "c9",
        "place_order",
        r#"{"symbol":"SBIN","quantity":1}"#.into(),
    )])
}

/// Ask, and read until the model's first words: the conversation and the
/// rest of the body.
async fn asked_until_words(h: &Harness, body: Value) -> (i64, Body) {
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
            return (seen[0]["conversation_id"].as_i64().unwrap(), body);
        }
    }
}

async fn chat_of(h: &Harness, conv: i64) -> Value {
    let (s, v) = h
        .json("GET", &format!("/agent/api/conversations/{}", conv), None)
        .await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    v
}

async fn idle(h: &Harness) {
    within("the answer to end", h.ctx().agent.runs().wait_idle()).await;
}

fn messages_stored(h: &Harness) -> i64 {
    let conn = h.ctx().sqlite.conn().unwrap();
    conn.query_row("SELECT COUNT(*) FROM ag_message", [], |r| r.get(0))
        .unwrap()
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
async fn a_chat_that_answers_refuses_a_second_question_and_an_edit() {
    let (reply, go_on) = held("One", Reply::Text(vec!["."]));
    let h = harness(vec![reply, Reply::Text(vec!["Other."])]).await;
    let (conv, body) = asked_until_words(&h, json!({"message": "first"})).await;
    let again = json!({"message": "second", "conversation_id": conv});
    let (s, v) = h
        .json("POST", "/agent/api/chat/stream", Some(again.clone()))
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(
        (v["kind"].as_str(), v["message"].as_str()),
        (Some("busy"), Some(crate::agent::chat::STILL_ANSWERING))
    );
    let first = chat_of(&h, conv).await["messages"][0]["id"].clone();
    let edit = format!("/agent/api/conversations/{}/messages/{}", conv, first);
    let (s, v) = h.json("DELETE", &edit, None).await;
    assert_eq!(
        (s, v["kind"].as_str()),
        (StatusCode::CONFLICT, Some("busy"))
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
    assert_eq!(v["message"], crate::agent::chat::build::EXPIRED);
    assert_eq!(h.fake.sent().len(), 1);
}

/// Refused before the pause is claimed, so the card still works.
#[tokio::test]
async fn an_approval_given_while_the_chat_answers_can_be_given_again() {
    let (reply, go_on) = held("Thinking", Reply::Text(vec!["."]));
    let h = harness(vec![order(), reply, Reply::Text(vec!["Placed."])]).await;
    h.ctx().agent.set_toolkits(TEST_TOOLKITS);
    let (confirm, conv) = paused(&h).await;
    let (_, body) =
        asked_until_words(&h, json!({"message": "and why?", "conversation_id": conv})).await;
    let approve =
        json!({"run_id": confirm["run_id"], "conversation_id": conv, "decisions": {"c9": true}});
    let (s, v) = h
        .json("POST", "/agent/api/chat/confirm", Some(approve.clone()))
        .await;
    assert_eq!(
        (s, v["kind"].as_str()),
        (StatusCode::CONFLICT, Some("busy"))
    );
    go_on.notify_one();
    rest(body).await;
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
struct Meanwhile {
    model: ResolvedModel,
    gate: fn(&AppState),
    building: fn(&AppState),
}

#[async_trait]
impl ModelResolver for Meanwhile {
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

fn meanwhile(h: &Harness, gate: fn(&AppState), building: fn(&AppState)) {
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

/// A sign-out while the question is being checked: it is refused, or it
/// ends before it asks the model anything.
#[tokio::test]
async fn a_sign_out_during_the_checks_asks_no_model() {
    let sign_out = |app: &AppState| {
        app.agent.stop_all();
    };
    let h = harness(vec![]).await;
    meanwhile(&h, sign_out, |_| {});
    let ask = json!({"message": "hi"});
    let (s, v) = h
        .json("POST", "/agent/api/chat/stream", Some(ask.clone()))
        .await;
    assert_eq!(
        (s, v["message"].as_str()),
        (StatusCode::UNAUTHORIZED, Some("Not authenticated"))
    );
    let (_, list) = h.json("GET", "/agent/api/conversations", None).await;
    assert_eq!(list["data"], json!([]), "no empty chat is left");
    meanwhile(&h, |_| {}, sign_out);
    let (_, f, _) = h.chat("/agent/api/chat/stream", ask).await;
    assert_eq!(types(&f), ["start", "done"]);
    assert_eq!(f[1]["reason"], "cancelled");
    assert!(h.fake.sent().is_empty());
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
    let conn = h.ctx().sqlite.conn().unwrap();
    let kept: String = conn
        .query_row(
            "SELECT content FROM ag_message WHERE role = 'assistant'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(kept, "Half an answer");
}
