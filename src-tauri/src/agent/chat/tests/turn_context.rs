//! When a message was sent, and the chart it was sent beside, go to the model
//! with it and are nobody's words (the web's openalgo#2592): what an approval
//! says of its time, and that nothing that reads the trader's words reads them.

use super::follow_ups::{answered, follow_up, settled, until};
use super::live::{asked_until_words, held, idle, order};
use super::*;
use crate::agent::settings;
use chrono::Duration;

const CHAT: &str = "/agent/api/chat/stream";
/// What every block says of its message.
const SENT_AT: &str = "when this message was sent";
const SUMMARY: &str = "The operator asked what is trending.";

fn beside_a_chart(message: &str) -> Value {
    json!({"message": message, "chart_context": {"symbol": "SBIN", "interval": "5m"}})
}

/// Every column of the app's database that holds `words`, as table.column.
fn kept_in(h: &Harness, words: &str) -> Vec<String> {
    let conn = h.ctx().sqlite.conn().unwrap();
    let all = |sql: &str| -> Vec<String> {
        let mut st = conn.prepare(sql).unwrap();
        let rows = st.query_map([], |r| r.get(0)).unwrap();
        rows.collect::<rusqlite::Result<_>>().unwrap()
    };
    let columns = all("SELECT m.name || '\".\"' || c.name FROM sqlite_master m,
             pragma_table_info(m.name) c WHERE m.type = 'table' ORDER BY 1");
    let holds = |column: &String| {
        let (table, name) = column.split_once("\".\"").unwrap();
        let sql = format!(
            "SELECT EXISTS (SELECT 1 FROM \"{table}\" WHERE instr(CAST(\"{name}\" AS TEXT), ?1))"
        );
        conn.query_row(&sql, [words], |r| r.get::<_, bool>(0))
            .unwrap_or_else(|e| panic!("{column}: {e}"))
    };
    let found = columns.iter().filter(|column| holds(column));
    found.map(|column| column.replace("\".\"", ".")).collect()
}

fn system_of(request: &Value) -> &str {
    request["messages"][0]["content"].as_str().unwrap()
}

/// A chat beside a chart: a question, one sent into its answer, one that
/// waited, and enough more for its bot to notice what was said; then its
/// summary, and a spoken question. The block is in the runs' own messages and
/// nowhere else: not in a stored message, the title or a waiting message, not
/// in what the model that notices or the one that sums up is asked, and not in
/// what a page, the search or an export reads.
#[tokio::test]
async fn when_a_message_was_sent_is_kept_with_its_run_and_read_by_nothing_else() {
    let (reply, go_on) = held("One", Reply::Text(vec!["."]));
    let h = harness(vec![
        reply,
        Reply::Text(vec!["Two."]),
        Reply::Text(vec!["Three."]),
    ])
    .await;
    let on = json!({"memory_notice": true});
    settings::update(h.ctx(), on.as_object().unwrap()).unwrap();
    let (conv, body) = asked_until_words(&h, beside_a_chart("What is trending?")).await;
    let mut into = beside_a_chart("And this one?");
    into["follow_up"] = json!("steer");
    assert_eq!(follow_up(&h, conv, into).await["action"], "steer");
    let after = follow_up(&h, conv, beside_a_chart("And after it?")).await;
    assert_eq!(after["action"], "queue");
    assert!(kept_in(&h, SENT_AT).is_empty(), "nothing waits with it");
    go_on.notify_one();
    within("the answer", rest(body)).await;
    answered(&h, conv, 3).await;
    for n in 4..=6 {
        h.fake.push(Reply::Text(vec!["Noted."]));
        if n == 6 {
            h.fake.push(Reply::Text(vec!["[]"]));
        }
        let mut next = beside_a_chart(&format!("Question {n}"));
        next["conversation_id"] = json!(conv);
        let (s, _, raw) = h.chat(CHAT, next).await;
        assert_eq!(s, StatusCode::OK, "{}", raw);
    }
    within("the noticing", h.fake.wait_for_requests(7)).await;
    settled(&h).await;
    h.fake.push(Reply::Text(vec![SUMMARY]));
    let path = format!("/agent/api/conversations/{conv}/compact");
    let (s, v) = h.json("POST", &path, Some(json!({}))).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    until("the summary", || {
        kept_in(&h, SUMMARY).contains(&"ag_message.content".to_string())
    })
    .await;
    h.fake.push(Reply::Text(vec!["It is up."]));
    let spoken = json!({"message": "Is it up?", "surface": "voice"});
    let (s, _, raw) = h.chat(CHAT, spoken).await;
    assert_eq!(s, StatusCode::OK, "{}", raw);
    idle(&h).await;

    let sent = h.fake.sent();
    let (turns, others): (Vec<_>, Vec<_>) = sent
        .iter()
        .partition(|request| system_of(request).starts_with("RULE 1:"));
    assert_eq!((turns.len(), others.len()), (7, 2), "{:?}", others);
    for turn in turns {
        assert!(!system_of(turn).contains("RIGHT NOW"));
        assert!(turn["messages"].to_string().contains(SENT_AT));
    }
    for other in others {
        let asked = other["messages"].to_string();
        assert!(asked.contains("What is trending?"), "{asked}");
        for block in ["RIGHT NOW", SENT_AT, "chart_context"] {
            assert!(!asked.contains(block), "{block}: {asked}");
        }
    }
    for block in [SENT_AT, "RIGHT NOW"] {
        assert_eq!(kept_in(&h, block), ["ag_run.messages"], "{block}");
    }
    let chat = format!("/agent/api/conversations/{conv}");
    for (path, holds) in [
        ("/agent/api/conversations", "What is trending?"),
        (chat.as_str(), "And this one?"),
        ("/agent/api/conversations/search?q=trending", "trending"),
    ] {
        let (s, v) = h.json("GET", path, None).await;
        assert_eq!(s, StatusCode::OK, "{}", v);
        let v = v.to_string();
        assert!(v.contains(holds) && !v.contains(SENT_AT), "{path}: {v}");
    }
    let by_block = "/agent/api/conversations/search?q=when%20this%20message%20was%20sent";
    let (_, v) = h.json("GET", by_block, None).await;
    assert!(!v.to_string().contains("trending"), "{}", v);
    let export = h.request("GET", "/agent/api/transfer/export?chats=1", None);
    let answer = crate::server::app(h.ctx().clone())
        .oneshot(export)
        .await
        .unwrap();
    let file = answer.into_body().collect().await.unwrap().to_bytes();
    let parts = crate::zip::read_all(&file, u64::MAX).unwrap();
    let parts: Vec<String> = parts
        .into_iter()
        .map(|(_, text)| String::from_utf8(text).unwrap())
        .collect();
    assert!(parts.iter().any(|text| text.contains("What is trending?")));
    assert!(!parts.iter().any(|text| text.contains(SENT_AT)));
}

/// An earlier message goes again with the time it had, and one that was edited
/// away takes its time with it.
#[tokio::test]
async fn an_edited_message_is_sent_with_its_new_time_alone() {
    let h = harness(vec![
        Reply::Text(vec!["One."]),
        Reply::Text(vec!["Two."]),
        Reply::Text(vec!["Three."]),
    ])
    .await;
    let mut asked: Vec<i64> = Vec::new();
    let mut conv = Value::Null;
    for (n, message) in ["first", "second", "second, edited"].iter().enumerate() {
        if n == 2 {
            let path = format!("/agent/api/conversations/{}/messages/{}", conv, asked[1]);
            let (s, v) = h.json("DELETE", &path, None).await;
            assert_eq!(s, StatusCode::OK, "{}", v);
        }
        let ask = json!({"message": message, "conversation_id": conv});
        let (s, f, raw) = h.chat(CHAT, ask).await;
        assert_eq!(s, StatusCode::OK, "{}", raw);
        idle(&h).await;
        conv = f[0]["conversation_id"].clone();
        asked.push(f[0]["user_message_id"].as_i64().unwrap());
        h.t.clock.advance(Duration::minutes(2));
    }
    let last = h.fake.sent()[2]["messages"].to_string();
    assert_eq!(last.matches(SENT_AT).count(), 2, "{last}");
    for (time, there) in [("10:00", true), ("10:02", false), ("10:04", true)] {
        assert_eq!(last.contains(&format!(" {time} IST.")), there, "{time}");
    }
}

/// The web's `test_an_approved_run_states_when_the_approval_was_given`, through
/// the routes: that one prompt says it, and its question keeps its own time.
#[tokio::test]
async fn an_approved_run_is_told_when_it_was_approved() {
    let h = harness(vec![
        order(),
        Reply::Text(vec!["Bought."]),
        Reply::Text(vec!["Yes."]),
    ])
    .await;
    h.ctx().agent.set_toolkits(TEST_TOOLKITS);
    let buy = json!({"message": "buy 1 SBIN", "trading_enabled": true});
    let (_, f, raw) = h.chat(CHAT, buy).await;
    assert_eq!(f.last().unwrap()["type"], "confirm", "{}", raw);
    let conv = f[0]["conversation_id"].clone();
    h.t.clock.advance(Duration::minutes(5));
    let yes = json!({"run_id": f[0]["run_id"], "conversation_id": conv,
        "decisions": {"c9": true}, "trading_enabled": true});
    let (s, _, raw) = h.chat("/agent/api/chat/confirm", yes).await;
    assert_eq!(s, StatusCode::OK, "{}", raw);
    idle(&h).await;
    h.t.clock.advance(Duration::minutes(5));
    let next = json!({"message": "Is it filled?", "conversation_id": conv});
    h.chat(CHAT, next).await;
    let sent = h.fake.sent();
    let told = |n: usize, what: &str| {
        let told = system_of(&sent[n]).to_string();
        told.contains(what)
    };
    let approved = "RIGHT NOW\n- Current date and time when the operator answered the approval: ";
    assert_eq!([0, 1, 2].map(|n| told(n, approved)), [false, true, false]);
    assert!(told(1, " 10:05 IST."));
    let question = sent[1]["messages"][1]["content"].as_str().unwrap();
    assert!(
        question.starts_with("buy 1 SBIN\n\nRIGHT NOW\n"),
        "{question}"
    );
    assert!(question.ends_with(" 10:00 IST."), "{question}");
}
