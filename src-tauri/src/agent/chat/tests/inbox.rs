//! What waits on the trader, through the routes (the web's
//! `test/test_agent_inbox.py`): what opens an item, every way it is
//! answered, that an order is given once whoever gives it, and that an item
//! settles with what it was about.

use super::live::{chat_of, idle, order};
use super::questions::{asks, TOOLS as ASKS};
use super::session_end::{times_sent, ORDERS};
use super::unattended::{a_chat, approve, opening, run, sign_in_again, Trades};
use super::*;
use crate::agent::chat::approval::ALREADY_ANSWERED;
use crate::agent::contract::model::NoModelConfigured;
use crate::agent::conversations::store;
use crate::agent::inbox::store::{Kind, NewItem};
use crate::agent::inbox::{self, RAN_OUT, WROTE_PAST};
use crate::agent::unattended::ties::Broken;
use crate::events::bus::Lane;
use crate::events::{Event, NeedsYou, Subscriber, Topic};
use parking_lot::Mutex;

const INBOX: &str = "/agent/api/inbox";

async fn inbox(h: &Harness) -> Vec<Value> {
    let (s, v) = h.json("GET", INBOX, None).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    let rows = v["data"]["rows"].as_array().unwrap().clone();
    assert_eq!(v["data"]["count"], rows.len(), "{}", v);
    rows
}

/// The one item that waits.
async fn item(h: &Harness) -> Value {
    let rows = inbox(h).await;
    assert_eq!(rows.len(), 1, "{:?}", rows);
    rows[0].clone()
}

async fn answer(h: &Harness, id: &Value, body: Value) -> (StatusCode, Value) {
    let path = format!("{}/{}/answer", INBOX, id);
    let answered = h.json("POST", &path, Some(body)).await;
    idle(h).await;
    answered
}

async fn dismiss(h: &Harness, id: &Value) -> (StatusCode, Value) {
    h.json("DELETE", &format!("{}/{}", INBOX, id), None).await
}

fn yes() -> Value {
    json!({"decision": "approve"})
}

/// How an item was settled: by whom, and what it says.
fn settled(h: &Harness, id: &Value) -> (String, String) {
    let conn = h.ctx().sqlite.conn().unwrap();
    let how = "SELECT settled_by, outcome FROM ag_inbox WHERE id = ?1 AND state = 'settled'";
    conn.query_row(how, [id.as_i64().unwrap()], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
}

/// A trader who asked for an order that waits, and is then told `after`.
async fn with_an_order(after: Vec<Reply>) -> (Harness, i64, Value) {
    let mut script = vec![order()];
    script.extend(after);
    let h = harness(script).await;
    h.ctx().agent.set_toolkits(ORDERS);
    h.ctx().agent.set_policy(Arc::new(Trades));
    let (confirm, conv) = paused(&h).await;
    idle(&h).await;
    (h, conv, confirm["run_id"].clone())
}

/// Web `test_a_pause_opens_an_approval_with_its_card` and
/// `test_an_approval_from_the_inbox_resumes_the_run`.
#[tokio::test]
async fn an_order_waits_in_the_inbox_and_a_yes_there_places_it() {
    let (h, conv, run_id) = with_an_order(vec![Reply::Text(vec!["Placed."])]).await;
    let waits = item(&h).await;
    assert_eq!(waits["kind"], "approval");
    assert_eq!(
        (&waits["origin"], &waits["state"]),
        (&json!("chat"), &json!("open"))
    );
    assert_eq!(waits["subject"], "buy 1 SBIN");
    assert_eq!(waits["text"], "Trade 1 SBIN at market.");
    assert_eq!(
        (&waits["run_id"], &waits["conversation_id"]),
        (&run_id, &json!(conv))
    );
    assert_eq!(waits["surface"], "chat");
    let card = &waits["card"];
    assert_eq!(
        (&card["source"], &card["trading"]),
        (&json!("api"), &json!(true))
    );
    assert_eq!(card["paper"], false, "live");
    let call = &card["requirements"][0];
    assert_eq!(
        (&call["kind"], &call["tool_call_id"]),
        (&json!("order"), &json!("c9"))
    );
    assert_eq!(call["summary"], "Trade 1 SBIN at market.");
    // The chat shows the same one.
    assert_eq!(chat_of(&h, conv).await["open_requests"], json!([waits]));

    let note = json!({"decision": "approve", "note": "at once"});
    let (s, v) = answer(&h, &waits["id"], note).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert_eq!(
        v["data"],
        json!({"settled": true, "conversation_id": conv, "started": true})
    );
    assert_eq!(times_sent(&run_id), 1);
    assert!(h.fake.sent()[1].to_string().contains("at once"), "the note");
    assert_eq!(
        settled(&h, &waits["id"]),
        ("trader".into(), "Approved.".into())
    );
    assert!(inbox(&h).await.is_empty());
    let chat = chat_of(&h, conv).await;
    assert_eq!(chat["open_requests"], json!([]));
    assert_eq!(
        chat["messages"].as_array().unwrap().last().unwrap()["content"],
        "Placed."
    );

    // Whoever comes second is told how it ended.
    let (s, v) = answer(&h, &waits["id"], yes()).await;
    assert_eq!(
        (s, &v["message"]),
        (StatusCode::CONFLICT, &json!("Approved."))
    );
    let (s, v) = approve(&h, run_id.as_str().unwrap(), conv).await;
    assert_eq!(
        (s, &v["message"]),
        (StatusCode::CONFLICT, &json!(ALREADY_ANSWERED))
    );
    assert_eq!(v["outcome"], "Approved.");
    assert_eq!(times_sent(&run_id), 1);
}

/// Web `test_two_answers_at_once_settle_it_once`: a double click, and the
/// chat's card in the same moment.
#[tokio::test]
async fn many_answers_at_once_give_one_order() {
    let (h, conv, run_id) = with_an_order(vec![Reply::Text(vec!["Placed."])]).await;
    let id = item(&h).await["id"].clone();
    let run_name = run_id.as_str().unwrap();
    let (one, two, chat, no) = tokio::join!(
        answer(&h, &id, yes()),
        answer(&h, &id, yes()),
        approve(&h, run_name, conv),
        answer(&h, &id, json!({"decision": "reject"})),
    );
    let all = [one, two, chat, no];
    let taken = all.iter().filter(|(s, _)| *s == StatusCode::OK).count();
    assert_eq!(taken, 1, "{:?}", all);
    for (s, v) in all.iter().filter(|(s, _)| *s != StatusCode::OK) {
        assert_eq!(*s, StatusCode::CONFLICT, "{}", v);
    }
    assert!(times_sent(&run_id) <= 1);
    assert_eq!(h.fake.sent().len(), 2, "the run went on once");
}

#[tokio::test]
async fn a_rejection_places_nothing_and_its_note_reaches_the_bot() {
    let (h, _, run_id) = with_an_order(vec![Reply::Text(vec!["Left it."])]).await;
    let id = item(&h).await["id"].clone();
    let no = json!({"decision": "reject", "note": "too close to the close"});
    let (s, v) = answer(&h, &id, no).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert_eq!(times_sent(&run_id), 0);
    assert!(h.fake.sent()[1]
        .to_string()
        .contains("too close to the close"));
    assert_eq!(settled(&h, &id), ("trader".into(), "Rejected.".into()));
}

/// An answer given on the chat's card settles the item too.
#[tokio::test]
async fn an_answer_in_the_chat_settles_the_item() {
    let (h, conv, run_id) = with_an_order(vec![Reply::Text(vec!["Placed."])]).await;
    let id = item(&h).await["id"].clone();
    let (s, v) = approve(&h, run_id.as_str().unwrap(), conv).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert_eq!(settled(&h, &id), ("trader".into(), "Approved.".into()));
    let (s, v) = answer(&h, &id, yes()).await;
    assert_eq!(
        (s, &v["message"]),
        (StatusCode::CONFLICT, &json!("Approved."))
    );
}

/// A request that says nothing clear decides nothing, and the order waits on.
#[tokio::test]
async fn an_unclear_answer_decides_nothing() {
    let (h, _, run_id) = with_an_order(vec![]).await;
    let id = item(&h).await["id"].clone();
    let decide = "decision must be \"approve\" or \"reject\"";
    for (body, said) in [
        (json!({}), decide),
        (json!({"decision": true}), decide),
        (json!({"decision": "Approve"}), decide),
        (
            json!({"decision": "approve", "note": 5}),
            "note must be text",
        ),
    ] {
        let (s, v) = answer(&h, &id, body).await;
        assert_eq!((s, &v["message"]), (StatusCode::BAD_REQUEST, &json!(said)));
    }
    let (s, v) = dismiss(&h, &id).await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(
        v["message"],
        "Approve or reject it: a call waiting on you is not dismissed."
    );
    for (s, v) in [
        answer(&h, &json!(999), yes()).await,
        dismiss(&h, &json!(999)).await,
    ] {
        assert_eq!(s, StatusCode::NOT_FOUND);
        assert_eq!(v["message"], "Nothing like that waits on you.");
    }
    assert_eq!(item(&h).await["id"], id);
    assert_eq!(times_sent(&run_id), 0);
}

/// Web `test_a_card_that_lacks_something_is_not_approved`: nowhere, and it
/// can still be rejected.
#[tokio::test]
async fn an_order_that_lacks_something_is_approved_nowhere() {
    let bare = Reply::Calls(vec![("c9", "place_order", r#"{"quantity":1}"#.into())]);
    let h = harness(vec![bare, Reply::Text(vec!["Which one?"])]).await;
    h.ctx().agent.set_toolkits(ORDERS);
    let (confirm, conv) = paused(&h).await;
    idle(&h).await;
    let waits = item(&h).await;
    assert_eq!(
        waits["card"]["requirements"][0]["missing"],
        json!(["symbol"])
    );
    let lacks = "It lacks symbol, so it cannot be approved. Reject it, or ask the bot again.";
    let run_name = confirm["run_id"].as_str().unwrap();
    for (s, v) in [
        answer(&h, &waits["id"], yes()).await,
        approve(&h, run_name, conv).await,
    ] {
        assert_eq!((s, &v["message"]), (StatusCode::CONFLICT, &json!(lacks)));
    }
    assert_eq!(item(&h).await["id"], waits["id"], "it waits on");
    assert_eq!(times_sent(&confirm["run_id"]), 0);
    let (s, v) = answer(&h, &waits["id"], json!({"decision": "reject"})).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
}

/// A way an open order of the trader's own ends without them, and what its
/// item says then.
struct End {
    how: &'static str,
    does: fn(&Harness),
    says: (&'static str, &'static str),
}

const ENDS_AN_ORDER: [End; 2] = [
    End {
        how: "ten minutes",
        does: |h| h.t.clock.advance(chrono::Duration::minutes(10)),
        says: ("timeout", RAN_OUT),
    },
    End {
        how: "analyzer mode",
        does: |h| h.ctx().sqlite.set_analyze_mode(true).unwrap(),
        says: ("turn_end", "OpenAlgo was switched between live and analyzer mode after this was asked, so nothing was done. Ask the bot again."),
    },
];

/// An item never offers what can no longer be given, and says why.
#[tokio::test]
async fn an_order_that_ends_by_itself_leaves_the_inbox_and_says_why() {
    for end in ENDS_AN_ORDER {
        let (h, _, run_id) = with_an_order(vec![]).await;
        let id = item(&h).await["id"].clone();
        (end.does)(&h);
        assert!(inbox(&h).await.is_empty(), "{}", end.how);
        let (by, says) = settled(&h, &id);
        assert_eq!((by.as_str(), says.as_str()), end.says, "{}", end.how);
        let (s, v) = answer(&h, &id, yes()).await;
        assert_eq!(s, StatusCode::CONFLICT, "{}", end.how);
        assert_eq!(v["message"], end.says.1, "{}", end.how);
        assert_eq!(times_sent(&run_id), 0, "{}", end.how);
    }
}

/// Nobody's browser asked for it, so it ends with the sign-out; the trader
/// who comes back reads that.
#[tokio::test]
async fn an_order_openalgo_asked_for_ends_with_the_sign_out() {
    let (mut h, conv) = a_chat(vec![order()]).await;
    let run_id = run(&h, &opening(conv)).await;
    let id = item(&h).await["id"].clone();
    h.ctx().sessions.clear();
    sign_in_again(&mut h);
    assert!(inbox(&h).await.is_empty());
    assert_eq!(
        settled(&h, &id),
        ("turn_end".into(), Broken::Session.words().into())
    );
    let (s, v) = approve(&h, &run_id, conv).await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(v["message"], Broken::Session.words());
}

/// Web `test_writing_in_the_chat_settles_what_waited_there`, and an edit,
/// which takes the card away.
#[tokio::test]
async fn the_trader_writing_on_passes_an_order_by() {
    for edits in [false, true] {
        let (h, conv, run_id) = with_an_order(vec![Reply::Text(vec!["Fine."])]).await;
        let id = item(&h).await["id"].clone();
        if edits {
            let asked = chat_of(&h, conv).await["messages"][0]["id"].clone();
            let path = format!("/agent/api/conversations/{}/messages/{}", conv, asked);
            let (s, v) = h.json("DELETE", &path, None).await;
            assert_eq!(s, StatusCode::OK, "{}", v);
        } else {
            let other = json!({"message": "never mind", "conversation_id": conv});
            h.chat("/agent/api/chat/stream", other).await;
            idle(&h).await;
        }
        assert!(inbox(&h).await.is_empty());
        assert_eq!(settled(&h, &id), ("dismissed".into(), WROTE_PAST.into()));
        let (s, v) = answer(&h, &id, yes()).await;
        assert_eq!(
            (s, &v["message"]),
            (StatusCode::CONFLICT, &json!(WROTE_PAST))
        );
        // Nor from the card of a page that still shows it.
        let (s, v) = approve(&h, run_id.as_str().unwrap(), conv).await;
        assert_ne!(s, StatusCode::OK, "{}", v);
        assert_eq!(times_sent(&run_id), 0);
    }
}

/// A chat takes what waits in it with it.
#[tokio::test]
async fn a_deleted_chat_leaves_nothing_in_the_inbox() {
    let (h, conv, _) = with_an_order(vec![]).await;
    let id = item(&h).await["id"].clone();
    h.json(
        "DELETE",
        &format!("/agent/api/conversations/{}", conv),
        None,
    )
    .await;
    assert!(inbox(&h).await.is_empty());
    assert_eq!(answer(&h, &id, yes()).await.0, StatusCode::NOT_FOUND);
}

/// The trader's own answer on a question is their next message in its chat.
/// It may trade only where the answer that asked could, and it approves no
/// order.
#[tokio::test]
async fn an_answer_to_a_question_is_the_traders_next_message() {
    for (asked_with, answered_with) in [(true, true), (true, false), (false, true)] {
        let h = harness(vec![asks("How many lots?", vec![]), order()]).await;
        h.ctx().agent.set_toolkits(ASKS);
        h.ctx().agent.set_policy(Arc::new(Trades));
        let ask = json!({"message": "sell my straddle", "trading_enabled": asked_with});
        let (_, f, _) = h.chat("/agent/api/chat/stream", ask).await;
        idle(&h).await;
        let conv = f[0]["conversation_id"].as_i64().unwrap();
        let waits = item(&h).await;
        assert_eq!(
            (&waits["kind"], &waits["text"]),
            (&json!("question"), &json!("How many lots?"))
        );
        assert_eq!(waits["subject"], "sell my straddle");
        assert_eq!(waits["card"]["trading"], asked_with);
        assert_eq!(waits["card"]["questions"][0]["question"], "How many lots?");
        let (s, v) = answer(
            &h,
            &waits["id"],
            json!({"text": " two ", "trading_enabled": answered_with}),
        )
        .await;
        assert_eq!(s, StatusCode::OK, "{}", v);
        assert_eq!(v["data"]["started"], true);
        assert_eq!(
            settled(&h, &waits["id"]),
            ("trader".into(), "Answered.".into())
        );
        let rows = chat_of(&h, conv).await["messages"].clone();
        assert_eq!(
            (&rows[2]["role"], &rows[2]["content"]),
            (&json!("user"), &json!("two"))
        );
        assert_eq!(rows[2]["origin"], Value::Null, "the trader's own words");
        let next = item(&h).await;
        assert_eq!(next["kind"], "approval", "the order waits for its own yes");
        assert_eq!(next["card"]["trading"], asked_with && answered_with);
        let (s, v) = answer(&h, &waits["id"], json!({"text": "three"})).await;
        assert_eq!(
            (s, &v["message"]),
            (StatusCode::CONFLICT, &json!("Answered."))
        );
    }
}

/// Web `test_a_question_answered_in_its_chat_is_settled`, and an answer that
/// could not be sent leaves the question open.
#[tokio::test]
async fn a_question_stays_until_it_is_answered() {
    let h = harness(vec![
        asks("How many lots?", vec![]),
        Reply::Text(vec!["Ok."]),
    ])
    .await;
    h.ctx().agent.set_toolkits(ASKS);
    let (_, f, _) = h
        .chat("/agent/api/chat/stream", json!({"message": "sell it"}))
        .await;
    idle(&h).await;
    let id = item(&h).await["id"].clone();
    for (body, said) in [
        (
            json!({"text": "  "}),
            "text is the answer, and it is required",
        ),
        (
            json!({"text": "two", "trading_enabled": "yes"}),
            "trading_enabled must be true or false",
        ),
        (
            json!({"text": "x".repeat(32_001)}),
            "An answer may be at most 32000 characters",
        ),
    ] {
        let (s, v) = answer(&h, &id, body).await;
        assert_eq!((s, &v["message"]), (StatusCode::BAD_REQUEST, &json!(said)));
    }
    let model = h.ctx().agent.resolver();
    h.ctx().agent.set_resolver(Arc::new(NoModelConfigured));
    let (s, v) = answer(&h, &id, json!({"text": "two"})).await;
    assert_eq!(s, StatusCode::CONFLICT, "{}", v);
    assert_eq!(item(&h).await["id"], id, "nothing was sent");
    h.ctx().agent.set_resolver(model);
    let two = json!({"message": "two", "conversation_id": f[0]["conversation_id"]});
    h.chat("/agent/api/chat/stream", two).await;
    idle(&h).await;
    assert!(inbox(&h).await.is_empty());
    assert_eq!(
        settled(&h, &id),
        ("trader".into(), "Answered in the chat.".into())
    );
}

/// What went out to the alert channels.
#[derive(Default)]
pub(super) struct Pings(Mutex<Vec<NeedsYou>>);

impl Pings {
    /// The alerts of `h`'s app, from now on.
    pub(super) fn of(h: &Harness) -> Arc<Self> {
        let pings = Arc::new(Self::default());
        h.ctx().bus.subscribe(pings.clone(), Lane::BestEffort);
        pings
    }

    /// The first alert, once it went out.
    pub(super) async fn first(&self) -> NeedsYou {
        within("the alert", async {
            while self.0.lock().is_empty() {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
        })
        .await;
        self.0.lock()[0].clone()
    }
}

#[async_trait]
impl Subscriber for Pings {
    fn name(&self) -> &'static str {
        "pings"
    }
    fn topics(&self) -> Vec<Topic> {
        vec![Topic::AgentNeedsYou]
    }
    async fn handle(&self, event: Arc<Event>) {
        if let Event::AgentNeedsYou(ping) = event.as_ref() {
            self.0.lock().push(ping.clone());
        }
    }
}

/// Only what nobody was there to see goes to the phone, and once. It says
/// neither a key nor an account.
#[tokio::test]
async fn only_an_answer_nobody_asked_for_pings_the_trader() {
    let (h, conv) = a_chat(vec![order(), Reply::Text(vec!["Ok."]), order()]).await;
    let pings = Pings::of(&h);
    let buy = json!({
        "message": "buy 1 SBIN", "conversation_id": conv, "trading_enabled": true,
    });
    h.chat("/agent/api/chat/stream", buy).await;
    idle(&h).await;
    let id = item(&h).await["id"].clone();
    answer(&h, &id, json!({"decision": "reject"})).await;
    let key = ["sk", "-", "abcdefghijklmnopqrstuvwx"].concat();
    let set = crate::agent::unattended::Opening {
        message: format!("[Check back] with {}", key),
        ..opening(conv)
    };
    run(&h, &set).await;
    assert_eq!(item(&h).await["origin"], "check_back");
    pings.first().await;
    let sent = pings.0.lock().clone();
    assert_eq!(sent.len(), 1, "{:?}", sent);
    assert_eq!((sent[0].kind, sent[0].origin), ("approval", "check_back"));
    assert_eq!(sent[0].text, "Trade 1 SBIN at market.");
    assert!(sent[0].subject.starts_with("with "), "{:?}", sent[0]);
    assert!(!sent[0].subject.contains(&key), "{:?}", sent[0]);
}

/// What the alert asks is masked as well: a bot's own words, which can hold
/// what it has read.
#[tokio::test]
async fn an_alert_asks_nothing_with_a_key_in_it() {
    let h = harness(vec![]).await;
    let pings = Pings::of(&h);
    let key = ["sk", "-", "abcdefghijklmnopqrstuvwx"].concat();
    let text = format!("May I use {} for SBIN?", key);
    let asks = NewItem::new("trader", Kind::Question, "watch", "SBIN", &text);
    let after = {
        let conn = h.ctx().sqlite.conn().unwrap();
        inbox::open(&conn, &asks, h.ctx().now()).unwrap()
    };
    inbox::tell(h.ctx(), after);
    let sent = pings.first().await.text;
    assert!(sent.starts_with("May I use ") && sent.ends_with(" for SBIN?"));
    assert!(!sent.contains(&key), "{}", sent);
}

/// A connector that wants a sign-in waits until the trader has signed in.
#[tokio::test]
async fn a_sign_in_waits_until_it_is_made() {
    let h = harness(vec![]).await;
    let page = "/agent/config/connectors/custom/acme";
    let by = |started_for| inbox::AskedBy {
        user: USER.into(),
        started_for,
        question: Default::default(),
        trading: false,
        web_search: false,
        surface: "chat",
    };
    let left = inbox::Left {
        questions: Vec::new(),
        sign_in: Some(page.into()),
    };
    let chat = {
        let conn = h.ctx().sqlite.conn().unwrap();
        let chat = store::create_conversation(&conn, USER, Some("News"), "chat", h.ctx().now());
        let chat = chat.unwrap().id;
        for started_for in [None, Some(opening(chat).started_for)] {
            inbox::answer_left(&conn, chat, &by(started_for), &left, h.ctx().now()).unwrap();
        }
        chat
    };
    let waits = item(&h).await;
    assert_eq!(
        (&waits["kind"], &waits["link"]),
        (&json!("sign_in"), &json!(page))
    );
    assert_eq!(
        (&waits["subject"], &waits["conversation_id"]),
        (&json!("News"), &json!(chat))
    );
    let (s, v) = answer(&h, &waits["id"], json!({"text": "done"})).await;
    assert_eq!(s, StatusCode::CONFLICT, "{}", v);
    inbox::connector_signed_in(h.ctx(), "/agent/config/connectors/custom/other").unwrap();
    assert_eq!(inbox(&h).await.len(), 1);
    inbox::connector_signed_in(h.ctx(), page).unwrap();
    assert!(inbox(&h).await.is_empty());
    assert_eq!(
        settled(&h, &waits["id"]),
        ("resolved".into(), inbox::SIGNED_IN.into())
    );
}

/// An item that only tells is dismissed, once.
#[tokio::test]
async fn what_only_tells_is_dismissed() {
    let h = harness(vec![]).await;
    for _ in 0..2 {
        inbox::channel_stopped(
            h.ctx(),
            USER,
            "whatsapp",
            "It stopped",
            "Pair it.",
            "/whatsapp",
        )
        .unwrap();
    }
    let id = item(&h).await["id"].clone();
    let (s, v) = dismiss(&h, &id).await;
    assert_eq!((s, &v["status"]), (StatusCode::OK, &json!("success")));
    assert!(inbox(&h).await.is_empty());
    let (s, v) = dismiss(&h, &id).await;
    assert_eq!(
        (s, &v["message"]),
        (StatusCode::CONFLICT, &json!("Dismissed."))
    );
}
