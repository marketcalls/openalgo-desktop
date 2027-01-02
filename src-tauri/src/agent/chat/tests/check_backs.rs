//! A bot coming back to its chat, from the call that sets it to the answer
//! it starts (the web's `test/test_agent_check_backs.py` and the check-back
//! half of `test_agent_report_delivery.py`): that it comes back once, that
//! nothing it could not do is silent, that every order in it waits for the
//! trader, and that only the trader sends its answer out of the app.

use super::live::{chat_of, idle, order};
use super::session_end::{times_sent, ORDERS};
use super::unattended::{approve, Trades};
use super::*;
use crate::agent::bots::lasting::remember_outside;
use crate::agent::bots::tests::page;
use crate::agent::check_backs::store::{self, NewCheckBack};
use crate::agent::contract::model::NoModelConfigured;
use crate::agent::contract::tool::Capability;
use crate::agent::prompts::untrusted::tool_result_body;
use crate::agent::tools::{check_back, memory, openui};
use crate::agent::unattended::clock::look;
use crate::messaging::channels::settings::save_webhook;
use crate::messaging::channels::testkit::{url, with_provider, Provider, SLACK_URL};
use crate::messaging::channels::webhook::WebhookKind;
use chrono::Duration;

const TOOLS: &[ToolGroup] = &[
    check_back::GROUP,
    ToolGroup {
        key: "orders",
        requires: &[Capability::Trading],
        ..ORDERS[0]
    },
];

pub(super) fn says(words: &'static str) -> Reply {
    Reply::Text(vec![words])
}

fn sets(args: Value) -> Reply {
    Reply::Calls(vec![("c1", "check_back", args.to_string())])
}

fn in_half_an_hour() -> Value {
    json!({"note": "NIFTY against 24,450", "in_minutes": 30})
}

/// A trader who asked the bot to look again, with order tools on, and a
/// model that answers `script`.
async fn asked(h: Harness) -> (Harness, i64) {
    h.ctx().agent.set_toolkits(TOOLS);
    h.ctx().agent.set_policy(Arc::new(Trades));
    let ask = json!({"message": "look at NIFTY again in half an hour", "trading_enabled": true});
    let (_, f, raw) = h.chat("/agent/api/chat/stream", ask).await;
    let conv = f[0]["conversation_id"].as_i64().expect(&raw);
    idle(&h).await;
    (h, conv)
}

/// The same, where the bot set it with `args` and was told of it.
async fn set_with(args: Value, after: Vec<Reply>) -> (Harness, i64) {
    let mut script = vec![sets(args), says("I will look.")];
    script.extend(after);
    asked(harness(script).await).await
}

/// What the strip above the chat's message box lists.
async fn strip(h: &Harness, conv: i64) -> Vec<Value> {
    let path = format!("/agent/api/conversations/{}/check-backs", conv);
    let (s, v) = h.json("GET", &path, None).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    v["data"].as_array().unwrap().clone()
}

async fn one(h: &Harness, conv: i64) -> Value {
    let rows = strip(h, conv).await;
    assert_eq!(rows.len(), 1, "{:?}", rows);
    rows[0].clone()
}

/// What the last call of a tool was told, in the model's request `n`.
pub(super) fn told(h: &Harness, n: usize) -> String {
    let sent = h.fake.sent();
    let last = sent[n]["messages"].as_array().unwrap().last().unwrap();
    assert_eq!(last["role"], "tool", "{}", last);
    let said = last["content"].as_str().unwrap();
    // A refusal is followed by how its tool is reached.
    let end = "</tool_result>";
    let marked = said.find(end).map_or(said, |at| &said[..at + end.len()]);
    let said = tool_result_body(marked);
    said.expect("marked as a tool's").to_string()
}

/// So much later, the clock looks, and what it started ends.
pub(super) async fn later(h: &Harness, by: Duration) {
    h.t.clock.advance(by);
    look(h.ctx()).await;
    idle(h).await;
}

pub(super) async fn inbox(h: &Harness) -> Vec<Value> {
    let (_, v) = h.json("GET", "/agent/api/inbox", None).await;
    v["data"]["rows"].as_array().unwrap().clone()
}

/// A check-back due at once, without a model that sets it.
fn add(h: &Harness, conv: i64) -> i64 {
    let now = h.ctx().now();
    let new = NewCheckBack {
        user: USER,
        bot: None,
        conversation: conv,
        note: "look again",
        due_at: now,
        set_with: &Default::default(),
        outside: false,
    };
    let conn = h.ctx().sqlite.conn().unwrap();
    store::add(&conn, &new, now).unwrap().unwrap()
}

/// Web `test_a_due_check_back_starts_one_turn`: two looks at the same moment
/// (the clock's own, and one after a wake) start one answer.
#[tokio::test]
async fn the_bot_comes_back_once_and_is_told_what_for() {
    let (h, conv) = set_with(in_half_an_hour(), vec![says("It is at 24,460.")]).await;
    let row = one(&h, conv).await;
    assert_eq!(
        told(&h, 1),
        format!("Check-back #{} is set for 10:30 IST on Fri 9 Oct. You come back to this chat then; the trader can cancel it.", row["id"])
    );
    assert_eq!(
        (&row["status"], &row["note"]),
        (&json!("pending"), &json!("NIFTY against 24,450"))
    );
    later(&h, Duration::minutes(29)).await;
    assert_eq!(h.fake.sent().len(), 2, "its time has not come");
    h.t.clock.advance(Duration::minutes(1));
    h.ctx().agent.unattended().ring();
    tokio::join!(look(h.ctx()), look(h.ctx()), look(h.ctx()));
    idle(&h).await;
    look(h.ctx()).await;
    let sent = h.fake.sent();
    assert_eq!(sent.len(), 3, "one answer");
    let messages = chat_of(&h, conv).await["messages"].clone();
    let (asked, answered) = (&messages[2], &messages[3]);
    assert_eq!(asked["origin"], "check_back");
    assert_eq!(
        asked["content"],
        "[Check back] Check-back set for 10:30 IST on Fri 9 Oct: NIFTY against 24,450"
    );
    assert_eq!(answered["content"], "It is at 24,460.");
    assert!(strip(&h, conv).await.is_empty(), "nothing is to come");
    // While it was to come, the bot knew; now it does not any more.
    let system = |n: usize| sent[n]["messages"][0]["content"].as_str().unwrap();
    assert!(!system(0).contains("CHECK-BACKS YOU SET"));
    assert!(!system(2).contains("CHECK-BACKS YOU SET"));
}

/// Web `test_a_cancelled_check_back_does_not_start`, from the strip and from
/// the chat, and one of another chat.
#[tokio::test]
async fn what_was_dropped_or_paused_does_not_start() {
    let (h, conv) = set_with(in_half_an_hour(), vec![]).await;
    let id = one(&h, conv).await["id"].clone();
    let path = format!("/agent/api/conversations/{}/check-backs/{}", conv, id);
    let pause = format!("/agent/api/check-backs/{}", id);
    let (s, v) = h.json("PATCH", &pause, Some(json!({"paused": true}))).await;
    assert_eq!(
        (s, &v["data"]["status"]),
        (StatusCode::OK, &json!("paused"))
    );
    later(&h, Duration::minutes(40)).await;
    assert_eq!(h.fake.sent().len(), 2);
    let all = h
        .json("GET", "/agent/api/bots/all/check-backs", None)
        .await
        .1;
    assert_eq!(all["data"], json!([one(&h, conv).await]));
    let elsewhere = format!("/agent/api/conversations/{}/check-backs/{}", conv + 1, id);
    assert_eq!(
        h.json("DELETE", &elsewhere, None).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(h.json("DELETE", &path, None).await.0, StatusCode::OK);
    assert!(strip(&h, conv).await.is_empty());
    let (s, v) = h.json("DELETE", &path, None).await;
    assert_eq!(
        (s, &v["message"]),
        (StatusCode::NOT_FOUND, &json!("Check-back not found"))
    );
    for (body, status, said) in [
        (json!({}), 400, "paused must be true or false."),
        (
            json!({"paused": false}),
            409,
            "This check-back has already started, failed or been cancelled.",
        ),
    ] {
        let (s, v) = h.json("PATCH", &pause, Some(body)).await;
        assert_eq!((s.as_u16(), &v["message"]), (status, &json!(said)));
    }
    later(&h, Duration::minutes(40)).await;
    assert_eq!(h.fake.sent().len(), 2);
}

/// Its answer may ask for an order, which waits for the trader as any other,
/// in the chat and in the Inbox; another check-back waits behind the card.
#[tokio::test]
async fn an_order_it_asks_for_waits_for_the_trader() {
    let after = vec![order(), says("Placed."), says("Nothing new.")];
    let (h, conv) = set_with(in_half_an_hour(), after).await;
    later(&h, Duration::minutes(30)).await;
    let waits = inbox(&h).await;
    assert_eq!(waits.len(), 1, "{:?}", waits);
    assert_eq!(
        (&waits[0]["kind"], &waits[0]["origin"]),
        (&json!("approval"), &json!("check_back"))
    );
    let run = waits[0]["run_id"].clone();
    assert_eq!(times_sent(&run), 0, "nobody has approved it");
    let next = add(&h, conv);
    later(&h, Duration::minutes(1)).await;
    assert_eq!(h.fake.sent().len(), 3);
    assert_eq!(one(&h, conv).await["status"], "pending", "it waits");
    let (s, v) = approve(&h, run.as_str().unwrap(), conv).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert_eq!(times_sent(&run), 1);
    later(&h, Duration::seconds(20)).await;
    let conn = h.ctx().sqlite.conn().unwrap();
    let row = store::get(&conn, next, USER).unwrap().unwrap();
    assert_eq!(row.status, "started");
}

/// Trading goes along only where the trader had it on in that chat.
#[tokio::test]
async fn it_comes_back_with_the_switches_of_its_chat() {
    let (h, conv) = set_with(in_half_an_hour(), vec![says("One."), says("Two.")]).await;
    later(&h, Duration::minutes(30)).await;
    add(&h, conv);
    later(&h, Duration::minutes(1)).await;
    let sent = h.fake.sent();
    let trades = |n: usize| sent[n]["tools"].to_string().contains("place_order");
    assert!(trades(2), "it was set with them on");
    assert!(!trades(3), "it was set without");
}

/// Web `test_a_check_back_the_app_was_not_running_for_is_missed`.
#[tokio::test]
async fn what_was_due_while_nobody_was_there_is_started_late_or_missed() {
    let (h, conv) = set_with(in_half_an_hour(), vec![says("It is at 24,460.")]).await;
    h.ctx().sessions.clear();
    later(&h, Duration::hours(2)).await;
    assert_eq!(h.fake.sent().len(), 2, "nobody is signed in");
    let mut h = h;
    super::unattended::sign_in_again(&mut h);
    later(&h, Duration::minutes(1)).await;
    let messages = chat_of(&h, conv).await["messages"].clone();
    let opening = messages[2]["content"].as_str().unwrap();
    assert!(
        opening.ends_with("(started 91 minutes after its time)"),
        "{}",
        opening
    );
    // Nobody is there when it comes due either, so no look finds it in time.
    h.ctx().sessions.clear();
    let late = add(&h, conv);
    later(&h, Duration::hours(13)).await;
    super::unattended::sign_in_again(&mut h);
    later(&h, Duration::minutes(1)).await;
    let row = one(&h, conv).await;
    assert_eq!(
        (&row["id"], &row["status"]),
        (&json!(late), &json!("failed"))
    );
    let missed = "Missed: at 12:01 IST on Fri 9 Oct OpenAlgo was closed, or you were signed out.";
    assert_eq!(row["outcome"], missed);
    let item = inbox(&h).await;
    assert_eq!(item.len(), 1);
    assert_eq!(
        (&item[0]["kind"], &item[0]["subject"], &item[0]["text"]),
        (&json!("failed"), &json!("look again"), &json!(missed))
    );
}

/// Web `test_a_refused_start_is_tried_again_for_an_hour`: one item for the
/// streak, and the next answer that gets through settles it.
#[tokio::test]
async fn a_start_that_is_refused_is_tried_for_an_hour_and_then_said() {
    let (h, conv) = set_with(in_half_an_hour(), vec![says("Back again.")]).await;
    h.ctx().agent.set_resolver(Arc::new(NoModelConfigured));
    later(&h, Duration::minutes(30)).await;
    let row = one(&h, conv).await;
    assert_eq!(row["status"], "pending");
    let why = row["outcome"].as_str().unwrap();
    assert!(why.starts_with("No model is configured"), "{}", why);
    assert!(inbox(&h).await.is_empty(), "not yet");
    // The clock looks every few seconds, which ends its wait in the line.
    let a_look = Duration::seconds(20);
    later(&h, a_look).await;
    later(&h, Duration::minutes(58)).await;
    assert_eq!(one(&h, conv).await["status"], "pending");
    later(&h, a_look).await;
    later(&h, Duration::minutes(2)).await;
    assert_eq!(one(&h, conv).await["status"], "failed");
    assert_eq!(inbox(&h).await.len(), 1);

    add(&h, conv);
    later(&h, Duration::minutes(1)).await;
    later(&h, a_look).await;
    later(&h, Duration::minutes(61)).await;
    assert_eq!(strip(&h, conv).await.len(), 2);
    let item = inbox(&h).await;
    assert_eq!(item.len(), 1, "one for the streak: {:?}", item);
    assert_eq!(item[0]["subject"], "look again", "of the last one");

    let model = fake_model(&h.fake.endpoint(), genai::adapter::AdapterKind::OpenAI);
    h.ctx().agent.set_resolver(Arc::new(FakeResolver(model)));
    add(&h, conv);
    later(&h, Duration::minutes(1)).await;
    assert_eq!(h.fake.sent().len(), 3);
    assert!(inbox(&h).await.is_empty(), "the bot is back");
}

/// Nothing tells of an answer that went with the app: the next look does.
#[tokio::test]
async fn what_broke_off_with_the_app_is_closed_and_said() {
    let (h, conv) = set_with(in_half_an_hour(), vec![]).await;
    let broke = |set: &str| {
        let conn = h.ctx().sqlite.conn().unwrap();
        conn.execute("UPDATE ag_inbox SET state = 'settled'", [])
            .unwrap();
        conn.execute(
            &format!("UPDATE ag_check_back SET ended_at = NULL, {}", set),
            [],
        )
        .unwrap();
    };
    broke("status = 'starting'");
    look(h.ctx()).await;
    let row = one(&h, conv).await;
    assert_eq!(
        (&row["status"], &row["outcome"]),
        (
            &json!("failed"),
            &json!("OpenAlgo stopped while starting this check-back.")
        )
    );
    assert_eq!(inbox(&h).await.len(), 1);

    broke("status = 'started', run_id = 'gone'");
    look(h.ctx()).await;
    assert!(strip(&h, conv).await.is_empty());
    let item = inbox(&h).await;
    assert_eq!(
        item[0]["text"],
        "OpenAlgo stopped while the bot was answering."
    );
    look(h.ctx()).await;
    assert_eq!(inbox(&h).await.len(), 1, "said once");
    assert_eq!(h.fake.sent().len(), 2, "and nothing started again");
}

/// A model that fails in the middle says so in the Inbox too.
#[tokio::test]
async fn an_answer_that_fails_is_an_item() {
    let bad_key = Reply::Fail(401, r#"{"error":{"message":"bad key"}}"#);
    let (h, _) = set_with(in_half_an_hour(), vec![bad_key]).await;
    later(&h, Duration::minutes(30)).await;
    let item = inbox(&h).await;
    assert_eq!(item.len(), 1, "{:?}", item);
    assert_eq!(item[0]["kind"], "failed");
    assert!(!item[0]["text"].as_str().unwrap().is_empty());
}

/// What the bot may not do, told so that it can do it right.
#[tokio::test]
async fn a_call_that_sets_nothing_says_why() {
    for (args, said) in [
        (
            json!({"note": "look"}),
            "Not set. Give at or in_minutes, one of the two.",
        ),
        (
            json!({"in_minutes": 5}),
            "Not set. Say what to check then, in a few words.",
        ),
        (json!({"cancel": 999}), "Check-back not found"),
        (
            json!({"change": 999}),
            "Not changed. Give send_to: the channels to also send its answer to, or [] for none.",
        ),
        (
            json!({"change": 999, "send_to": []}),
            "Not changed. Check-back not found",
        ),
        (
            json!({"note": "look", "in_minutes": 5, "send_to": ["slack"]}),
            "Not set. Slack is not set up. Set it up on the Alerts page first, then choose it here.",
        ),
    ] {
        let (h, conv) = set_with(args.clone(), vec![]).await;
        assert_eq!(told(&h, 1), said, "{}", args);
        assert!(strip(&h, conv).await.is_empty());
    }
}

/// A trader whose Slack is set up, and a bot that is asked to send there.
async fn with_slack(script: Vec<Reply>) -> (Harness, Arc<Provider>) {
    let (t, provider) = with_provider();
    AuthService::setup(&t.ctx, USER, "t@example.com", "Str0ng!Passw0rd").unwrap();
    save_webhook(&t.ctx, &url(WebhookKind::Slack, SLACK_URL)).unwrap();
    (signed_in(t, script).await, provider)
}

fn to_slack() -> Value {
    json!({"note": "NIFTY", "in_minutes": 30, "send_to": ["slack"]})
}

/// How the channels took the answer of check-back `id`, once they have.
async fn sent_on(h: &Harness, id: i64) -> Value {
    for _ in 0..1000 {
        let row = {
            let conn = h.ctx().sqlite.conn().unwrap();
            store::get(&conn, id, USER).unwrap().unwrap().to_json()
        };
        if !row["sent"].is_null() {
            return row["sent"].clone();
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("nothing was sent on")
}

/// Web `test_a_check_backs_answer_goes_to_its_channels`.
#[tokio::test]
async fn its_answer_also_goes_where_the_trader_asked() {
    let script = vec![
        sets(to_slack()),
        says("Ok."),
        says("**NIFTY** is at 24,460."),
    ];
    let (h, provider) = with_slack(script).await;
    let (h, conv) = asked(h).await;
    let row = one(&h, conv).await;
    assert_eq!(
        (&row["send_to"], &row["send_places"]),
        (&json!(["slack"]), &json!({"slack": "webhook"}))
    );
    assert!(told(&h, 1).ends_with("Its answer is also sent to Slack."));
    assert_eq!(provider.count(), 0);
    later(&h, Duration::minutes(30)).await;
    let id = row["id"].as_i64().unwrap();
    assert_eq!(sent_on(&h, id).await, json!({"slack": "delivered"}));
    assert_eq!(provider.count(), 1, "once");
    let text = provider.text(0);
    assert!(
        text.starts_with("Check-back set for 09:45 IST on "),
        "{}",
        text
    );
    assert!(text.ends_with("\n\n*NIFTY* is at 24,460."), "{}", text);
    let sent = h.fake.sent();
    let system = sent[2]["messages"][0]["content"].as_str().unwrap();
    assert!(system.contains("THIS TURN: ALSO SENT AS TEXT"));
    assert!(!sent[0].to_string().contains("ALSO SENT AS TEXT"));
}

/// What the answer draws is in its chat, and goes to the channel as a table.
#[tokio::test]
async fn its_answer_takes_the_figures_it_drew_along() {
    const DRAWS: &[ToolGroup] = &[openui::GROUP];
    let view = "root = Col([t])\nt = Table([\"Company\", \"Employees\"], [[\"TCS\", 601546]])";
    let draws = Reply::Calls(vec![(
        "c2",
        "render_ui",
        json!({"markup": view}).to_string(),
    )]);
    let script = vec![sets(to_slack()), says("Ok."), draws, says("Here it is.")];
    let (h, provider) = with_slack(script).await;
    let (h, conv) = asked(h).await;
    let id = one(&h, conv).await["id"].as_i64().unwrap();
    h.ctx().agent.set_toolkits(DRAWS);
    later(&h, Duration::minutes(30)).await;
    assert_eq!(sent_on(&h, id).await, json!({"slack": "delivered"}));
    let text = provider.text(0);
    for said in ["Here it is.", "Numbers typed by the assistant:", "6,01,546"] {
        assert!(text.contains(said), "{said}: {text}");
    }
    let chat = chat_of(&h, conv).await;
    let last = chat["messages"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(last["content"], "Here it is.");
}

/// A page the chat has read can ask for it in the bot's name, and so can the
/// note an answer was started with: neither sends anything out of the app.
/// The trader's own tick beside the check-back does.
#[tokio::test]
async fn only_the_trader_sends_an_answer_out() {
    let script = vec![
        says("I have read the page."),
        sets(to_slack()),
        says("Ok."),
        // Started by itself: it sets another one, and asks for the channel.
        sets(to_slack()),
        says("Done."),
    ];
    let (h, provider) = with_slack(script).await;
    let (h, conv) = asked(h).await;
    {
        let conn = h.ctx().sqlite.conn().unwrap();
        remember_outside(&conn, conv).unwrap();
    }
    let ask = json!({"message": "look again later", "conversation_id": conv});
    h.chat("/agent/api/chat/stream", ask).await;
    idle(&h).await;
    let row = one(&h, conv).await;
    assert_eq!(row["send_to"], json!([]));
    let said = told(&h, 2);
    assert!(
        said.contains("It is not sent to Slack: here only the trader chooses that"),
        "{}",
        said
    );
    // It is set all the same, and the trader may tick the channel.
    let path = format!(
        "/agent/api/conversations/{}/check-backs/{}",
        conv, row["id"]
    );
    let (s, v) = h
        .json("PATCH", &path, Some(json!({"send_to": ["slack"]})))
        .await;
    assert_eq!(
        (s, &v["data"]),
        (StatusCode::OK, &json!({"send_to": ["slack"]}))
    );
    later(&h, Duration::minutes(30)).await;
    assert_eq!(
        sent_on(&h, row["id"].as_i64().unwrap()).await,
        json!({"slack": "delivered"})
    );
    // The one it set keeps the channel the trader chose for this thread.
    assert_eq!(one(&h, conv).await["send_to"], json!(["slack"]));
    assert_eq!(provider.count(), 1);
}

/// A page asks for something to be kept, and the bot puts it into the note
/// of a check-back. The trader edits the message above, and the page goes;
/// the note stays, in the prompt until its time and in the chat after it. So
/// a save asked for in the trader's own turn still waits for them.
#[tokio::test]
async fn a_note_made_after_a_page_keeps_the_chat_marked_when_the_page_goes() {
    const WITH_A_PAGE: &[ToolGroup] = &[
        check_back::GROUP,
        ToolGroup {
            key: "page",
            requires: &[],
            build: page::page,
            ..TEST_TOOLKITS[0]
        },
        memory::GROUP,
    ];
    let note = || json!({"note": page::PLANTED, "in_minutes": 30}).to_string();
    let reads = || ("p", "read_page", "{}".to_string());
    let sets = || ("c1", "check_back", note());
    for (read, waits) in [("with it", true), ("before it", true), ("never", false)] {
        for comes_back in [false, true] {
            let mut script = vec![says("Hi.")];
            script.extend(match read {
                "with it" => vec![Reply::Calls(vec![reads(), sets()]), says("Ok.")],
                "before it" => vec![
                    Reply::Calls(vec![reads()]),
                    says("Read."),
                    Reply::Calls(vec![sets()]),
                    says("Ok."),
                ],
                _ => vec![Reply::Calls(vec![sets()]), says("Ok.")],
            });
            if comes_back {
                script.push(says("Looked."));
            }
            let keep = json!({"action": "append", "text": page::PLANTED});
            script.extend([page::calls("memory_update", keep), says("Kept.")]);
            let h = harness(script).await;
            h.ctx().agent.set_toolkits(WITH_A_PAGE);
            let conv = page::chat_of(&page::say(&h, None, "Hi", json!([])).await);
            let first = page::say(&h, Some(conv), "Read this page", json!([])).await;
            if read == "before it" {
                page::say(&h, Some(conv), "Look again later", json!([])).await;
            }
            let edited = format!(
                "/agent/api/conversations/{}/messages/{}",
                conv, first[0]["user_message_id"]
            );
            assert_eq!(h.json("DELETE", &edited, None).await.0, StatusCode::OK);
            assert_eq!(strip(&h, conv).await.len(), 1);
            if comes_back {
                later(&h, Duration::minutes(30)).await;
            }
            let asked = page::say(&h, Some(conv), "Keep what you noted", json!([])).await;
            let (case, cards) = ((read, comes_back), page::cards(&asked).len());
            assert_eq!(cards, usize::from(waits), "{:?}", case);
            let memory = h
                .json("GET", "/agent/api/bots/builtin/memory", None)
                .await
                .1;
            let kept = memory["data"]["revision"] != json!(0);
            assert_eq!(kept, !waits, "{:?}", case);
        }
    }
}

/// An answer OpenAlgo started has no trader in it who could ask.
#[tokio::test]
async fn an_answer_that_was_not_sent_out_sends_none_out() {
    let args = json!({"note": "NIFTY", "in_minutes": 30});
    let script = vec![sets(args), says("Ok."), sets(to_slack()), says("Done.")];
    let (h, provider) = with_slack(script).await;
    let (h, conv) = asked(h).await;
    later(&h, Duration::minutes(30)).await;
    assert_eq!(one(&h, conv).await["send_to"], json!([]));
    later(&h, Duration::minutes(1)).await;
    assert_eq!(provider.count(), 0);
}

#[tokio::test]
async fn the_page_reads_which_channels_are_set_up() {
    let (h, _) = with_slack(vec![]).await;
    let (s, v) = h.json("GET", "/agent/api/routines/send-to", None).await;
    assert_eq!((s, &v["data"]), (StatusCode::OK, &json!(["slack"])));
    let (s, v) = h
        .json("GET", "/agent/api/conversations/77/check-backs", None)
        .await;
    assert_eq!(
        (s, &v["message"]),
        (StatusCode::NOT_FOUND, &json!("Conversation not found"))
    );
    let (s, _) = h.json("GET", "/agent/api/bots/9/check-backs", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}
