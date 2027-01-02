//! A chat begun beside the chart goes on on the Agent page (web
//! openalgo#2750; `test/test_agent_trading_panel.py`): it has there what a
//! new chat there has, and nothing of the chart's comes along. What waits in
//! it, an order or a message, stays what it was.

use super::bots::{approval, change, in_the_sandbox, live, prompt_of, said, sbin, tools_of, Live};
use super::follow_ups::{answered, asked, follow_up, waiting};
use super::live::{asked_until_words, chat_of, held, idle};
use super::unattended::{opening, run};
use super::*;
use crate::agent::conversations::{NOT_A_PANEL_CHAT, TRADING_PANEL_BOT};
use crate::brokers::mock::MockCall;

const STREAM: &str = "/agent/api/chat/stream";
const CONFIRM: &str = "/agent/api/chat/confirm";

/// A tool only the panel beside the chart has.
const OF_THE_CHART: &str = "read_chart";

/// The section a chat begun there is told where there is no chart.
const AWAY: &str = "THE CHART\nThis chat was opened beside the chart on the Charts page.";

/// Ask on a page, and read the whole answer; the chat and its frames.
async fn ask_on(h: &Harness, surface: &str, chat: Option<i64>) -> (i64, Vec<Value>) {
    let body = json!({"message": "buy 1 SBIN", "surface": surface, "conversation_id": chat,
        "trading_enabled": true, "web_search": true,
        "chart_context": {"symbol": "SBIN", "exchange": "NSE", "interval": "5m"}});
    let (s, f, raw) = h.chat(STREAM, body).await;
    assert_eq!(s, StatusCode::OK, "{}", raw);
    idle(h).await;
    (f[0]["conversation_id"].as_i64().unwrap(), f)
}

async fn approve_on(h: &Harness, surface: &str, asked: &[Value]) -> StatusCode {
    let mut body = approval(asked);
    body["surface"] = json!(surface);
    let (s, _, _) = h.chat(CONFIRM, body).await;
    idle(h).await;
    s
}

fn orders(live: &Live) -> usize {
    let placed = |c: &&MockCall| matches!(c, MockCall::PlaceOrder(_));
    live.at_the_broker().iter().filter(placed).count()
}

fn has_the_chart(h: &Harness, n: usize) -> bool {
    tools_of(h, n).contains(&OF_THE_CHART.to_string())
}

/// The web's `test_a_chat_opened_beside_the_chart_is_the_builtin_bots_chat`
/// and `test_an_unknown_place_is_refused`.
#[tokio::test]
async fn it_is_listed_with_the_built_in_bots_chats() {
    let h = harness(vec![]).await;
    let new = json!({"surface": "chart", "title": "Levels"});
    let (s, v) = h.json("POST", "/agent/api/conversations", Some(new)).await;
    assert_eq!(s, StatusCode::CREATED, "{}", v);
    let begun = &v["data"];
    assert_eq!(
        (&begun["surface"], &begun["bot_id"], &begun["opened_on"]),
        (&json!("chat"), &Value::Null, &json!("trading"))
    );
    let (_, v) = h
        .json("POST", "/agent/api/conversations", Some(json!({})))
        .await;
    assert_eq!(v["data"]["opened_on"], Value::Null);
    let typed = v["data"]["id"].clone();
    for (query, listed) in [
        ("surface=chat,voice", vec![&typed, &begun["id"]]),
        ("bot_id=builtin&opened_on=trading", vec![&begun["id"]]),
    ] {
        let path = format!("/agent/api/conversations?{}", query);
        let (_, v) = h.json("GET", &path, None).await;
        let rows = v["data"].as_array().unwrap();
        let mut ids: Vec<&Value> = rows.iter().map(|row| &row["id"]).collect();
        ids.sort_by_key(|id| -id.as_i64().unwrap());
        assert_eq!(ids, listed, "{}", query);
    }
    let (s, v) = h
        .json("GET", "/agent/api/conversations?opened_on=desk", None)
        .await;
    assert_eq!(
        (s, &v["message"]),
        (
            StatusCode::BAD_REQUEST,
            &json!("opened_on must be one of: trading")
        )
    );
}

/// The web's `test_the_panel_continues_no_chat_opened_on_the_agent_page`: nor
/// does it approve there, or leave a message that could never be asked.
#[tokio::test]
async fn the_panel_asks_approves_and_leaves_nothing_in_a_chat_of_the_agent_page() {
    let live = live(vec![sbin()]).await;
    let h = &live.h;
    let (chat, asked) = ask_on(h, "chat", None).await;
    assert_eq!(
        approve_on(h, "chart", &asked).await,
        StatusCode::BAD_REQUEST
    );
    let beside = json!({"message": "hi", "conversation_id": chat, "surface": "chart"});
    for path in [
        STREAM.to_string(),
        format!("/agent/api/conversations/{}/queue", chat),
    ] {
        let (s, v) = h.json("POST", &path, Some(beside.clone())).await;
        assert_eq!(
            (s, &v["message"]),
            (StatusCode::BAD_REQUEST, &json!(NOT_A_PANEL_CHAT)),
            "{}",
            path
        );
    }
    assert_eq!((h.fake.sent().len(), orders(&live)), (1, 0));
    assert!(waiting(h, chat).await.is_empty());
    // The order still waits where it was asked for.
    assert_eq!(approve_on(h, "chat", &asked).await, StatusCode::OK);
    assert_eq!(orders(&live), 1);
}

/// On the Agent page it has the tools of a new chat there, one for one, with
/// the built-in bot's trading switch on and off; beside the chart it has the
/// chart's again. The web says so to the model (`CHART_AWAY_SECTION`).
#[tokio::test]
async fn it_has_the_tools_of_a_new_chat_where_it_goes_on() {
    let live = live((0..8).map(|_| said("Hi.")).collect()).await;
    let h = &live.h;
    for (may_trade, n) in [(true, 0), (false, 4)] {
        change(h, "builtin", json!({"may_trade": may_trade})).await;
        let (begun, _) = ask_on(h, "chart", None).await;
        ask_on(h, "chat", Some(begun)).await;
        ask_on(h, "chat", None).await;
        ask_on(h, "chart", Some(begun)).await;
        assert!(has_the_chart(h, n) && has_the_chart(h, n + 3));
        assert!(!prompt_of(h, n).contains(AWAY) && !prompt_of(h, n + 3).contains(AWAY));
        assert_eq!(tools_of(h, n + 1), tools_of(h, n + 2), "a new chat's");
        assert!(!has_the_chart(h, n + 1));
        let (here, new) = (prompt_of(h, n + 1), prompt_of(h, n + 2));
        assert!(here.contains(AWAY) && !new.contains(AWAY));
        for n in n..n + 4 {
            let orders = tools_of(h, n).contains(&"place_order".to_string());
            assert_eq!(orders, may_trade, "{}", n);
        }
    }
}

/// Spoken on the Agent page it has a spoken chat's tools, and no others.
#[tokio::test]
async fn spoken_it_has_the_tools_of_a_spoken_chat() {
    let live = live(vec![said("1"), said("2"), said("3")]).await;
    let h = &live.h;
    let (begun, _) = ask_on(h, "chart", None).await;
    ask_on(h, "voice", Some(begun)).await;
    ask_on(h, "voice", None).await;
    assert_eq!(tools_of(h, 1), tools_of(h, 2));
    assert!(!has_the_chart(h, 1));
}

/// An order that waits is the same order wherever it is approved, once, and
/// its answer goes on beside the chart only when it was asked and approved
/// there: an approval gives a run no tools it was not asked with.
#[tokio::test]
async fn an_order_that_waits_is_approved_once_on_either_page() {
    for (asked_on, approved_on, chart_after) in [
        ("chart", "chart", true),
        ("chart", "chat", false),
        ("chat", "chart", false),
        ("chat", "chat", false),
    ] {
        let case = (asked_on, approved_on);
        let live = live(vec![said("Hi."), sbin(), said("Placed.")]).await;
        let h = &live.h;
        let (begun, _) = ask_on(h, "chart", None).await;
        let (_, asked) = ask_on(h, asked_on, Some(begun)).await;
        let open = chat_of(h, begun).await["open_requests"].clone();
        assert_eq!(open[0]["surface"], "chart", "listed on its page");
        assert_eq!(orders(&live), 0, "{:?}: nobody approved it", case);
        assert_eq!(approve_on(h, approved_on, &asked).await, StatusCode::OK);
        assert_eq!(orders(&live), 1, "{:?}", case);
        assert_eq!(has_the_chart(h, 2), chart_after, "{:?}", case);
        let away = prompt_of(h, 2).contains(AWAY);
        assert_eq!(away, !chart_after, "{:?}", case);
        for page in ["chat", "chart"] {
            assert_eq!(approve_on(h, page, &asked).await, StatusCode::CONFLICT);
        }
        assert_eq!(orders(&live), 1, "{:?}: once", case);
    }
}

/// Approved in the Inbox it goes on where it was asked (the web's
/// `test_an_approval_resumes_on_the_surface_its_turn_was_asked_on`).
#[tokio::test]
async fn an_order_approved_in_the_inbox_goes_on_where_it_was_asked() {
    for asked_on in ["chat", "chart"] {
        let live = live(vec![said("Hi."), sbin(), said("Placed.")]).await;
        let h = &live.h;
        let (begun, _) = ask_on(h, "chart", None).await;
        ask_on(h, asked_on, Some(begun)).await;
        let item = chat_of(h, begun).await["open_requests"][0]["id"].clone();
        let path = format!("/agent/api/inbox/{}/answer", item);
        let (s, v) = h
            .json("POST", &path, Some(json!({"decision": "approve"})))
            .await;
        assert_eq!(s, StatusCode::OK, "{}", v);
        idle(h).await;
        assert_eq!(orders(&live), 1);
        assert_eq!(has_the_chart(h, 2), asked_on == "chart", "{}", asked_on);
    }
}

/// The sandbox an order was asked in is where it stays.
#[tokio::test]
async fn an_order_asked_in_the_sandbox_stays_there_on_the_other_page() {
    for (asked_on, approved_on) in [("chart", "chat"), ("chat", "chart")] {
        let live = live(vec![said("Hi."), sbin(), said("Placed.")]).await;
        let h = &live.h;
        let (begun, _) = ask_on(h, "chart", None).await;
        change(h, "builtin", json!({"paper": true})).await;
        let (_, asked) = ask_on(h, asked_on, Some(begun)).await;
        change(h, "builtin", json!({"paper": false})).await;
        assert_eq!(approve_on(h, approved_on, &asked).await, StatusCode::OK);
        assert_eq!((orders(&live), in_the_sandbox(h).await), (0, 1));
    }
}

/// A message typed on one page goes into no answer of the other's: it waits
/// for its own, with its own page's tools, and one left beside the chart
/// keeps that chart.
#[tokio::test]
async fn a_message_typed_on_one_page_goes_into_no_answer_of_the_other() {
    for (answers_on, typed_on) in [("chart", "chat"), ("chat", "chart")] {
        let (reply, go_on) = held("One", Reply::Text(vec!["."]));
        let live = live(vec![said("Hi."), reply, said("Two.")]).await;
        let h = &live.h;
        let (begun, _) = ask_on(h, "chart", None).await;
        let of = |surface: &str, message: &str| {
            json!({"message": message, "surface": surface, "conversation_id": begun,
                "follow_up": "steer",
                "chart_context": {"symbol": "INFY", "exchange": "NSE", "interval": "5m"}})
        };
        let (_, body) = asked_until_words(h, of(answers_on, "first")).await;
        let v = follow_up(h, begun, of(typed_on, "second")).await;
        assert_eq!(
            (&v["action"], &v["held"]),
            (&json!("queue"), &json!("page")),
            "{}",
            answers_on
        );
        go_on.notify_one();
        within("the answer", rest(body)).await;
        answered(h, begun, 3).await;
        assert_eq!(asked(h, begun), ["buy 1 SBIN", "first", "second"]);
        assert_eq!(has_the_chart(h, 1), answers_on == "chart");
        assert_eq!(has_the_chart(h, 2), typed_on == "chart");
    }
}

/// What its bot set to come back to comes back in writing, without the
/// chart: nobody has one open.
#[tokio::test]
async fn an_answer_openalgo_starts_in_it_has_no_chart() {
    let live = live(vec![said("Hi."), said("It is at 24,460.")]).await;
    let h = &live.h;
    let (begun, _) = ask_on(h, "chart", None).await;
    run(h, &opening(begun)).await;
    assert!(!has_the_chart(h, 1) && prompt_of(h, 1).contains(AWAY));
}

/// A bot's own chat, and one that was a deleted bot's, were never begun
/// beside the chart.
#[tokio::test]
async fn a_bots_chat_is_never_the_panels() {
    let live = live(vec![said("Hi.")]).await;
    let h = &live.h;
    let bot = super::bots::made(h, json!({"name": "Desk"})).await;
    let new = json!({"message": "hi", "bot_id": bot});
    let (_, f, _) = h.chat(STREAM, new).await;
    idle(h).await;
    let chat = f[0]["conversation_id"].as_i64().unwrap();
    let beside = json!({"message": "hi", "conversation_id": chat, "surface": "chart"});
    let (_, v) = h.json("POST", STREAM, Some(beside.clone())).await;
    assert_eq!(v["message"], TRADING_PANEL_BOT);
    let (s, v) = h
        .json("DELETE", &format!("/agent/api/bots/{}", bot), None)
        .await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert_eq!(chat_of(h, chat).await["data"]["bot_id"], Value::Null);
    let (_, v) = h.json("POST", STREAM, Some(beside)).await;
    assert_eq!(v["message"], NOT_A_PANEL_CHAT);
}
