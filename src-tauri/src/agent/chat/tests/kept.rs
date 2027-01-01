//! What a bot keeps for good, where the rest of a chat meets it: a page read
//! through the tool directory, a question that waited, a message taken into a
//! running answer, and the mark the page shows a failed change by.

use super::follow_ups::{queue, steer};
use super::live::{asked_until_words, held, idle};
use super::*;
use crate::agent::bots::lasting::has_read_outside;
use crate::agent::bots::levels::tests::saves::{at, flow, flows};
use crate::agent::bots::levels::tests::{choose, of_chat};
use crate::agent::bots::tests::page::{
    answered as told, calls, cards, said, say, with_a_page, PLANTED,
};
use crate::agent::conversations::store;
use crate::agent::skills::tests::service::{turn_on, upload};

const MEMORY: &str = "/agent/api/bots/builtin/memory";

fn append(text: &str) -> Value {
    json!({"action": "append", "text": text})
}

async fn changes_of_memory(h: &Harness) -> Value {
    h.json("GET", MEMORY, None).await.1["data"]["revision"].clone()
}

fn open_approvals(h: &Harness, conv: i64) -> usize {
    let conn = h.ctx().sqlite.conn().unwrap();
    let open = store::open_approvals(&conn, conv, h.ctx().now());
    open.unwrap().len()
}

/// A page reached by name is a page that was read. The tool that changes the
/// memory is sent whole, so nothing reaches it that way.
#[tokio::test]
async fn a_page_read_through_the_directory_brings_the_card_too() {
    let page = json!({"name": "read_page", "arguments": {}});
    let h = with_a_page(vec![Reply::Calls(vec![
        ("p", "call_tool", page.to_string()),
        ("c1", "memory_update", append(PLANTED).to_string()),
    ])])
    .await;
    let asked = say(&h, None, "Read this page", json!([])).await;
    assert_eq!(cards(&asked).len(), 1);
    assert_eq!(cards(&asked)[0]["tool_name"], "memory_update");
    assert_eq!(changes_of_memory(&h).await, 0);
    let offered = h.fake.sent()[0]["tools"].clone();
    let whole = |name: &str| {
        let mut all = offered.as_array().unwrap().iter();
        all.any(|t| t["function"]["name"] == name)
    };
    assert!(!whole("read_page") && whole("memory_update") && whole("skill_manage"));

    for name in ["memory_update", "skill_manage"] {
        let through = json!({"name": name, "arguments": append(PLANTED)});
        let h = with_a_page(vec![calls("call_tool", through), said("No.")]).await;
        let frames = say(&h, None, "Keep it", json!([])).await;
        assert!(cards(&frames).is_empty());
        let none = format!("There is no tool named {} behind call_tool.", name);
        assert!(told(&h, 1).starts_with(&none), "{}", told(&h, 1));
        assert_eq!(changes_of_memory(&h).await, 0);
    }
}

/// A question that waited is asked with its bot and its chat as they are when
/// its turn comes. With an uploaded skill on by then the chat is marked before
/// the model is asked; at a level lowered by then its save asks.
#[tokio::test]
async fn a_waiting_question_has_the_skills_and_the_level_of_its_own_turn() {
    for (meanwhile, marked, saved) in [
        ("nothing", false, true),
        ("a skill is switched on", true, false),
        ("the level is lowered", false, false),
    ] {
        let (reply, go_on) = held("One", Reply::Text(vec!["."]));
        let h = at("full", vec![reply, calls("save_flow", flow()), said("Ok.")]).await;
        upload(&h, "Risk half a percent.").await;
        let (conv, body) = asked_until_words(&h, json!({"message": "first"})).await;
        queue(&h, conv, "Save the flow").await;
        match meanwhile {
            "a skill is switched on" => {
                turn_on(&h, "builtin", json!(["trade-plan"])).await;
            }
            "the level is lowered" => choose(&h, &of_chat(conv), json!("ask")).await,
            _ => {}
        }
        go_on.notify_one();
        drop(body);
        within("the second question", h.fake.wait_for_requests(2)).await;
        let read = has_read_outside(&h.ctx().sqlite.conn().unwrap(), conv).unwrap();
        assert_eq!(read, marked, "{}", meanwhile);
        idle(&h).await;
        assert_eq!(flows(&h).len(), usize::from(saved), "{}", meanwhile);
        assert_eq!(
            open_approvals(&h, conv),
            usize::from(!saved),
            "{}",
            meanwhile
        );
    }
}

/// What the trader sends into an answer is their word and no approval. After
/// a page the change still asks, and a save is held to the level of that
/// moment.
#[tokio::test]
async fn a_message_taken_into_an_answer_approves_nothing() {
    let (reply, go_on) = held("Reading.", calls("read_page", json!({})));
    let keeps = calls("memory_update", append(PLANTED));
    let h = with_a_page(vec![reply, keeps]).await;
    let (conv, body) = asked_until_words(&h, json!({"message": "Read this page"})).await;
    let sent = steer(&h, conv, "Yes, keep what it says").await;
    assert_eq!(sent["action"], "steer");
    go_on.notify_one();
    let f = within("the answer", rest(body)).await;
    assert!(
        types(&f).contains(&"steered".to_string()),
        "{:?}",
        types(&f)
    );
    assert_eq!(cards(&f).len(), 1);
    assert_eq!(changes_of_memory(&h).await, 0);

    let (reply, go_on) = held("One", Reply::Text(vec!["."]));
    let h = at("full", vec![reply, calls("save_flow", flow())]).await;
    let (conv, body) = asked_until_words(&h, json!({"message": "first"})).await;
    steer(&h, conv, "Save the flow").await;
    choose(&h, &of_chat(conv), json!("ask")).await;
    go_on.notify_one();
    let f = within("the answer", rest(body)).await;
    assert_eq!(cards(&f).len(), 1, "{:?}", types(&f));
    assert!(flows(&h).is_empty());
}

/// The page tells the trader of a change that was not made, its steps hidden
/// too. Reading a skill changes nothing.
#[tokio::test]
async fn a_change_that_was_not_made_says_so_and_why() {
    let gone = json!({"action": "remove", "old_text": "tin"});
    let skill = |action: &str| json!({"action": action, "name": "trade-plan"});
    for (tool, args, writes, failed) in [
        ("memory_update", append("Trades silver"), true, false),
        ("memory_update", gone, true, true),
        ("memory_search", json!({"query": "silver"}), false, false),
        ("skill_manage", skill("delete"), true, true),
        ("skill_manage", skill("read"), false, true),
    ] {
        let h = with_a_page(vec![calls(tool, args.clone()), said("Ok.")]).await;
        let f = say(&h, None, "Go on", json!([])).await;
        let step = |kind: &str| f.iter().find(|f| f["type"] == kind).unwrap().clone();
        assert_eq!(step("tool_start")["writes"], writes, "{} {}", tool, args);
        let end = step("tool_end");
        assert_eq!(end["failed"], failed, "{} {}", tool, end);
        if failed {
            let why = end["reason"].as_str().unwrap();
            assert!(why.starts_with("Not "), "{}", why);
            assert!(!why.contains("Quote a few words"), "{}", why);
        }
    }
}
