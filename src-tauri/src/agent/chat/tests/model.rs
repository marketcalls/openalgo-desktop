//! The model a chat runs on (web openalgo#2683): the one its first question
//! named or the trader moved it to, for every later question and approval.

use super::live::{idle, order};
use super::*;
use crate::agent::contract::model::{ModelError, ModelResolver, ResolvedModel};
use crate::agent::models::store::{self as models, NewModel};
use std::sync::Mutex;

/// The model each run asked for, in order.
pub(super) type Ids = Arc<Mutex<Vec<Option<i64>>>>;

/// Answers the fake model and keeps which one each run asked for.
struct Asked {
    model: ResolvedModel,
    ids: Ids,
}

#[async_trait]
impl ModelResolver for Asked {
    fn is_configured(&self, _: &AppState) -> bool {
        true
    }
    async fn resolve(
        &self,
        _: &Arc<AppState>,
        requested: Option<i64>,
    ) -> Result<ResolvedModel, ModelError> {
        self.ids.lock().unwrap().push(requested);
        Ok(self.model.clone())
    }
}

pub(super) async fn asked(script: Vec<Reply>) -> (Harness, Ids) {
    let h = harness(script).await;
    let ids = Ids::default();
    h.ctx().agent.set_resolver(Arc::new(Asked {
        model: fake_model(&h.fake.endpoint(), genai::adapter::AdapterKind::OpenAI),
        ids: ids.clone(),
    }));
    (h, ids)
}

pub(super) fn registered(h: &Harness, name: &str, enabled: bool) -> i64 {
    let new = NewModel {
        provider_kind: "openai".into(),
        model_name: name.into(),
        display_name: name.into(),
        default_reasoning_effort: "off".into(),
        enabled: Some(enabled),
        ..Default::default()
    };
    let conn = h.ctx().sqlite.conn().unwrap();
    models::create(&conn, &new, h.ctx().now()).unwrap().id
}

async fn opened(h: &Harness) -> i64 {
    let (_, v) = h
        .json("POST", "/agent/api/conversations", Some(json!({})))
        .await;
    v["data"]["id"].as_i64().unwrap()
}

pub(super) async fn own_model(h: &Harness, chat: i64) -> Value {
    let (s, v) = h
        .json("GET", &format!("/agent/api/conversations/{}", chat), None)
        .await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    v["data"]["model_id"].clone()
}

async fn ask(h: &Harness, body: Value) -> i64 {
    let (s, f, raw) = h.chat("/agent/api/chat/stream", body).await;
    assert_eq!(s, StatusCode::OK, "{}", raw);
    idle(h).await;
    f[0]["conversation_id"].as_i64().unwrap()
}

/// The web's `test_a_new_chat_keeps_the_model_its_first_message_named`.
#[tokio::test]
async fn a_new_chat_keeps_the_model_its_first_message_named() {
    let (h, ids) = asked(vec![
        Reply::Text(vec!["One."]),
        Reply::Text(vec!["Two."]),
        Reply::Text(vec!["Three."]),
    ])
    .await;
    let (first, other) = (registered(&h, "first", true), registered(&h, "other", true));
    let chat = ask(&h, json!({"message": "one", "model_id": first})).await;
    assert_eq!(own_model(&h, chat).await, json!(first));
    ask(&h, json!({"message": "two", "conversation_id": chat})).await;
    ask(
        &h,
        json!({"message": "three", "conversation_id": chat, "model_id": other}),
    )
    .await;
    assert_eq!(
        *ids.lock().unwrap(),
        [Some(first), Some(first), Some(other)],
        "a model the request names still wins"
    );
    assert_eq!(
        own_model(&h, chat).await,
        json!(first),
        "for that question only"
    );
}

#[tokio::test]
async fn a_chat_whose_first_message_named_none_follows_the_default() {
    let (h, ids) = asked(vec![Reply::Text(vec!["One."]), Reply::Text(vec!["Two."])]).await;
    let other = registered(&h, "other", true);
    let chat = ask(&h, json!({"message": "one"})).await;
    ask(
        &h,
        json!({"message": "two", "conversation_id": chat, "model_id": other}),
    )
    .await;
    assert_eq!(*ids.lock().unwrap(), [None, Some(other)]);
    assert_eq!(own_model(&h, chat).await, Value::Null);
}

/// The web's `_keep_own_model`: a refused first question leaves the chat on
/// no model.
#[tokio::test]
async fn a_refused_first_question_leaves_the_chat_on_no_model() {
    let h = harness(vec![]).await;
    let chat = opened(&h).await;
    let (s, _, raw) = h
        .chat(
            "/agent/api/chat/stream",
            json!({"message": "one", "conversation_id": chat, "model_id": 999}),
        )
        .await;
    assert!(s.is_client_error(), "{} {}", s, raw);
    assert_eq!(own_model(&h, chat).await, Value::Null);
}

/// The web's `test_a_chat_moves_to_another_model_and_back`.
#[tokio::test]
async fn a_chat_moves_to_another_model_and_back() {
    let (h, ids) = asked(vec![Reply::Text(vec!["One."]), Reply::Text(vec!["Two."])]).await;
    let other = registered(&h, "other", true);
    let chat = opened(&h).await;
    let path = format!("/agent/api/conversations/{}/model", chat);
    let (s, v) = h.json("PUT", &path, Some(json!({"model_id": other}))).await;
    assert_eq!((s, &v["data"]["model_id"]), (StatusCode::OK, &json!(other)));
    assert_eq!(v["data"]["id"], json!(chat));
    ask(&h, json!({"message": "one", "conversation_id": chat})).await;
    let (s, v) = h.json("PUT", &path, Some(json!({"model_id": null}))).await;
    assert_eq!(
        (s, &v["data"]["model_id"]),
        (StatusCode::OK, &Value::Null),
        "{}",
        v
    );
    ask(&h, json!({"message": "two", "conversation_id": chat})).await;
    assert_eq!(*ids.lock().unwrap(), [Some(other), None]);
}

#[tokio::test]
async fn a_move_to_what_is_no_enabled_model_is_refused() {
    let (h, _) = asked(vec![]).await;
    let off = registered(&h, "off", false);
    let chat = opened(&h).await;
    let path = format!("/agent/api/conversations/{}/model", chat);
    for named in [json!(off), json!(999)] {
        let (s, v) = h.json("PUT", &path, Some(json!({"model_id": named}))).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{}", v);
        assert_eq!(v["message"], "model_id names no enabled model");
    }
    for named in [json!("1"), json!(1.5), json!(true)] {
        let (s, v) = h.json("PUT", &path, Some(json!({"model_id": named}))).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{}", v);
        assert_eq!(
            v["message"],
            "model_id must be a model's id, or null for the default model"
        );
    }
    assert_eq!(own_model(&h, chat).await, Value::Null);
    let theirs = {
        let conn = h.ctx().sqlite.conn().unwrap();
        let store = crate::agent::conversations::store::create_conversation;
        store(&conn, "someone", None, "chat", h.ctx().now())
            .unwrap()
            .id
    };
    for unknown in [theirs, 999] {
        let path = format!("/agent/api/conversations/{}/model", unknown);
        let (s, _) = h.json("PUT", &path, Some(json!({"model_id": null}))).await;
        assert_eq!(s, StatusCode::NOT_FOUND);
    }
}

/// A chat on a model that was switched off is refused, not answered by
/// another model in silence.
#[tokio::test]
async fn a_chat_on_a_model_switched_off_is_refused() {
    let h = harness(vec![Reply::Text(vec!["Never."])]).await;
    let chat = opened(&h).await;
    let off = registered(&h, "off", false);
    {
        let conn = h.ctx().sqlite.conn().unwrap();
        crate::agent::conversations::store::set_model(&conn, chat, USER, Some(off)).unwrap();
    }
    let (s, _, raw) = h
        .chat(
            "/agent/api/chat/stream",
            json!({"message": "one", "conversation_id": chat}),
        )
        .await;
    assert!(s.is_client_error(), "{} {}", s, raw);
    assert!(h.fake.sent().is_empty(), "no model was asked");
}

/// An approval goes on with the chat's model, as the question it answers.
#[tokio::test]
async fn an_approval_runs_on_the_chats_model() {
    let (h, ids) = asked(vec![order(), Reply::Text(vec!["Denied."])]).await;
    h.ctx().agent.set_toolkits(TEST_TOOLKITS);
    let first = registered(&h, "first", true);
    let (_, f, raw) = h
        .chat(
            "/agent/api/chat/stream",
            json!({"message": "buy", "model_id": first}),
        )
        .await;
    let confirm = f.last().unwrap_or_else(|| panic!("{}", raw));
    assert_eq!(confirm["type"], "confirm", "{}", raw);
    idle(&h).await;
    let (s, _, raw) = h
        .chat(
            "/agent/api/chat/confirm",
            json!({
                "run_id": confirm["run_id"],
                "conversation_id": f[0]["conversation_id"],
                "decisions": {"c9": false},
            }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{}", raw);
    idle(&h).await;
    assert_eq!(*ids.lock().unwrap(), [Some(first), Some(first)]);
}
