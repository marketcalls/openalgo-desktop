//! Messages sent while a chat answers, through the routes the page uses
//! (the web's `test/test_agent_follow_ups.py`, `test_agent_steering.py`,
//! `test_agent_queue.py` and `test_agent_follow_ups_parity.py`): into the
//! answer, after it or in its place. None of them gives an approval, passes
//! one, or is asked for a session that has ended.

use super::live::{asked_until_words, chat_of, held, idle, meanwhile, messages_stored, order};
use super::session_end::ENDS;
use super::*;
use crate::agent::chat::{Caller, STILL_ANSWERING};
use crate::agent::conversations::store;
use crate::agent::follow_ups::{self, NO_LONGER_WAITING, QUEUE_FULL};
use crate::agent::settings;

const CHAT: &str = "/agent/api/chat/stream";

fn queue_of(conv: i64) -> String {
    format!("/agent/api/conversations/{}/queue", conv)
}

/// Send a message to a chat's list as the page does; what became of it.
pub(super) async fn follow_up(h: &Harness, conv: i64, body: Value) -> Value {
    let (s, v) = h.json("POST", &queue_of(conv), Some(body)).await;
    assert_eq!(s, StatusCode::CREATED, "{}", v);
    v
}

pub(super) async fn steer(h: &Harness, conv: i64, message: &str) -> Value {
    follow_up(h, conv, json!({"message": message, "follow_up": "steer"})).await
}

pub(super) async fn queue(h: &Harness, conv: i64, message: &str) -> Value {
    follow_up(h, conv, json!({"message": message})).await
}

/// Press a waiting message's own button.
pub(super) async fn press(
    h: &Harness,
    conv: i64,
    id: &Value,
    button: &str,
    all: bool,
) -> (StatusCode, Value) {
    let path = format!("{}/{}/{}", queue_of(conv), id, button);
    h.json("POST", &path, Some(json!({"all": all}))).await
}

pub(super) async fn waiting(h: &Harness, conv: i64) -> Vec<Value> {
    let (s, v) = h.json("GET", &queue_of(conv), None).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    v["data"].as_array().cloned().unwrap()
}

pub(super) fn rows(h: &Harness, conv: i64) -> Vec<follow_ups::store::Waiting> {
    follow_ups::store::list(&h.ctx().sqlite.conn().unwrap(), conv).unwrap()
}

/// A chat's stored messages: who, and what.
fn stored(h: &Harness, conv: i64) -> Vec<(String, String)> {
    store::list_messages(&h.ctx().sqlite.conn().unwrap(), conv, 500)
        .unwrap()
        .into_iter()
        .map(|m| (m.role, m.content))
        .collect()
}

pub(super) fn asked(h: &Harness, conv: i64) -> Vec<String> {
    stored(h, conv)
        .into_iter()
        .filter(|(role, _)| role == "user")
        .map(|(_, content)| content)
        .collect()
}

/// What the model read last in its request `n`.
fn told_last(h: &Harness, n: usize) -> (String, String) {
    let sent = h.fake.sent();
    let last = sent[n]["messages"].as_array().unwrap().last().unwrap();
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    (text(&last["role"]), text(&last["content"]))
}

fn words_of<'a>(frames: &'a [Value], kind: &str) -> Vec<&'a str> {
    frames
        .iter()
        .filter(|f| f["type"] == kind)
        .map(|f| f["content"].as_str().unwrap())
        .collect()
}

/// A question whose answer says nothing until it is stopped; its request has
/// reached the provider, so the replies after it are for the next ones.
async fn hanging(h: &Harness) -> (String, i64, Body) {
    let (start, body) = open_until_start(h, json!({"message": "first"})).await;
    within("the request", h.fake.wait_for_requests(1)).await;
    (
        start["run_id"].as_str().unwrap().to_string(),
        start["conversation_id"].as_i64().unwrap(),
        body,
    )
}

fn stop(h: &Harness, run: &str) {
    assert!(h.ctx().agent.runs().cancel(run, h.browser_session()));
}

pub(super) async fn until(step: &str, check: impl Fn() -> bool) {
    within(step, async {
        while !check() {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    })
    .await;
}

/// Wait until the chat has asked `n` questions and is free again.
pub(super) async fn answered(h: &Harness, conv: i64, n: usize) {
    until(&format!("{} questions to be answered", n), || {
        let rows = stored(h, conv);
        let open = h.ctx().agent.runs().is_running(conv);
        let last = rows.last().is_some_and(|(role, _)| role == "assistant");
        !open && last && rows.iter().filter(|(role, _)| role == "user").count() == n
    })
    .await;
}

/// The chat's end was seen to, and nothing more came of it: a question that
/// was wrongly started would be held or stored by then.
pub(super) async fn settled(h: &Harness) {
    idle(h).await;
    for _ in 0..3 {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        idle(h).await;
    }
}

fn senders(h: &Harness) -> usize {
    h.ctx().agent.follow_ups().count()
}

/// The web's `test_an_api_model_takes_two_messages_sent_during_a_tool_call_and_answers_them`
/// and `test_a_message_sent_during_a_tool_batch_is_taken_in_after_the_whole_batch`.
#[tokio::test]
async fn messages_sent_during_a_tool_round_are_taken_in_after_it() {
    let quote = Reply::Calls(vec![("c1", "get_quote", r#"{"symbol":"SBIN"}"#.into())]);
    let (reply, go_on) = held("Looking.", quote);
    let h = harness(vec![reply, Reply::Text(vec!["Both."])]).await;
    h.ctx().agent.set_toolkits(TEST_TOOLKITS);
    let (conv, body) = asked_until_words(&h, json!({"message": "my funds?"})).await;
    let first = steer(&h, conv, "Also my positions").await;
    let second = steer(&h, conv, "And the holdings").await;
    assert_eq!(
        (&first["action"], &second["action"]),
        (&json!("steer"), &json!("steer"))
    );
    assert_eq!(first["started"], false);
    let listed = second["queue"].as_array().unwrap();
    assert!(listed.iter().all(|m| m["steering"] == true), "{}", second);
    assert!(listed.iter().all(|m| m["waits_for_you"] == false));
    // Handed over, so neither removed nor sent again.
    let id = &first["data"]["id"];
    let (s, v) = press(&h, conv, id, "restart", false).await;
    assert_eq!(
        (s, &v["message"]),
        (StatusCode::NOT_FOUND, &json!(NO_LONGER_WAITING))
    );
    let gone = format!("{}/{}", queue_of(conv), id);
    assert_eq!(h.json("DELETE", &gone, None).await.0, StatusCode::NOT_FOUND);

    go_on.notify_one();
    let f = within("the answer", rest(body)).await;
    assert_eq!(
        types(&f),
        [
            "usage",
            "tool_start",
            "tool_end",
            "steered",
            "steered",
            "token",
            "usage",
            "done"
        ]
    );
    assert_eq!(
        words_of(&f, "steered"),
        ["Also my positions", "And the holdings"]
    );
    assert_eq!(
        told_last(&h, 1),
        (
            "user".into(),
            "Also my positions\n\nAnd the holdings".into()
        )
    );
    let sent = h.fake.sent();
    let before = &sent[1]["messages"].as_array().unwrap();
    assert_eq!(before[before.len() - 2]["role"], "tool", "after the batch");

    answered(&h, conv, 3).await;
    let v = chat_of(&h, conv).await;
    let m = v["messages"].as_array().unwrap();
    let got: Vec<Value> = m
        .iter()
        .map(|m| json!([m["role"], m["content"], m["sent_mid_turn"]]))
        .collect();
    assert_eq!(
        got,
        [
            json!(["user", "my funds?", false]),
            json!(["assistant", "Looking.", false]),
            json!(["user", "Also my positions", true]),
            json!(["user", "And the holdings", true]),
            json!(["assistant", "Both.", false]),
        ]
    );
    assert_eq!(m[1]["tools"][0]["name"], "get_quote");
    assert_eq!(f[3]["message_id"], m[2]["id"]);
    assert_eq!(f[3]["answer_id"], m[1]["id"]);
    assert_eq!(f[4]["answer_id"], "", "nothing was written between them");
    assert!(waiting(&h, conv).await.is_empty());
    assert_eq!(senders(&h), 0);
}

/// A message that is gone by the time it would be taken in cuts nothing out
/// of the answer: what was written before it stays in front of the rest.
#[tokio::test]
async fn an_answer_stays_whole_when_a_message_cannot_be_taken_in() {
    let quote = Reply::Calls(vec![("c1", "get_quote", r#"{"symbol":"SBIN"}"#.into())]);
    let (reply, go_on) = held("Looking.", quote);
    let h = harness(vec![reply, Reply::Text(vec!["Here."])]).await;
    h.ctx().agent.set_toolkits(TEST_TOOLKITS);
    let (conv, body) = asked_until_words(&h, json!({"message": "my funds?"})).await;
    steer(&h, conv, "Also my positions").await;
    let conn = h.ctx().sqlite.conn().unwrap();
    conn.execute("DELETE FROM ag_queued_message", []).unwrap();
    go_on.notify_one();
    let f = within("the answer", rest(body)).await;
    assert!(words_of(&f, "steered").is_empty());
    answered(&h, conv, 1).await;
    let answers: Vec<String> = stored(&h, conv)
        .into_iter()
        .filter(|(role, _)| role == "assistant")
        .map(|(_, content)| content)
        .collect();
    assert_eq!(answers.len(), 1, "{answers:?}");
    assert!(
        answers[0].starts_with("Looking.") && answers[0].ends_with("Here."),
        "{answers:?}"
    );
}

/// The same read asked again for a new message is not the model running in a
/// circle: the count of equal steps begins again with it.
#[tokio::test]
async fn a_message_taken_in_begins_the_count_of_equal_steps_again() {
    let quote = || Reply::Calls(vec![("c1", "get_quote", r#"{"symbol":"SBIN"}"#.into())]);
    let (reply, go_on) = held("Looking.", quote());
    let script = vec![
        quote(),
        quote(),
        quote(),
        reply,
        quote(),
        Reply::Text(vec!["Done."]),
    ];
    let h = harness(script).await;
    h.ctx().agent.set_toolkits(TEST_TOOLKITS);
    let (conv, body) = asked_until_words(&h, json!({"message": "watch SBIN"})).await;
    steer(&h, conv, "And once more").await;
    go_on.notify_one();
    let f = within("the answer", rest(body)).await;
    assert_eq!(words_of(&f, "steered"), ["And once more"]);
    assert_eq!(h.fake.sent().len(), 6);
    assert!(f.iter().all(|x| x["type"] != "notice"), "{f:?}");
}

/// An answer may use a set number of tools. A message that carries it on is a
/// question of its own, so it may use as many again.
#[tokio::test]
async fn a_message_that_carries_an_answer_on_has_its_own_number_of_tools() {
    let quote = |id: &'static str| (id, "get_quote", r#"{"symbol":"SBIN"}"#.to_string());
    let all = Reply::Calls(vec![quote("c1"); crate::agent::run::TOOL_CALL_LIMIT]);
    let (reply, go_on) = held("One", Reply::Text(vec!["."]));
    let script = vec![
        all,
        reply,
        Reply::Calls(vec![quote("c2")]),
        Reply::Text(vec!["Two."]),
    ];
    let h = harness(script).await;
    h.ctx().agent.set_toolkits(TEST_TOOLKITS);
    let (conv, body) = asked_until_words(&h, json!({"message": "first"})).await;
    steer(&h, conv, "second").await;
    go_on.notify_one();
    let f = within("the answer", rest(body)).await;
    assert_eq!(words_of(&f, "steered"), ["second"]);
    let ran = f.iter().filter(|x| x["type"] == "tool_end").count();
    assert_eq!(ran, 1, "the new question's own read: {f:?}");
}

/// The web's `test_messages_sent_while_the_answer_is_written_carry_the_turn_on`
/// and `test_the_turns_usage_counts_every_run_it_took`.
#[tokio::test]
async fn a_message_sent_while_the_last_words_are_written_carries_the_answer_on() {
    let (reply, go_on) = held("One", Reply::Text(vec!["."]));
    let h = harness(vec![reply, Reply::Text(vec!["Two."])]).await;
    let (conv, body) = asked_until_words(&h, json!({"message": "first"})).await;
    steer(&h, conv, "second").await;
    go_on.notify_one();
    let f = within("the answer", rest(body)).await;
    assert_eq!(
        types(&f),
        ["token", "usage", "steered", "token", "usage", "done"]
    );
    answered(&h, conv, 2).await;
    let all: Vec<String> = stored(&h, conv).into_iter().map(|(_, c)| c).collect();
    assert_eq!(all, ["first", "One.", "second", "Two."]);
    // One run, whose usage is booked once and stands under its last answer.
    assert_eq!(f[4]["input_tokens"], 200);
    let v = chat_of(&h, conv).await;
    let kinds =
        |n: usize| -> Vec<String> { types(v["messages"][n]["notices"].as_array().unwrap()) };
    assert_eq!(kinds(1), ["run"]);
    assert_eq!(kinds(3), ["usage", "run"]);
    let (_, month) = h.json("GET", "/agent/api/usage", None).await;
    assert_eq!(month["data"]["by_billing"]["metered"]["rows"], 1);
    // The next question is asked with the whole of it.
    h.fake.push(Reply::Text(vec!["Three."]));
    h.chat(CHAT, json!({"message": "third", "conversation_id": conv}))
        .await;
    let replayed: Vec<String> = h.fake.sent()[2]["messages"]
        .as_array()
        .unwrap()
        .iter()
        .skip(1)
        .map(|m| untimed(&m["content"]))
        .collect();
    // Earlier questions are replayed as data, the one that carried on too.
    let earlier = |question: &str| format!("<user_text>\n{}\n</user_text>", question);
    assert_eq!(
        replayed,
        [
            earlier("first").as_str(),
            "One.",
            earlier("second").as_str(),
            "Two.",
            "third"
        ]
    );
}

/// The web's `test_a_second_tab_sending_into_a_running_api_turn_steers_it`,
/// `test_a_second_tab_queues_when_the_trader_set_queue_as_the_default` and
/// `test_an_api_chat_sends_its_waiting_question_when_the_answer_ends`.
#[tokio::test]
async fn a_second_page_asking_an_answering_chat_does_what_enter_is_set_to() {
    for usual in ["steer", "queue"] {
        let (reply, go_on) = held("One", Reply::Text(vec!["."]));
        let h = harness(vec![reply, Reply::Text(vec!["Two."])]).await;
        settings::update(
            h.ctx(),
            json!({"follow_up_default": usual}).as_object().unwrap(),
        )
        .unwrap();
        let (conv, body) = asked_until_words(&h, json!({"message": "first"})).await;
        let second = json!({"message": "second", "conversation_id": conv});
        let (s, v) = h.json("POST", CHAT, Some(second)).await;
        assert_eq!(s, StatusCode::ACCEPTED, "{}", v);
        assert_eq!(
            v["follow_up"],
            json!({"conversation_id": conv, "action": usual, "held": null, "started": false})
        );
        assert_eq!(v["queue"][0]["content"], "second");
        let (_, list) = h.json("GET", "/agent/api/conversations", None).await;
        assert_eq!(list["data"][0]["queued"], 1);
        go_on.notify_one();
        let f = within("the answer", rest(body)).await;
        assert_eq!(words_of(&f, "steered").len(), usize::from(usual == "steer"));
        answered(&h, conv, 2).await;
        let all: Vec<String> = stored(&h, conv).into_iter().map(|(_, c)| c).collect();
        assert_eq!(all, ["first", "One.", "second", "Two."], "{}", usual);
        let (_, list) = h.json("GET", "/agent/api/conversations", None).await;
        assert_eq!(list["data"][0]["queued"], 0);
    }
}

/// The web's `test_a_voice_send_into_a_running_turn_is_refused_never_steered_or_queued`.
#[tokio::test]
async fn a_spoken_question_never_waits_and_is_never_sent_in() {
    let (reply, go_on) = held("One", Reply::Text(vec!["."]));
    let h = harness(vec![reply]).await;
    let (conv, body) = asked_until_words(&h, json!({"message": "first"})).await;
    let spoken = json!({"message": "Buy two lots", "conversation_id": conv, "surface": "voice"});
    let (s, v) = h.json("POST", CHAT, Some(spoken)).await;
    assert_eq!(
        (s, &v["message"]),
        (StatusCode::CONFLICT, &json!(STILL_ANSWERING))
    );
    go_on.notify_one();
    within("the answer", rest(body)).await;
    settled(&h).await;
    assert!(waiting(&h, conv).await.is_empty());
    assert_eq!(asked(&h, conv), ["first"]);
}

/// The web's `test_a_queued_message_waits_through_stop_and_runs_as_the_next_turn`
/// and `test_stop_and_send_stops_the_turn_and_sends_the_message_next`.
#[tokio::test]
async fn what_waits_is_asked_after_a_stop_and_stop_and_send_goes_first() {
    for button in [None, Some("restart")] {
        let h = harness(vec![
            Reply::Hang,
            Reply::Text(vec!["Two."]),
            Reply::Text(vec!["Three."]),
        ])
        .await;
        let (run, conv, body) = hanging(&h).await;
        let queued = queue(&h, conv, "waiting").await;
        assert_eq!(
            (&queued["action"], &queued["held"]),
            (&json!("queue"), &json!(null))
        );
        let expected = match button {
            None => {
                stop(&h, &run);
                answered(&h, conv, 2).await;
                vec!["first", "waiting"]
            }
            Some(_) => {
                let now = json!({"message": "instead", "follow_up": "restart"});
                let v = follow_up(&h, conv, now).await;
                assert_eq!(
                    (&v["action"], &v["held"]),
                    (&json!("queue"), &json!("restart"))
                );
                answered(&h, conv, 3).await;
                vec!["first", "instead", "waiting"]
            }
        };
        let f = within("the stopped answer", rest(body)).await;
        assert_eq!(f.last().unwrap()["reason"], "cancelled");
        assert_eq!(asked(&h, conv), expected);
        assert!(waiting(&h, conv).await.is_empty());
    }
}

/// The web's `test_steer_all_takes_every_waiting_message_in_as_one`, with
/// the same for stop and send.
#[tokio::test]
async fn waiting_messages_are_sent_together_from_their_own_buttons() {
    for button in ["steer", "restart"] {
        let (reply, go_on) = held("One", Reply::Text(vec!["."]));
        let h = harness(vec![reply, Reply::Text(vec!["Two."])]).await;
        let (conv, body) = asked_until_words(&h, json!({"message": "first"})).await;
        let first = queue(&h, conv, "Positions too").await;
        queue(&h, conv, "And holdings").await;
        let (s, v) = press(&h, conv, &first["data"]["id"], button, true).await;
        assert_eq!(s, StatusCode::OK, "{}", v);
        if button == "steer" {
            assert_eq!(
                (&v["steered"], &v["started"]),
                (&json!(true), &json!(false))
            );
            let left = v["data"].as_array().unwrap().len();
            assert_eq!(left, 2, "until the answer takes them in");
        }
        go_on.notify_one();
        within("the answer", rest(body)).await;
        answered(&h, conv, 2).await;
        assert_eq!(
            asked(&h, conv),
            ["first", "Positions too\n\nAnd holdings"],
            "{}",
            button
        );
        let (s, _) = press(&h, conv, &first["data"]["id"], button, false).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{}: sent once", button);
    }
}

/// The web's `test_a_picture_an_api_turn_cannot_take_waits_for_the_next_turn`,
/// and the desktop's rule for a message with other switches.
#[tokio::test]
async fn what_the_answer_cannot_take_waits_for_one_of_its_own() {
    let file = json!([{"name": "levels.txt", "data": "data:text/plain;base64,MjQwMDA="}]);
    for (more, held_by) in [
        (json!({"attachments": file}), "files"),
        (json!({"trading_enabled": true}), "switches"),
        (json!({"web_search": false}), "switches"),
    ] {
        let (reply, go_on) = held("One", Reply::Text(vec!["."]));
        let h = harness(vec![reply, Reply::Text(vec!["Two."])]).await;
        let (conv, body) = asked_until_words(&h, json!({"message": "first"})).await;
        let mut message = json!({"message": "second", "follow_up": "steer"});
        for (k, v) in more.as_object().unwrap() {
            message[k] = v.clone();
        }
        let v = follow_up(&h, conv, message).await;
        assert_eq!(
            (&v["action"], &v["held"]),
            (&json!("queue"), &json!(held_by)),
            "{}",
            more
        );
        go_on.notify_one();
        let f = within("the answer", rest(body)).await;
        assert!(words_of(&f, "steered").is_empty());
        answered(&h, conv, 2).await;
        let told = told_last(&h, 1).1;
        assert!(told.starts_with("second"), "{}", told);
        assert_eq!(told.contains("24000"), held_by == "files", "{}", told);
    }
}

/// The order rule of the brief: a message is text for the model and never an
/// answer to a card, and what waits is not asked past one.
#[tokio::test]
async fn a_message_gives_no_approval_and_is_not_asked_past_one() {
    let (reply, go_on) = held("Buying.", order());
    let h = harness(vec![
        reply,
        Reply::Text(vec!["Placed."]),
        Reply::Text(vec!["Yes."]),
    ])
    .await;
    h.ctx().agent.set_toolkits(TEST_TOOLKITS);
    let buy = json!({"message": "buy 1 SBIN", "trading_enabled": true});
    let (conv, body) = asked_until_words(&h, buy).await;
    let yes = json!({"message": "yes, approve it", "trading_enabled": true, "follow_up": "steer"});
    let v = follow_up(&h, conv, yes.clone()).await;
    assert_eq!(v["action"], "steer");
    go_on.notify_one();
    let f = within("the answer", rest(body)).await;
    assert_eq!(f.last().unwrap()["type"], "confirm");
    let confirm = f.last().unwrap().clone();
    until("the message to wait again", || {
        rows(&h, conv)
            .iter()
            .all(|m| !m.steering && m.held.as_deref() == Some("person"))
    })
    .await;
    // Sent again in every way, and another one beside it.
    let id = v["data"]["id"].clone();
    for button in ["steer", "restart"] {
        let (s, v) = press(&h, conv, &id, button, true).await;
        assert_eq!((s, &v["started"]), (StatusCode::OK, &json!(false)), "{}", v);
        assert_eq!(v["data"][0]["held"], "person");
    }
    let more = follow_up(&h, conv, yes).await;
    assert_eq!(
        (&more["action"], &more["held"], &more["started"]),
        (&json!("queue"), &json!("person"), &json!(false))
    );
    settled(&h).await;
    assert_eq!(h.fake.sent().len(), 1, "nothing was asked and nothing ran");
    assert_eq!(asked(&h, conv), ["buy 1 SBIN"]);
    let v = chat_of(&h, conv).await;
    assert_eq!(
        v["open_requests"].as_array().unwrap().len(),
        1,
        "the card waits"
    );

    // The trader decides on the card; then the messages are asked.
    let approve =
        json!({"run_id": confirm["run_id"], "conversation_id": conv, "decisions": {"c9": true}});
    let (s, f, raw) = h.chat("/agent/api/chat/confirm", approve).await;
    assert_eq!(s, StatusCode::OK, "{}", raw);
    assert_eq!(types(&f)[1..3], ["tool_start", "tool_end"]);
    answered(&h, conv, 2).await;
    assert_eq!(asked(&h, conv)[1], "yes, approve it\n\nyes, approve it");
}

/// An approval that came up while the waiting question was being checked.
#[tokio::test]
async fn an_approval_that_comes_up_meanwhile_is_not_passed_either() {
    let h = harness(vec![Reply::Hang, Reply::Text(vec!["Two."])]).await;
    let (run, conv, body) = hanging(&h).await;
    queue(&h, conv, "waiting").await;
    meanwhile(
        &h,
        |_| {},
        move |app| {
            let now = app.now();
            let card = store::PausedRow {
                run_id: "r9".into(),
                conversation_id: conv,
                session_id: "s".into(),
                user_id: USER.into(),
                pending: "{}".into(),
                paused_at: store::stamp(now),
                expires_at: store::stamp(now + chrono::Duration::minutes(10)),
            };
            store::save_paused(&app.sqlite.conn().unwrap(), &card).unwrap();
        },
    );
    stop(&h, &run);
    within("the stopped answer", rest(body)).await;
    until("the list to say so", || {
        rows(&h, conv)[0].held.as_deref() == Some("person")
    })
    .await;
    settled(&h).await;
    assert_eq!(h.fake.sent().len(), 1);
    assert_eq!(asked(&h, conv), ["first"]);
    assert_eq!(senders(&h), 1, "it is asked once the card is decided");
}

/// An approval that ran out with the trader away: nothing is asked by
/// itself then, and the trader's own press asks it.
#[tokio::test]
async fn a_message_behind_an_approval_that_ran_out_is_asked_when_the_trader_sends_it() {
    let (reply, go_on) = held("Buying.", order());
    let h = harness(vec![reply, Reply::Text(vec!["Yes."])]).await;
    h.ctx().agent.set_toolkits(TEST_TOOLKITS);
    let buy = json!({"message": "buy 1 SBIN", "trading_enabled": true});
    let (conv, body) = asked_until_words(&h, buy).await;
    let v = queue(&h, conv, "and my positions?").await;
    go_on.notify_one();
    within("the answer", rest(body)).await;
    until("the list to say so", || {
        rows(&h, conv)[0].held.as_deref() == Some("person")
    })
    .await;
    h.t.clock.advance(chrono::Duration::minutes(10));
    settled(&h).await;
    assert_eq!(h.fake.sent().len(), 1);
    let (s, v) = press(&h, conv, &v["data"]["id"], "steer", false).await;
    assert_eq!((s, &v["started"]), (StatusCode::OK, &json!(true)), "{}", v);
    assert_eq!(v["data"], json!([]));
    answered(&h, conv, 2).await;
}

/// A queued question is asked as one typed then: its own order waits for
/// the trader too.
#[tokio::test]
async fn an_order_asked_for_by_a_waiting_question_waits_for_its_approval() {
    let (reply, go_on) = held("One", Reply::Text(vec!["."]));
    let h = harness(vec![reply, order()]).await;
    h.ctx().agent.set_toolkits(TEST_TOOLKITS);
    let (conv, body) = asked_until_words(&h, json!({"message": "first"})).await;
    let buy = json!({"message": "buy 1 SBIN", "trading_enabled": true});
    follow_up(&h, conv, buy).await;
    go_on.notify_one();
    within("the answer", rest(body)).await;
    until("the card", || {
        let conn = h.ctx().sqlite.conn().unwrap();
        let open = store::open_approvals(&conn, conv, h.ctx().now()).unwrap();
        open.len() == 1 && !h.ctx().agent.runs().is_running(conv)
    })
    .await;
    settled(&h).await;
    assert_eq!(h.fake.sent().len(), 2, "no tool answer went back");
    let v = chat_of(&h, conv).await;
    let all = v["messages"].as_array().unwrap();
    assert!(all.iter().all(|m| m["tools"] == json!([])), "no tool ran");
}

/// The brief's rule: a queued question starts only for a session still
/// signed in, never after a sign-out or a lock.
#[tokio::test]
async fn nothing_waiting_is_asked_once_its_session_has_ended() {
    for (how, end) in ENDS {
        let h = harness(vec![Reply::Hang, Reply::Text(vec!["Two."])]).await;
        let (_, conv, body) = hanging(&h).await;
        let sent_in = steer(&h, conv, "into it").await;
        assert_eq!(sent_in["action"], "steer");
        queue(&h, conv, "after it").await;
        assert_eq!(senders(&h), 2);
        end(h.ctx(), h.browser_session());
        assert_eq!(rest(body).await.last().unwrap()["reason"], "cancelled");
        settled(&h).await;
        assert_eq!(senders(&h), 0, "{}", how);
        assert_eq!(h.fake.sent().len(), 1, "{}: a question was asked", how);
        if how != "an account reset" {
            until("both to wait", || {
                rows(&h, conv).iter().filter(|m| !m.steering).count() == 2
            })
            .await;
            assert_eq!(asked(&h, conv), ["first"], "{}", how);
        }
    }
}

/// The session ends while the waiting question is being checked.
#[tokio::test]
async fn a_waiting_question_whose_session_ends_meanwhile_is_not_asked() {
    for (how, end) in ENDS {
        for held in [false, true] {
            let h = harness(vec![Reply::Hang, Reply::Text(vec!["Two."])]).await;
            let (run, conv, body) = hanging(&h).await;
            queue(&h, conv, "after it").await;
            let id = h.browser_session().to_string();
            let ends = move |app: &AppState| end(app, &id);
            match held {
                false => meanwhile(&h, ends, |_| {}),
                true => meanwhile(&h, |_| {}, ends),
            }
            stop(&h, &run);
            within("the stopped answer", rest(body)).await;
            until("its session to end", || {
                !crate::session::is_signed_in(h.ctx(), h.browser_session())
            })
            .await;
            settled(&h).await;
            assert_eq!(h.fake.sent().len(), 1, "{} ({})", how, held);
            assert_eq!(senders(&h), 0, "{} ({})", how, held);
            if how != "an account reset" {
                assert_eq!(rows(&h, conv).len(), 1, "{} ({}): it waits", how, held);
                assert_eq!(asked(&h, conv), ["first"], "{} ({})", how, held);
            }
        }
    }
}

/// After a sign-out, a lock or a restart nobody has sent what waits: it says
/// so, and the trader signed in now sends it.
#[tokio::test]
async fn what_an_ended_session_left_waits_for_the_trader() {
    let h = harness(vec![Reply::Hang, Reply::Text(vec!["Two."])]).await;
    let (run, conv, body) = hanging(&h).await;
    queue(&h, conv, "after it").await;
    // Another browser of the trader sent it, and signed out.
    h.ctx()
        .agent
        .follow_ups()
        .sessions_ended(&[h.browser_session().to_string()]);
    stop(&h, &run);
    within("the stopped answer", rest(body)).await;
    settled(&h).await;
    assert_eq!(h.fake.sent().len(), 1);
    let left = waiting(&h, conv).await;
    assert_eq!(left[0]["waits_for_you"], true, "{}", left[0]);
    let (_, v) = press(&h, conv, &left[0]["id"], "steer", false).await;
    assert_eq!(v["started"], true, "{}", v);
    answered(&h, conv, 2).await;
}

/// The trader signed in in a second browser.
fn another_browser(h: &Harness) -> Caller {
    let other = h.ctx().sessions.create(h.ctx().now());
    h.ctx()
        .sessions
        .update(&other.id, |x| x.user = Some(USER.into()));
    Caller {
        user: USER.into(),
        session: other.id,
        app: None,
    }
}

/// A message whose browser was signed out while it was on its way is kept,
/// but it has no sender: neither this answer nor the next is asked it.
#[tokio::test]
async fn a_message_that_arrives_after_its_session_ended_only_waits() {
    let h = harness(vec![Reply::Hang, Reply::Text(vec!["Two."])]).await;
    let (run, conv, body) = hanging(&h).await;
    let caller = another_browser(&h);
    h.ctx().sessions.remove(&caller.session);
    for choice in ["queue", "steer", "restart"] {
        let message = json!({"message": choice, "follow_up": choice});
        let message = message.as_object().unwrap();
        let refused = follow_ups::add(h.ctx(), &caller, conv, message)
            .await
            .unwrap_err();
        assert_eq!(refused.status, 401, "{}", choice);
        assert_eq!(senders(&h), 0, "{}", choice);
    }
    stop(&h, &run);
    within("the stopped answer", rest(body)).await;
    settled(&h).await;
    assert_eq!(h.fake.sent().len(), 1, "no question was asked");
    assert_eq!(asked(&h, conv), ["first"]);
    let left = waiting(&h, conv).await;
    assert_eq!(left.len(), 3);
    assert!(left.iter().all(|m| m["waits_for_you"] == true), "{left:?}");
}

/// A message waits behind another browser's answer, and its own browser is
/// signed out: it has no sender from then on, not only once it is its turn.
#[tokio::test]
async fn a_waiting_message_loses_its_sender_with_its_session() {
    let h = harness(vec![Reply::Hang, Reply::Text(vec!["Two."])]).await;
    let (run, conv, body) = hanging(&h).await;
    let caller = another_browser(&h);
    let message = json!({"message": "second"});
    follow_ups::add(h.ctx(), &caller, conv, message.as_object().unwrap())
        .await
        .unwrap();
    assert_eq!(senders(&h), 1);
    h.ctx().sessions.remove(&caller.session);
    assert_eq!(senders(&h), 0);
    assert_eq!(waiting(&h, conv).await[0]["waits_for_you"], true);
    stop(&h, &run);
    within("the stopped answer", rest(body)).await;
    settled(&h).await;
    assert_eq!(h.fake.sent().len(), 1, "no question was asked");
}

/// Stop and send, pressed while the chat's next question is being started,
/// waits for that start: the question may be the very message it is for.
#[tokio::test]
async fn a_button_pressed_beside_a_start_waits_for_it() {
    let h = harness(vec![Reply::Hang, Reply::Text(vec!["Two."])]).await;
    let (run, conv, body) = hanging(&h).await;
    queue(&h, conv, "second").await;
    h.ctx()
        .agent
        .follow_ups()
        .sessions_ended(&[h.browser_session().to_string()]);
    stop(&h, &run);
    within("the stopped answer", rest(body)).await;
    settled(&h).await;
    let id = rows(&h, conv)[0].id;
    let waiting_list = h.ctx().agent.follow_ups();
    let starting = waiting_list.one_start(conv).await;
    let caller = Caller {
        user: USER.into(),
        session: h.browser_session().to_string(),
        app: None,
    };
    let (app, pressed) = (h.ctx().clone(), Map::new());
    let pressed =
        tokio::spawn(async move { follow_ups::restart(&app, &caller, conv, id, &pressed).await });
    settled(&h).await;
    assert!(!pressed.is_finished());
    assert_eq!(senders(&h), 0, "it takes nothing before the start is over");
    drop(starting);
    let v = within("the press", pressed).await.unwrap().unwrap();
    assert_eq!(v["started"], true, "{}", v);
    answered(&h, conv, 2).await;
}

/// The chat is free because the app quits: the next question is not begun.
#[tokio::test]
async fn nothing_waiting_is_asked_while_the_app_quits() {
    let h = harness(vec![Reply::Hang, Reply::Text(vec!["Two."])]).await;
    let (_, conv, body) = hanging(&h).await;
    queue(&h, conv, "second").await;
    h.ctx().shutdown.cancel();
    h.ctx().agent.runs().stop_all();
    within("the stopped answer", rest(body)).await;
    settled(&h).await;
    follow_ups::chat_is_free(h.ctx(), conv);
    settled(&h).await;
    assert_eq!(h.fake.sent().len(), 1);
    assert_eq!(asked(&h, conv), ["first"]);
    assert_eq!(rows(&h, conv).len(), 1, "it is there after the next start");
    // No session counts as signed in during a quit, so a start would be
    // refused as well; but that takes the message's sender away.
    assert_eq!(senders(&h), 1, "nothing of it was touched");
}

/// The browser is signed out after its message was taken for its own and
/// before the answer another browser started has it: it does not go in.
#[tokio::test]
async fn a_message_whose_session_ends_on_the_way_into_an_answer_does_not_go_in() {
    let (reply, go_on) = held("One", Reply::Text(vec!["."]));
    let h = harness(vec![reply, Reply::Text(vec!["Two."])]).await;
    let (conv, body) = asked_until_words(&h, json!({"message": "first"})).await;
    let caller = another_browser(&h);
    let message = json!({"message": "second", "follow_up": "steer"});
    let message = message.as_object().unwrap();
    let mut adding = Box::pin(follow_ups::add(h.ctx(), &caller, conv, message));
    within("the message to have its sender", async {
        while senders(&h) == 0 {
            let step = futures_util::poll!(adding.as_mut());
            assert!(step.is_pending(), "sent before its session ended");
            tokio::task::yield_now().await;
        }
    })
    .await;
    h.ctx().sessions.remove(&caller.session);
    let v = adding.await.unwrap();
    assert_eq!(
        (&v["action"], &v["started"]),
        (&json!("queue"), &json!(false))
    );
    go_on.notify_one();
    let f = within("the answer", rest(body)).await;
    assert!(words_of(&f, "steered").is_empty());
    settled(&h).await;
    assert_eq!(h.fake.sent().len(), 1, "no question was asked");
    let left = waiting(&h, conv).await;
    assert_eq!(left[0]["waits_for_you"], true, "{}", left[0]);
}

/// D-015: a browser that neither started nor follows an answer does not
/// stop it; its message goes first after it, under its own session.
#[tokio::test]
async fn another_browsers_stop_and_send_waits_for_the_answer() {
    let (reply, go_on) = held("One", Reply::Text(vec!["."]));
    let h = harness(vec![reply, Reply::Text(vec!["Two."])]).await;
    let (conv, body) = asked_until_words(&h, json!({"message": "first"})).await;
    let caller = another_browser(&h);
    let message = json!({"message": "second", "follow_up": "restart"});
    let v = follow_ups::add(h.ctx(), &caller, conv, message.as_object().unwrap())
        .await
        .unwrap();
    assert_eq!(v["held"], "restart");
    go_on.notify_one();
    let f = within("the answer", rest(body)).await;
    assert_eq!(f.last().unwrap()["reason"], "stop");
    answered(&h, conv, 2).await;
}

/// Each message meets the month's limit when it is asked, and the list says
/// why it was not.
#[tokio::test]
async fn a_message_at_the_monthly_limit_is_neither_sent_in_nor_asked() {
    let (reply, go_on) = held("One", Reply::Text(vec!["."]));
    let h = harness(vec![Reply::Text(vec!["Zero."]), reply]).await;
    h.chat(CHAT, json!({"message": "before"})).await;
    let (conv, body) = asked_until_words(&h, json!({"message": "first"})).await;
    let v = steer(&h, conv, "second").await;
    assert_eq!(v["action"], "steer");
    let spend = |dollars: &str| {
        let conn = h.ctx().sqlite.conn().unwrap();
        conn.execute("UPDATE ag_usage SET cost_usd = ?1", [dollars])
            .unwrap();
    };
    spend("50");
    settings::update(
        h.ctx(),
        json!({"monthly_spend_limit_usd": "10"})
            .as_object()
            .unwrap(),
    )
    .unwrap();
    go_on.notify_one();
    let f = within("the answer", rest(body)).await;
    assert!(words_of(&f, "steered").is_empty());
    assert_eq!(
        f.last().unwrap()["reason"],
        "stop",
        "its own answer is whole"
    );
    until("the reason", || rows(&h, conv)[0].reason.is_some()).await;
    settled(&h).await;
    assert_eq!(h.fake.sent().len(), 2, "no model was asked");
    let left = waiting(&h, conv).await;
    let reason = left[0]["reason"].as_str().unwrap();
    assert!(reason.contains("$10.00 monthly limit"), "{}", reason);
    assert_eq!(left[0]["waits_for_you"], true);
    // Below the limit again, the trader sends it.
    spend("0");
    let (_, v) = press(&h, conv, &left[0]["id"], "steer", false).await;
    assert_eq!(v["started"], true, "{}", v);
    answered(&h, conv, 2).await;
}

/// Pressed twice, or in two windows at once, it is asked once.
#[tokio::test]
async fn a_message_sent_from_two_places_at_once_is_asked_once() {
    let h = harness(vec![Reply::Hang]).await;
    let (run, conv, body) = hanging(&h).await;
    let id = queue(&h, conv, "second").await["data"]["id"].clone();
    let ended = [h.browser_session().to_string()];
    h.ctx().agent.follow_ups().sessions_ended(&ended);
    stop(&h, &run);
    within("the stopped answer", rest(body)).await;
    settled(&h).await;
    let (a, b, c) = tokio::join!(
        press(&h, conv, &id, "steer", false),
        press(&h, conv, &id, "steer", false),
        press(&h, conv, &id, "restart", false),
    );
    let started = [&a, &b, &c]
        .iter()
        .filter(|r| r.1["started"] == true)
        .count();
    assert_eq!(started, 1, "{} {} {}", a.1, b.1, c.1);
    answered(&h, conv, 2).await;
    settled(&h).await;
    assert_eq!(asked(&h, conv), ["first", "second"]);
    assert_eq!(h.fake.sent().len(), 2);
}

/// The web's `test_a_panel_message_steered_in_brings_the_chart_it_was_sent_beside`.
#[tokio::test]
async fn a_message_beside_a_chart_brings_that_chart_into_the_answer() {
    let (reply, go_on) = held("One", Reply::Text(vec!["."]));
    let h = harness(vec![reply, Reply::Text(vec!["Two."])]).await;
    let beside = |message: &str, symbol: &str| {
        json!({"message": message, "surface": "chart", "follow_up": "steer",
               "chart_context": {"symbol": symbol, "exchange": "NSE", "interval": "5m"}})
    };
    let (conv, body) = asked_until_words(&h, beside("And this?", "SBIN")).await;
    let v = follow_up(&h, conv, beside("And this one?", "INFY")).await;
    assert_eq!(v["action"], "steer");
    go_on.notify_one();
    let f = within("the answer", rest(body)).await;
    assert_eq!(words_of(&f, "steered"), ["And this one?"]);
    let (role, told) = told_last(&h, 1);
    assert_eq!(role, "user");
    assert_eq!(
        told,
        "And this one?\n\nRIGHT NOW\n\
         - The chart on the trading panel when this message was sent:\n\
         <tool_result tool=\"chart_context\">\n\
         exchange: NSE\ninterval: 5m\nsymbol: INFY\n\
         </tool_result>"
    );
    answered(&h, conv, 2).await;
    assert_eq!(asked(&h, conv), ["And this?", "And this one?"]);
}

/// A tool built before the message came takes its words as the trader's own.
#[tokio::test]
async fn the_words_sent_in_are_the_traders_for_the_web_tools() {
    let hear = |id| Reply::Calls(vec![(id, "heard", "{}".into())]);
    let (reply, go_on) = held("One", hear("c1"));
    let h = harness(vec![reply, hear("c2"), Reply::Text(vec!["Done."])]).await;
    h.ctx().agent.set_toolkits(super::web::HEARD);
    let (conv, body) = asked_until_words(&h, json!({"message": "reliance ratios"})).await;
    steer(&h, conv, "and infosys").await;
    go_on.notify_one();
    within("the answer", rest(body)).await;
    answered(&h, conv, 2).await;
    assert_eq!(super::web::heard_in(&h, 1)["message"], "reliance ratios");
    assert_eq!(
        super::web::heard_in(&h, 2)["message"],
        "reliance ratios\n\nand infosys"
    );
}

/// The web's `test_deleting_a_chat_deletes_its_waiting_questions`.
#[tokio::test]
async fn deleting_a_chat_deletes_what_waits_in_it_and_asks_nothing() {
    let h = harness(vec![Reply::Hang]).await;
    let (_, conv, body) = hanging(&h).await;
    steer(&h, conv, "into it").await;
    queue(&h, conv, "after it").await;
    let path = format!("/agent/api/conversations/{}", conv);
    assert_eq!(h.json("DELETE", &path, None).await.0, StatusCode::OK);
    within("the answer to end", rest(body)).await;
    settled(&h).await;
    assert_eq!((rows(&h, conv).len(), senders(&h)), (0, 0));
    assert_eq!(h.fake.sent().len(), 1);
    assert_eq!(messages_stored(&h), 0);
    let (s, _) = h
        .json("POST", &queue_of(conv), Some(json!({"message": "x"})))
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

/// The web's
/// `test_a_truncate_that_would_remove_a_report_is_refused_and_removes_nothing`.
#[tokio::test]
async fn a_question_above_a_report_is_not_asked_again() {
    let h = harness(vec![Reply::Text(vec!["Flat."])]).await;
    let (s, _, body) = h
        .chat("/agent/api/chat/stream", json!({"message": "and SBIN?"}))
        .await;
    assert!(s == StatusCode::OK && body.contains("Flat."), "{}", body);
    settled(&h).await;
    let (conv, asked): (i64, i64) = {
        let conn = h.ctx().sqlite.conn().unwrap();
        let first = "SELECT conversation_id, MIN(id) FROM ag_message";
        conn.query_row(first, [], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
    };
    let report = json!([{"type": "report", "routine": "Gap scan"}]);
    {
        let (conn, now) = (h.ctx().sqlite.conn().unwrap(), h.ctx().now());
        store::add_message(&conn, conv, "assistant", "None.", None, Some(&report), now).unwrap();
    }
    let path = format!("/agent/api/conversations/{}/messages/{}", conv, asked);
    let (s, v) = h.json("DELETE", &path, None).await;
    assert_eq!(s, StatusCode::CONFLICT, "{}", v);
    let said = v["message"].as_str().unwrap();
    assert!(said.contains("reports are never removed"), "{}", said);
    assert_eq!(messages_stored(&h), 3);
}

/// The list is checked as a question is, and holds ten.
#[tokio::test]
async fn a_message_is_checked_before_it_waits_and_ten_wait_at_most() {
    let h = harness(vec![Reply::Hang]).await;
    let (_, conv, _body) = hanging(&h).await;
    for (body, message) in [
        (json!({"message": " "}), "A message is required"),
        (
            json!({"message": "x", "follow_up": "later"}),
            "follow_up must be one of: steer, queue, restart",
        ),
    ] {
        let (s, v) = h.json("POST", &queue_of(conv), Some(body)).await;
        assert_eq!(
            (s, &v["message"]),
            (StatusCode::BAD_REQUEST, &json!(message))
        );
    }
    assert!(waiting(&h, conv).await.is_empty());
    for i in 0..10 {
        queue(&h, conv, &format!("m{}", i)).await;
    }
    for path in [queue_of(conv), CHAT.to_string()] {
        let one_more = json!({"message": "one more", "conversation_id": conv});
        let (s, v) = h.json("POST", &path, Some(one_more)).await;
        assert_eq!(
            (s, &v["message"]),
            (StatusCode::CONFLICT, &json!(QUEUE_FULL))
        );
    }
    let listed = waiting(&h, conv).await;
    let gone = format!("{}/{}", queue_of(conv), listed[4]["id"]);
    let (s, v) = h.json("DELETE", &gone, None).await;
    assert_eq!(
        (s, v["data"].as_array().unwrap().len()),
        (StatusCode::OK, 9)
    );
    assert_eq!(senders(&h), 9);
    let (s, _) = h.json("GET", &queue_of(999), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

/// Resource hygiene: what each answer's end looks for leaves no task, no
/// slot, no sender and no row behind.
#[tokio::test]
async fn many_waiting_questions_leave_nothing_behind() {
    let h = harness(vec![]).await;
    let _ = crate::server::app(h.ctx().clone());
    let tasks_before = h.ctx().task_count();
    for i in 0..25 {
        let (reply, go_on) = held("One", Reply::Text(vec!["."]));
        h.fake.push(reply);
        h.fake.push(Reply::Text(vec!["Two."]));
        let (conv, body) = asked_until_words(&h, json!({"message": "first"})).await;
        match i % 2 {
            0 => steer(&h, conv, "second").await,
            _ => queue(&h, conv, "second").await,
        };
        go_on.notify_one();
        within("the answer", rest(body)).await;
        answered(&h, conv, 2).await;
        assert!(rows(&h, conv).is_empty());
    }
    idle(&h).await;
    until("the tasks to end", || {
        h.ctx().spawn(async {});
        h.ctx().task_count() <= tasks_before + 1
    })
    .await;
    assert_eq!((senders(&h), h.ctx().agent.slots().open()), (0, 0));
}
