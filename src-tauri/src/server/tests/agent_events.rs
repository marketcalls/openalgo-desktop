//! The Agent's pages update on pushed events (web
//! `test/test_agent_events.py`, openalgo#2633): a question asked over HTTP is
//! announced to every signed-in page, with ids and nothing else.

use super::security::{live_updates, serve, Ws};
use super::*;
use crate::agent::events::{BOTS, CONVERSATIONS, QUEUE};
use crate::agent::testing::{fake_model, FakeProvider, FakeResolver, Reply};

/// The next push of `event` on a connection, within ten seconds.
async fn next_news(ws: &mut Ws, name: &str) -> Value {
    use futures_util::StreamExt;
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let got = tokio::time::timeout_at(deadline, ws.next()).await;
        let message = got.expect("no event came").expect("closed").unwrap();
        let Some(event) = message.to_text().ok().and_then(|t| t.strip_prefix("42")) else {
            continue;
        };
        let event: Value = serde_json::from_str(event).unwrap();
        if event[0] == name {
            return event[1].clone();
        }
    }
}

/// Another window's list of chats learns that one is answering, and that it
/// has ended, though it asked nothing. A question that is refused is none.
#[tokio::test]
async fn an_answer_is_announced_to_every_page_when_it_starts_and_ends() {
    let h = H::new();
    h.setup();
    let fake = FakeProvider::start(vec![Reply::Text(vec!["Up 1%."])]).await;
    let model = fake_model(&fake.endpoint(), genai::adapter::AdapterKind::OpenAI);
    h.ctx().agent.set_resolver(Arc::new(FakeResolver(model)));
    let (cookie, csrf) = h.session(true);
    let (elsewhere, _) = h.session(true);
    let s = serve(&h).await;
    let mut ws = live_updates(&s, &elsewhere).await.expect("connected");

    // Asked of the server the page is connected to: `H::send` builds another
    // one, and pushes go to the newest.
    let client = reqwest::Client::new();
    let url = format!("http://{}/agent/api/chat/stream", s.addr);
    let ask = |body: Value| {
        let req = client.post(&url).header("cookie", &cookie);
        req.header("x-csrftoken", &csrf).json(&body).send()
    };
    let refused = ask(json!({"message": ""})).await.unwrap();
    assert_eq!(refused.status(), StatusCode::BAD_REQUEST);
    let answer = ask(json!({"message": "How is SBIN?"})).await.unwrap();
    assert_eq!(answer.status(), StatusCode::OK);
    assert!(answer.text().await.unwrap().contains("Up 1%."));

    let started = next_news(&mut ws, CONVERSATIONS).await;
    let chat = started["conversation_id"].as_i64().expect("which chat");
    assert_eq!(started, json!({"conversation_id": chat, "running": true}));
    let ended = next_news(&mut ws, CONVERSATIONS).await;
    assert_eq!(ended, json!({"conversation_id": chat, "running": false}));
}

/// A message sent in one window shows in the chat's list in another.
#[tokio::test]
async fn a_message_that_waits_is_announced_to_every_page_by_its_chat_alone() {
    let h = H::new();
    h.setup();
    let fake = FakeProvider::start(vec![Reply::Hang]).await;
    let model = fake_model(&fake.endpoint(), genai::adapter::AdapterKind::OpenAI);
    h.ctx().agent.set_resolver(Arc::new(FakeResolver(model)));
    let (cookie, csrf) = h.session(true);
    let (elsewhere, _) = h.session(true);
    let s = serve(&h).await;
    let mut ws = live_updates(&s, &elsewhere).await.expect("connected");
    let client = reqwest::Client::new();
    let post = |path: String, body: Value| {
        let req = client.post(format!("http://{}/agent/api/{}", s.addr, path));
        req.header("cookie", &cookie)
            .header("x-csrftoken", &csrf)
            .json(&body)
            .send()
    };
    let question = json!({"message": "How is SBIN?"});
    let _answer = post("chat/stream".into(), question).await.unwrap();
    let chat = next_news(&mut ws, CONVERSATIONS).await["conversation_id"]
        .as_i64()
        .unwrap();
    let list = format!("conversations/{}/queue", chat);
    let message = json!({"message": "And INFY?"});
    let sent = post(list, message).await.unwrap();
    assert_eq!(sent.status(), StatusCode::CREATED);
    let news = next_news(&mut ws, QUEUE).await;
    assert_eq!(news, json!({"conversation_id": chat}));
}

/// A bot made, changed or deleted in one window is read again by the others.
#[tokio::test]
async fn a_changed_bot_is_announced_to_every_page() {
    let h = H::new();
    h.setup();
    let (cookie, csrf) = h.session(true);
    let (elsewhere, _) = h.session(true);
    let s = serve(&h).await;
    let mut ws = live_updates(&s, &elsewhere).await.expect("connected");
    let client = reqwest::Client::new();
    let send = |method: reqwest::Method, bot: &str, body: Value| {
        let url = format!("http://{}/agent/api/bots{}", s.addr, bot);
        let req = client.request(method, url).header("cookie", &cookie);
        req.header("x-csrftoken", &csrf).json(&body).send()
    };
    let made = send(reqwest::Method::POST, "", json!({"name": "Desk"})).await;
    let made: Value = made.unwrap().json().await.unwrap();
    assert_eq!(next_news(&mut ws, BOTS).await, json!({}));
    let desk = format!("/{}", made["data"]["id"]);
    for (method, body) in [
        (reqwest::Method::PATCH, json!({"name": "Night"})),
        (reqwest::Method::DELETE, json!({})),
    ] {
        let answer = send(method, &desk, body).await.unwrap();
        assert_eq!(answer.status(), StatusCode::OK);
        assert_eq!(next_news(&mut ws, BOTS).await, json!({}));
    }
}
