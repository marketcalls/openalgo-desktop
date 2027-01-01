//! The Agent's pages update on pushed events (web
//! `test/test_agent_events.py`, openalgo#2633): a question asked over HTTP is
//! announced to every signed-in page, with ids and nothing else.

use super::security::{live_updates, serve, Ws};
use super::*;
use crate::agent::testing::{fake_model, FakeProvider, FakeResolver, Reply};

/// The next `agent_conversations` push on a connection, within ten seconds.
async fn next_news(ws: &mut Ws) -> Value {
    use futures_util::StreamExt;
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let got = tokio::time::timeout_at(deadline, ws.next()).await;
        let message = got.expect("no event came").expect("closed").unwrap();
        let Some(event) = message.to_text().ok().and_then(|t| t.strip_prefix("42")) else {
            continue;
        };
        let event: Value = serde_json::from_str(event).unwrap();
        if event[0] == crate::agent::events::CONVERSATIONS {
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

    let started = next_news(&mut ws).await;
    let chat = started["conversation_id"].as_i64().expect("which chat");
    assert_eq!(started, json!({"conversation_id": chat, "running": true}));
    let ended = next_news(&mut ws).await;
    assert_eq!(ended, json!({"conversation_id": chat, "running": false}));
}
