//! Bots, with what a chat does by itself: a question that waited, a message
//! taken in, the approval after them and a summary are all the chat's own
//! bot's. What waits for a bot that is archived, deleted or cannot be read is
//! not asked, and never by the built-in one in its place.

use super::bots::{change, in_the_sandbox, live, made, prompt_of, said, sbin, tools_of};
use super::follow_ups::{answered, asked as questions_of, follow_up, press, rows, settled, until};
use super::follow_ups::{queue, waiting};
use super::live::{asked_until_words, chat_of, held, idle, meanwhile};
use super::model::{asked, registered};
use super::*;
use crate::agent::bots::service::UNREADABLE;
use crate::agent::bots::store as bot_store;
use crate::agent::conversations::store;
use crate::agent::follow_ups::store::BOT_DELETED;
use crate::agent::tool_guard;
use crate::services::apikey_service::ApiKeyService;

const BUY: &str = "buy 1 SBIN";

/// A bot with instructions and tools of its own, whose orders go to the
/// sandbox while OpenAlgo is Live.
async fn desk(h: &Harness) -> i64 {
    let fields = json!({
        "name": "Desk", "instructions": "Name the exchange.", "toolkits": ["market"],
        "may_trade": true, "paper": true,
    });
    made(h, fields).await
}

/// Ask a new chat of `bot` something, and read its answer's first words.
async fn first_of(h: &Harness, bot: i64) -> (i64, Body) {
    let first = json!({"message": "first", "bot_id": bot, "trading_enabled": true});
    asked_until_words(h, first).await
}

/// `message` for the chat, sent the way `way` names.
async fn send(h: &Harness, chat: i64, message: &str, way: &str) -> Value {
    let body = json!({"message": message, "trading_enabled": true, "follow_up": way});
    follow_up(h, chat, body).await["action"].clone()
}

/// Request `n` was Desk's: what it was told, and the tools it was offered,
/// by their own name or in the directory.
fn was_desks(h: &Harness, n: usize) {
    let told = prompt_of(h, n);
    for own in [
        "YOU ARE DESK",
        "Name the exchange.",
        "This bot trades in the sandbox.",
    ] {
        assert!(told.contains(own), "request {}: {}", n, own);
    }
    let tools = tools_of(h, n);
    for (tool, offered) in [
        ("get_quote", true),
        ("place_order", true),
        ("get_funds", false),
    ] {
        let has = tools.iter().any(|t| t == tool);
        assert_eq!(has, offered, "request {}: {}", n, tool);
    }
    let listed = h.fake.sent()[n]["tools"].to_string();
    assert!(listed.contains("- get_depth: "), "request {}", n);
    assert!(!listed.contains("- get_tradebook: "), "request {}", n);
}

/// The chat's open approval once its answer has paused, and that answer.
async fn paused_at_card(h: &Harness, chat: i64) -> (Value, Value) {
    until("the card", || {
        let conn = h.ctx().sqlite.conn().unwrap();
        let open = store::open_approvals(&conn, chat, h.ctx().now()).unwrap();
        open.len() == 1 && !h.ctx().agent.runs().is_running(chat)
    })
    .await;
    let v = chat_of(h, chat).await;
    let last = v["messages"].as_array().unwrap().last().unwrap().clone();
    (v["open_requests"][0].clone(), last)
}

/// With nobody watching the order waits for the trader all the same, and it
/// goes where the bot's orders go: never to the broker, nor to the Action
/// Center in Semi-Auto.
#[tokio::test]
async fn what_waited_or_was_taken_in_is_the_chats_own_bots_and_so_is_its_order() {
    for (way, order_mode) in [
        ("queue", "auto"),
        ("steer", "auto"),
        ("queue", "semi_auto"),
        ("steer", "semi_auto"),
    ] {
        let (reply, go_on) = held("One", said("."));
        let live = live(vec![reply, sbin(), said("Placed.")]).await;
        let h = &live.h;
        ApiKeyService::set_order_mode(h.ctx(), order_mode).unwrap();
        let (chat, body) = first_of(h, desk(h).await).await;
        assert_eq!(send(h, chat, BUY, way).await, way);
        go_on.notify_one();
        within("the answer", rest(body)).await;
        let (open, answer) = paused_at_card(h, chat).await;
        was_desks(h, 1);
        let notices = answer["notices"].as_array().unwrap();
        let card = notices.iter().find(|n| n["type"] == "confirm").unwrap();
        assert_eq!(card["paper"], true, "{} {}", way, order_mode);
        assert_eq!(in_the_sandbox(h).await, 0, "not before the trader says so");

        let approve = json!({
            "run_id": open["run_id"], "conversation_id": chat, "trading_enabled": true,
            "decisions": {"c9": true},
        });
        let (s, _, raw) = h.chat("/agent/api/chat/confirm", approve).await;
        assert_eq!(s, StatusCode::OK, "{}", raw);
        idle(h).await;
        was_desks(h, 2);
        assert_eq!(live.at_the_broker(), [], "{} {}", way, order_mode);
        assert_eq!(in_the_sandbox(h).await, 1, "{} {}", way, order_mode);
        let conn = h.ctx().sqlite.conn().unwrap();
        let in_action_center: i64 = conn
            .query_row("SELECT COUNT(*) FROM pending_orders", [], |r| r.get(0))
            .unwrap();
        assert_eq!(in_action_center, 0, "{} {}", way, order_mode);
    }
}

/// A question that waited runs on the bot's model, and the summaries of its
/// chat are written by it: the one that comes by itself after the eighth
/// answer, and the one the trader asks for.
#[tokio::test]
async fn a_waiting_question_and_a_summary_run_on_the_bots_own_model() {
    let (reply, go_on) = held("One", said("."));
    let (h, ids) = asked(vec![reply, said("Noted.")]).await;
    let own = registered(&h, "own", true);
    let bot = made(&h, json!({"name": "Desk", "model_id": own})).await;
    let (chat, body) = first_of(&h, bot).await;
    queue(&h, chat, "second").await;
    go_on.notify_one();
    within("the answer", rest(body)).await;
    answered(&h, chat, 2).await;

    let compact = format!("/agent/api/conversations/{}/compact", chat);
    h.fake.push(said("They greeted."));
    let (s, v) = h.json("POST", &compact, Some(json!({}))).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    for n in 0..7 {
        h.fake.push(said("Noted."));
        if n == 6 {
            h.fake.push(said("They greeted again."));
        }
        let message = json!({"message": format!("more {}", n), "conversation_id": chat});
        let (s, _, raw) = h.chat("/agent/api/chat/stream", message).await;
        assert_eq!(s, StatusCode::OK, "{}", raw);
        idle(&h).await;
    }
    within("the summary by itself", h.fake.wait_for_requests(11)).await;
    assert!(h.fake.sent()[10].get("tools").is_none(), "a summary");
    assert_eq!(*ids.lock().unwrap(), vec![Some(own); 11]);
}

/// As nobody: the built-in bot may have every tool and trade Live.
#[tokio::test]
async fn what_waits_for_a_bot_that_cannot_be_read_is_not_asked() {
    for broken in [
        "DELETE FROM ag_bot",
        "UPDATE ag_bot SET toolkits = 'not a list'",
    ] {
        let (reply, go_on) = held("One", said("."));
        let live = live(vec![reply]).await;
        let h = &live.h;
        let (chat, body) = first_of(h, desk(h).await).await;
        assert_eq!(send(h, chat, BUY, "queue").await, "queue");
        h.ctx().sqlite.conn().unwrap().execute(broken, []).unwrap();
        let into = send(h, chat, "and INFY", "steer").await;
        assert_eq!(into, "queue", "{}: it goes into no answer", broken);
        go_on.notify_one();
        within("the answer", rest(body)).await;
        until("the list to say why", || {
            rows(h, chat)
                .iter()
                .all(|m| m.reason.as_deref() == Some(UNREADABLE))
        })
        .await;
        settled(h).await;
        assert_eq!(rows(h, chat).len(), 2, "{}", broken);
        let compact = format!("/agent/api/conversations/{}/compact", chat);
        let (s, v) = h.json("POST", &compact, Some(json!({}))).await;
        assert_eq!(
            (s, &v["message"]),
            (StatusCode::SERVICE_UNAVAILABLE, &json!(UNREADABLE)),
            "{}",
            broken
        );
        assert_eq!(h.fake.sent().len(), 1, "{}", broken);
        assert_eq!(live.at_the_broker(), [], "{}", broken);
    }
}

#[tokio::test]
async fn what_waits_for_an_archived_bot_is_asked_once_it_is_back_and_the_trader_sends_it() {
    let (reply, go_on) = held("One", said("."));
    let live = live(vec![reply, said("Two.")]).await;
    let h = &live.h;
    let bot = desk(h).await;
    let (chat, body) = first_of(h, bot).await;
    assert_eq!(send(h, chat, BUY, "queue").await, "queue");
    change(h, bot, json!({"archived": true})).await;
    assert_eq!(send(h, chat, "and INFY", "steer").await, "queue");
    go_on.notify_one();
    within("the answer", rest(body)).await;
    let why = "Desk is archived. Restore it from Archived bots in the sidebar to chat with it.";
    until("the list to say why", || {
        rows(h, chat)
            .iter()
            .all(|m| m.reason.as_deref() == Some(why))
    })
    .await;
    change(h, bot, json!({"archived": false})).await;
    settled(h).await;
    assert_eq!(h.fake.sent().len(), 1, "restoring it asks nothing");
    let oldest = json!(rows(h, chat)[0].id);
    let (s, v) = press(h, chat, &oldest, "steer", true).await;
    assert_eq!((s, &v["started"]), (StatusCode::OK, &json!(true)), "{}", v);
    answered(h, chat, 2).await;
    was_desks(h, 1);
}

/// The chat is the built-in bot's from then on, which trades, and Live. What
/// was written to Desk waits for the trader; what is written now is the
/// built-in bot's question, so it does not go into Desk's last answer.
#[tokio::test]
async fn what_waits_for_a_deleted_bot_is_not_asked_as_the_builtin_one() {
    let (reply, go_on) = held("One", said("."));
    let live = live(vec![reply, said("Two."), said("Three.")]).await;
    let h = &live.h;
    let bot = desk(h).await;
    let (chat, body) = first_of(h, bot).await;
    assert_eq!(send(h, chat, BUY, "queue").await, "queue");
    let path = format!("/agent/api/bots/{}", bot);
    assert_eq!(h.json("DELETE", &path, None).await.0, StatusCode::OK);
    let left = waiting(h, chat).await;
    assert_eq!(
        (&left[0]["reason"], &left[0]["waits_for_you"]),
        (&json!(BOT_DELETED), &json!(true))
    );
    assert_eq!(send(h, chat, "my funds?", "steer").await, "queue");
    go_on.notify_one();
    within("the answer", rest(body)).await;
    answered(h, chat, 2).await;
    settled(h).await;
    assert_eq!(questions_of(h, chat), ["first", "my funds?"]);
    assert!(!prompt_of(h, 1).contains("YOU ARE DESK"));
    assert_eq!(rows(h, chat).len(), 1);

    let (s, v) = press(h, chat, &left[0]["id"], "steer", false).await;
    assert_eq!((s, &v["started"]), (StatusCode::OK, &json!(true)), "{}", v);
    answered(h, chat, 3).await;
    assert_eq!(questions_of(h, chat)[2], BUY);
    assert_eq!(live.at_the_broker(), []);
}

/// The bot is deleted while its waiting question is being checked, before
/// and after the bot was read for it.
#[tokio::test]
async fn a_waiting_question_whose_bot_is_deleted_meanwhile_is_not_asked() {
    for read_already in [false, true] {
        let h = harness(vec![Reply::Hang, said("Two.")]).await;
        let bot = desk(&h).await;
        let first = json!({"message": "first", "bot_id": bot});
        let (start, body) = open_until_start(&h, first).await;
        within("the request", h.fake.wait_for_requests(1)).await;
        let chat = start["conversation_id"].as_i64().unwrap();
        queue(&h, chat, "after it").await;
        let delete = move |app: &AppState| {
            let conn = app.sqlite.conn().unwrap();
            bot_store::delete(&conn, bot, USER, app.now()).unwrap();
        };
        match read_already {
            false => meanwhile(&h, delete, |_| {}),
            true => meanwhile(&h, |_| {}, delete),
        }
        let run = start["run_id"].as_str().unwrap();
        assert!(h.ctx().agent.runs().cancel(run, h.browser_session()));
        within("the stopped answer", rest(body)).await;
        until("the list to say why", || {
            rows(&h, chat)[0].reason.as_deref() == Some(BOT_DELETED)
        })
        .await;
        settled(&h).await;
        assert_eq!(h.fake.sent().len(), 1, "{}", read_already);
        assert_eq!(questions_of(&h, chat), ["first"], "{}", read_already);
    }
}

/// A model can name any tool, in the directory and by its own name: one of a
/// toolkit that is off for the bot is not there, a card's among them.
#[tokio::test]
async fn a_toolkit_off_for_the_bot_is_reached_by_no_name() {
    let through = json!({"name": "get_tradebook", "arguments": {}}).to_string();
    let card = json!({"symbol": "SBIN", "exchange": "NSE"}).to_string();
    let calls = Reply::Calls(vec![
        ("c1", "call_tool", through),
        ("c2", "get_tradebook", "{}".into()),
        ("c3", "show_instrument", card),
    ]);
    let live = live(vec![calls, said("I cannot.")]).await;
    let h = &live.h;
    let bot = desk(h).await;
    let body = json!({"message": "my trades?", "bot_id": bot});
    let (s, f, raw) = h.chat("/agent/api/chat/stream", body).await;
    assert_eq!(s, StatusCode::OK, "{}", raw);
    assert!(!types(&f).contains(&"viz".to_string()), "{}", raw);
    let sent = h.fake.sent();
    let answers: Vec<&str> = sent[1]["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["role"] == "tool")
        .filter_map(|m| m["content"].as_str())
        .collect();
    assert!(
        answers[0].starts_with("There is no tool named get_tradebook behind call_tool."),
        "{}",
        answers[0]
    );
    assert!(!answers[0].contains("get_order_status"), "{}", answers[0]);
    assert_eq!(answers[1..], [tool_guard::UNKNOWN_TOOL; 2]);
    assert_eq!(live.at_the_broker(), []);
}
