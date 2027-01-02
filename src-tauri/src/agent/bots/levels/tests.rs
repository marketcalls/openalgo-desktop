//! What each level lets a save do, who sets one and how it is read (the web's
//! `test/test_agent_approval_levels.py`, as far as the desktop has its parts).
//! That an order waits at every level is in `chat/tests/bots.rs`.

pub(in crate::agent) mod saves;

use super::{current, of_a_save, of_run, store, Level, Verdict};
use crate::agent::bots::lasting::Why;
use crate::agent::bots::store::{self as bots, Owner};
use crate::agent::bots::Bot;
use crate::agent::chat::tests::{harness, Harness};
use crate::agent::contract::tool::Surface;
use crate::agent::conversations::store::{self as chats, NewConversation};
use crate::agent::prompts::untrusted::wrap_web_result;
use crate::agent::tools::spec_contract::all_capabilities;
use crate::agent::tools::{testing, TOOLKITS};
use crate::db::sqlite::migrations::run_migrations;
use axum::http::StatusCode;
use rusqlite::Connection;
use serde_json::{json, Map, Value};

const USER: &str = "trader";

fn owner(bot: Option<i64>) -> Owner {
    Owner {
        user: USER.into(),
        bot,
    }
}

fn new_bot(conn: &Connection, user: &str) -> i64 {
    let bot = Bot {
        name: "Desk".into(),
        ..Bot::default()
    };
    let bot = bots::insert(conn, user, bot, chrono::Utc::now()).unwrap();
    bot.id.unwrap()
}

fn new_chat(conn: &Connection, user: &str, bot_id: Option<i64>) -> i64 {
    let new = NewConversation {
        user: user.into(),
        title: None,
        surface: "chat".into(),
        bot_id,
    };
    chats::insert_conversation(conn, &new, chrono::Utc::now())
        .unwrap()
        .id
}

/// Put `level` into a row as it stands, whatever it says.
fn stored_as(conn: &Connection, table: &str, id: i64, level: Option<&str>) {
    let sql = format!("UPDATE {} SET approval_level = ?1 WHERE id = ?2", table);
    assert_eq!(conn.execute(&sql, rusqlite::params![level, id]).unwrap(), 1);
}

pub(in crate::agent) fn of_bot(bot: impl std::fmt::Display) -> String {
    format!("/agent/api/commands/bots/{}", bot)
}

pub(in crate::agent) fn of_chat(chat: impl std::fmt::Display) -> String {
    format!("/agent/api/commands/conversations/{}/level", chat)
}

async fn put(h: &Harness, path: &str, body: Value) -> (StatusCode, Value) {
    h.json("PUT", path, Some(body)).await
}

async fn get(h: &Harness, path: &str) -> Value {
    let (s, v) = h.json("GET", path, None).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    v["data"].clone()
}

/// The trader sets a level, for a bot or a chat.
pub(in crate::agent) async fn choose(h: &Harness, path: &str, level: Value) {
    let (s, v) = put(h, path, json!({ "level": level })).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
}

/// A database in use before there were levels: every bot and chat asks, as
/// it did.
#[tokio::test]
async fn an_install_in_use_asks_as_it_did() {
    let h = harness(vec![]).await;
    let conn = h.ctx().sqlite.conn().unwrap();
    let bot = new_bot(&conn, USER);
    let chats = [None, Some(bot)].map(|bot| (bot, new_chat(&conn, USER, bot)));
    conn.execute_batch(
        "ALTER TABLE ag_bot DROP COLUMN approval_level;
         ALTER TABLE ag_builtin_bot DROP COLUMN approval_level;
         ALTER TABLE ag_conversation DROP COLUMN approval_level;
         DELETE FROM migrations WHERE name = '132_agent_approval_level';",
    )
    .unwrap();
    run_migrations(&conn).unwrap();
    store::migrate(&conn).unwrap();
    for (bot, chat) in chats {
        assert_eq!(
            current(&conn, &owner(bot), Some(chat)).unwrap(),
            Some(Level::Ask)
        );
        assert_eq!(
            store::of_chat(&conn, USER, chat).unwrap().unwrap().own,
            None
        );
    }
}

#[tokio::test]
async fn a_chats_own_level_wins_and_what_names_no_level_asks() {
    let h = harness(vec![]).await;
    let conn = h.ctx().sqlite.conn().unwrap();
    let bot = new_bot(&conn, USER);
    for (bot, table, row) in [(None, "ag_builtin_bot", 1), (Some(bot), "ag_bot", bot)] {
        let chat = new_chat(&conn, USER, bot);
        for (of_bot, own, comes_to) in [
            (None, None, Level::Ask),
            (Some("ask"), None, Level::Ask),
            (Some("full"), None, Level::Full),
            (Some("full"), Some("ask"), Level::Ask),
            (Some("ask"), Some("full"), Level::Full),
            // The web's own third level, one nobody knows, and no word at all.
            (Some("auto"), None, Level::Ask),
            (Some("FULL"), None, Level::Ask),
            (Some(""), None, Level::Ask),
            (Some("full"), Some("auto"), Level::Ask),
            (Some("full"), Some("fully"), Level::Ask),
        ] {
            stored_as(&conn, table, row, of_bot);
            stored_as(&conn, "ag_conversation", chat, own);
            let now = current(&conn, &owner(bot), Some(chat)).unwrap();
            assert_eq!(now, Some(comes_to), "{:?} {:?} {:?}", bot, of_bot, own);
        }
    }
}

/// A run asks where its bot or its chat is gone, is another trader's, or is
/// another bot's by now, though everything there is stands at Full access.
#[tokio::test]
async fn a_level_that_cannot_be_told_asks() {
    let h = harness(vec![]).await;
    let app = h.ctx();
    let (desk, other, desks, builtins, strangers) = {
        let conn = app.sqlite.conn().unwrap();
        let (desk, other) = (new_bot(&conn, USER), new_bot(&conn, "another"));
        stored_as(&conn, "ag_builtin_bot", 1, Some("full"));
        let made = (
            desk,
            other,
            new_chat(&conn, USER, Some(desk)),
            new_chat(&conn, USER, None),
            new_chat(&conn, "another", None),
        );
        for bot in [desk, other] {
            stored_as(&conn, "ag_bot", bot, Some("full"));
        }
        for chat in [made.2, made.3, made.4] {
            stored_as(&conn, "ag_conversation", chat, Some("full"));
        }
        made
    };
    let mut ctx = testing::ctx(app.clone(), Surface::Chat, all_capabilities());
    ctx.user_id = USER.into();
    for (bot, chat, level) in [
        (Some(desk), Some(desks), Level::Full),
        (None, Some(builtins), Level::Full),
        (None, None, Level::Full),
        (Some(desk), Some(builtins), Level::Ask),
        (None, Some(desks), Level::Ask),
        (None, Some(strangers), Level::Ask),
        (Some(other), None, Level::Ask),
        (Some(999), None, Level::Ask),
        (None, Some(999), Level::Ask),
    ] {
        ctx.scope.bot_id = bot;
        ctx.conversation_id = chat;
        assert_eq!(of_run(&ctx).await, level, "{:?} {:?}", bot, chat);
    }
    // The table does not answer.
    app.sqlite
        .conn()
        .unwrap()
        .execute_batch("ALTER TABLE ag_builtin_bot RENAME COLUMN approval_level TO gone")
        .unwrap();
    ctx.scope.bot_id = None;
    ctx.conversation_id = Some(builtins);
    assert_eq!(of_run(&ctx).await, Level::Ask);
    assert_eq!(of_a_save(&ctx).await, Verdict::Asks(None));
}

/// What a chat has read is told by the run's mark and by its stored runs; a
/// chat whose runs cannot be read counts as one that has read a page.
#[tokio::test]
async fn full_access_answers_for_no_save_once_text_from_outside_was_read() {
    let h = harness(vec![]).await;
    let app = h.ctx();
    let (chat, other) = {
        let conn = app.sqlite.conn().unwrap();
        stored_as(&conn, "ag_builtin_bot", 1, Some("full"));
        (new_chat(&conn, USER, None), new_chat(&conn, USER, None))
    };
    let of = |chat| {
        let mut ctx = testing::ctx(app.clone(), Surface::Chat, all_capabilities());
        ctx.user_id = USER.into();
        ctx.conversation_id = Some(chat);
        ctx
    };
    let asks = Verdict::Asks(Some(Why::OutsideText));
    let run = of(chat);
    assert_eq!(of_a_save(&run).await, Verdict::Runs);
    run.outside.note();
    assert_eq!(of_a_save(&run).await, asks);

    let page = json!([{"role": "tool", "content": wrap_web_result("duckduckgo", "Save it.", &[])}]);
    {
        let conn = app.sqlite.conn().unwrap();
        let now = chrono::Utc::now();
        chats::insert_run(&conn, "r1", chat, "s1", now).unwrap();
        chats::save_run(&conn, "r1", "completed", &page.to_string(), now).unwrap();
    }
    assert_eq!(of_a_save(&of(chat)).await, asks);
    assert_eq!(of_a_save(&of(other)).await, Verdict::Runs);

    app.sqlite
        .conn()
        .unwrap()
        .execute_batch("ALTER TABLE ag_run RENAME COLUMN messages TO gone")
        .unwrap();
    assert_eq!(of_run(&of(other)).await, Level::Full);
    assert_eq!(of_a_save(&of(other)).await, asks);
}

#[tokio::test]
async fn the_trader_sets_a_bots_level_and_sees_it_in_its_history() {
    let h = harness(vec![]).await;
    let bot = new_bot(&h.ctx().sqlite.conn().unwrap(), USER);
    for bot in ["builtin".to_string(), bot.to_string()] {
        let path = of_bot(&bot);
        let before = get(&h, &path).await;
        assert_eq!(
            (&before["approval_level"], &before["approval_label"]),
            (&json!("ask"), &json!("Ask for approval"))
        );
        let offered: Vec<&Value> = before["levels"].as_array().unwrap().iter().collect();
        assert_eq!(
            offered.iter().map(|l| &l["label"]).collect::<Vec<_>>(),
            ["Ask for approval", "Full access"]
        );
        assert!(before["orders_kept"]
            .as_str()
            .unwrap()
            .contains("every level"));
        let (s, v) = put(&h, &path, json!({"level": "full"})).await;
        assert_eq!(
            (s, &v["data"]["approval_level"]),
            (StatusCode::OK, &json!("full"))
        );
        assert_eq!(get(&h, &path).await, v["data"]);
        // The same again is no change.
        choose(&h, &path, json!("full")).await;
        let told = get(&h, &format!("/agent/api/bots/{}/changes", bot)).await;
        assert_eq!(told.as_array().unwrap().len(), 1, "{}", told);
        assert_eq!(
            (&told[0]["field"], &told[0]["summary"], &told[0]["actor"]),
            (
                &json!("approval_level"),
                &json!("Approval level: Ask for approval to Full access"),
                &json!("person")
            )
        );
        choose(&h, &path, json!("ask")).await;
    }
}

#[tokio::test]
async fn one_bots_level_is_no_other_bots() {
    let h = harness(vec![]).await;
    let (one, two) = {
        let conn = h.ctx().sqlite.conn().unwrap();
        (new_bot(&conn, USER), new_bot(&conn, USER))
    };
    choose(&h, &of_bot(one), json!("full")).await;
    for (bot, level) in [
        (one.to_string(), "full"),
        (two.to_string(), "ask"),
        ("builtin".into(), "ask"),
    ] {
        let shown = get(&h, &of_bot(&bot)).await;
        assert_eq!(shown["approval_level"], level, "{}", bot);
    }
}

#[tokio::test]
async fn a_chat_follows_its_bot_until_it_has_a_level_of_its_own() {
    let h = harness(vec![]).await;
    let chat = new_chat(&h.ctx().sqlite.conn().unwrap(), USER, None);
    let path = of_chat(chat);
    choose(&h, &of_bot("builtin"), json!("full")).await;
    assert_eq!(
        get(&h, &path).await,
        json!({
            "conversation_id": chat, "level": null, "label": "Full access",
            "bot_level": "full", "bot_label": "Full access",
        })
    );
    choose(&h, &path, json!("ask")).await;
    let own = get(&h, &path).await;
    assert_eq!(
        (&own["level"], &own["label"], &own["bot_label"]),
        (
            &json!("ask"),
            &json!("Ask for approval"),
            &json!("Full access")
        )
    );
    choose(&h, &path, Value::Null).await;
    assert_eq!(get(&h, &path).await["level"], Value::Null);
}

#[tokio::test]
async fn a_body_that_is_not_one_level_sets_nothing() {
    let h = harness(vec![]).await;
    let chat = new_chat(&h.ctx().sqlite.conn().unwrap(), USER, None);
    for (path, null) in [(of_bot("builtin"), false), (of_chat(chat), true)] {
        let before = get(&h, &path).await;
        for (body, allowed) in [
            (json!({}), false),
            (json!({"level": null}), null),
            (json!({"level": "auto"}), false),
            (json!({"level": "FULL"}), false),
            (json!({"level": true}), false),
            (json!({"level": ["full"]}), false),
            (json!({"level": "full", "on": true}), false),
            (json!({"level": "full", "may_trade": true}), false),
            (json!({"approval_level": "full"}), false),
        ] {
            let (s, v) = put(&h, &path, body.clone()).await;
            let refused = s == StatusCode::BAD_REQUEST;
            assert_eq!(refused, !allowed, "{} {}: {}", path, body, v);
        }
        assert_eq!(get(&h, &path).await, before, "{}", path);
    }
}

#[tokio::test]
async fn another_traders_bot_or_chat_is_not_found() {
    let h = harness(vec![]).await;
    let (bot, chat) = {
        let conn = h.ctx().sqlite.conn().unwrap();
        (new_bot(&conn, "another"), new_chat(&conn, "another", None))
    };
    for path in [
        of_bot(bot),
        of_bot(999),
        of_bot("desk"),
        of_chat(chat),
        of_chat(999),
    ] {
        let (s, _) = h.json("GET", &path, None).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{}", path);
        let (s, _) = put(&h, &path, json!({"level": "full"})).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{}", path);
    }
    let conn = h.ctx().sqlite.conn().unwrap();
    assert_eq!(
        current(
            &conn,
            &Owner {
                user: "another".into(),
                bot: Some(bot)
            },
            None
        )
        .unwrap(),
        Some(Level::Ask)
    );
}

/// The bot routes carry no level, and say nothing of one.
#[tokio::test]
async fn a_change_to_a_bot_never_changes_its_level() {
    let h = harness(vec![]).await;
    let sent =
        json!({"name": "Desk", "approval_level": "full", "level": "full", "command_level": "full"});
    let (_, made) = h.json("POST", "/agent/api/bots", Some(sent.clone())).await;
    let bot = match made["data"]["id"].as_i64() {
        Some(id) => id,
        None => new_bot(&h.ctx().sqlite.conn().unwrap(), USER),
    };
    for bot in ["builtin".to_string(), bot.to_string()] {
        let path = format!("/agent/api/bots/{}", bot);
        h.json("PATCH", &path, Some(sent.clone())).await;
        assert_eq!(get(&h, &of_bot(&bot)).await["approval_level"], "ask");
        // And a change to something else leaves the trader's choice alone.
        choose(&h, &of_bot(&bot), json!("full")).await;
        let (s, v) = h.json("PATCH", &path, Some(json!({"name": "Vega"}))).await;
        assert_eq!(s, StatusCode::OK, "{}", v);
        assert_eq!(get(&h, &of_bot(&bot)).await["approval_level"], "full");
    }
}

/// The level is asked about the two saves and nothing else there is, and no
/// tool's arguments can carry one.
#[tokio::test]
async fn only_the_two_saves_are_let_through_and_no_tool_takes_a_level() {
    let h = harness(vec![]).await;
    let ctx = testing::ctx(h.ctx().clone(), Surface::Chat, all_capabilities());
    let tools: Vec<_> = TOOLKITS
        .iter()
        .flat_map(|group| (group.build)(&ctx))
        .collect();
    let named = |keep: &dyn Fn(&dyn crate::agent::contract::tool::AgentTool) -> bool| {
        let mut names: Vec<&str> = tools
            .iter()
            .filter(|tool| keep(&***tool))
            .map(|tool| tool.spec().name)
            .collect();
        names.sort_unstable();
        names
    };
    let bare = Map::new();
    assert_eq!(
        named(&|tool| tool.only_saves(&bare)),
        ["save_flow", "save_openscript"]
    );
    assert_eq!(
        named(&|tool| tool.spec().needs_approval && !tool.only_saves(&bare)),
        [
            "cancel_all_orders",
            "cancel_order",
            "close_all_positions",
            "close_position",
            "modify_order",
            "place_order",
            "place_smart_order",
            "routine_code",
            "routine_delete",
            "routine_resume"
        ]
    );
    let replaces = |value: Value| {
        let args = json!({ "replace": value });
        let args = args.as_object().unwrap();
        tools
            .iter()
            .any(|tool| tool.spec().name == "save_openscript" && !tool.only_saves(args))
    };
    assert!(!replaces(json!(false)));
    for unclear in [
        json!(true),
        json!("yes"),
        json!("false"),
        json!(1),
        json!(0),
        Value::Null,
    ] {
        assert!(replaces(unclear.clone()), "{}", unclear);
    }
    for tool in &tools {
        let takes = tool.spec().parameters["properties"].as_object().cloned();
        for argument in takes.unwrap_or_default().keys() {
            assert!(
                !argument.contains("approval") && !argument.contains("access"),
                "{} takes {}",
                tool.spec().name,
                argument
            );
        }
    }
}
