//! The web's `test/test_agent_bots.py`, `test_agent_builtin_bot.py` and
//! `test_agent_bot_history.py`, as far as the desktop has their parts: the
//! update of a database in use, the store, what a request may set, and the
//! history. What a bot changes in an answer is in `chat/tests/bots.rs`.

use super::checks::{self, Known};
use super::{history, store, Bot, BUILTIN_NAME};
use crate::agent::conversations::store::{self as chats, NewConversation};
use crate::agent::inbox::store::{self as items, Kind, NewItem};
use crate::agent::models::store::{self as models, NewModel};
use crate::db::sqlite::migrations::run_migrations;
use crate::db::sqlite::SqliteDb;
use chrono::{DateTime, Duration, TimeZone, Utc};
use rusqlite::Connection;
use serde_json::{json, Map, Value};

/// Shared with the tests of what a bot keeps.
pub(in crate::agent) mod page;
mod routes;

const USER: &str = "trader";

/// A database with every migration.
fn db() -> (tempfile::TempDir, SqliteDb) {
    let dir = tempfile::tempdir().unwrap();
    let db = SqliteDb::new(&dir.path().join("openalgo.db")).unwrap();
    (dir, db)
}

fn at(second: i64) -> DateTime<Utc> {
    let start = Utc.with_ymd_and_hms(2026, 10, 9, 4, 30, 0).unwrap();
    start + Duration::seconds(second)
}

fn fields(v: Value) -> Map<String, Value> {
    v.as_object().unwrap().clone()
}

fn known() -> Known {
    Known {
        toolkits: vec!["account".into(), "market".into()],
        connectors: vec!["acme".into()],
    }
}

/// A stored bot called `name`.
fn bot(conn: &Connection, name: &str) -> Bot {
    let bot = Bot {
        name: name.into(),
        ..Bot::blank()
    };
    store::insert(conn, USER, bot, at(0)).unwrap()
}

/// A bot with `values` set as a request sets them.
fn with(conn: &Connection, bot: &Bot, values: Value) -> Result<Bot, String> {
    let mut changed = bot.clone();
    checks::set(conn, &mut changed, &fields(values), &known())
        .unwrap()
        .map(|()| changed)
}

fn model(conn: &Connection, name: &str, enabled: bool) -> i64 {
    let new = NewModel {
        provider_kind: "openai".into(),
        model_name: name.into(),
        display_name: name.into(),
        default_reasoning_effort: "off".into(),
        enabled: Some(enabled),
        ..Default::default()
    };
    models::create(conn, &new, at(0)).unwrap().id
}

fn chat_of(conn: &Connection, bot_id: Option<i64>) -> i64 {
    let new = NewConversation {
        user: USER.into(),
        title: Some("Kept".into()),
        surface: "chat".into(),
        bot_id,
    };
    chats::insert_conversation(conn, &new, at(0)).unwrap().id
}

/// Every row of a table as text, in order.
pub(super) fn rows(conn: &Connection, table: &str) -> Vec<String> {
    let mut st = conn
        .prepare(&format!("SELECT * FROM {} ORDER BY 1", table))
        .unwrap();
    let width = st.column_count();
    st.query_map([], |r| {
        let cells: Result<Vec<String>, _> = (0..width)
            .map(|n| {
                r.get::<_, rusqlite::types::Value>(n)
                    .map(|v| format!("{:?}", v))
            })
            .collect();
        cells.map(|c| c.join("|"))
    })
    .unwrap()
    .collect::<Result<_, _>>()
    .unwrap()
}

/// Migration 127 on a database in use: every setting of the Agent's, its
/// chats, models and spending stay as they were, and the built-in bot
/// starts as the Agent has answered until now.
#[test]
fn the_update_keeps_everything_the_trader_has_set() {
    let (_dir, db) = db();
    let conn = db.conn().unwrap();
    conn.execute_batch(
        "DROP TABLE ag_bot; DROP TABLE ag_builtin_bot; DROP TABLE ag_bot_change;
         DELETE FROM migrations WHERE name = '127_agent_bots';
         INSERT OR REPLACE INTO ag_setting (key, value) VALUES
             ('trading_enabled', 'true'), ('require_analyzer_mode', 'true'),
             ('max_order_quantity', '25'), ('max_order_value', '40000.00'),
             ('symbol_blocklist', '[\"SBIN\"]'), ('kill_switch', 'true'),
             ('default_reasoning_effort', 'high'), ('system_prompt', 'ANSWER IN HINDI.');",
    )
    .unwrap();
    model(&conn, "gpt-own", true);
    let chat = chat_of(&conn, None);
    chats::add_message(&conn, chat, "user", "hi", None, None, at(1)).unwrap();
    conn.execute(
        "INSERT INTO ag_usage (ts, kind, billing, conversation_id, user_id) VALUES ('t', 'turn', 'metered', ?1, ?2)",
        rusqlite::params![chat, USER],
    )
    .unwrap();
    const KEPT: [&str; 5] = [
        "ag_setting",
        "ag_conversation",
        "ag_message",
        "ag_provider_model",
        "ag_usage",
    ];
    let before = KEPT.map(|t| rows(&conn, t));
    assert!(before.iter().all(|rows| !rows.is_empty()));
    run_migrations(&conn).unwrap();
    assert_eq!(KEPT.map(|t| rows(&conn, t)), before);

    let builtin = store::get(&conn, None, USER).unwrap().unwrap();
    let expected = Bot {
        name: BUILTIN_NAME.into(),
        color: Some("green".into()),
        shape: Some("hexagon".into()),
        may_trade: true,
        automations_on: true,
        created_at: builtin.created_at.clone(),
        updated_at: builtin.updated_at.clone(),
        ..Bot::default()
    };
    assert_eq!(builtin, expected);
    assert!(builtin.to_json()["created_at"]
        .as_str()
        .is_some_and(|t| DateTime::parse_from_rfc3339(t).is_ok()));
    assert_eq!(builtin.section(), None, "its prompt reads as before");
    assert!(store::list(&conn, USER).unwrap().is_empty());

    // Run again over bots the trader has: nothing is put back.
    let mine = bot(&conn, "Desk");
    let named = Bot {
        name: "Vega".into(),
        may_trade: false,
        ..builtin
    };
    store::save(&conn, USER, named, at(2)).unwrap();
    store::migrate(&conn).unwrap();
    let after = store::get(&conn, None, USER).unwrap().unwrap();
    assert_eq!((after.name.as_str(), after.may_trade), ("Vega", false));
    assert_eq!(store::list(&conn, USER).unwrap(), [mine]);
}

#[test]
fn a_bot_reads_back_as_it_was_stored() {
    let (_dir, db) = db();
    let conn = db.conn().unwrap();
    let own = model(&conn, "gpt-own", true);
    let set = json!({
        "name": "  Desk ", "description": "Watches SBIN", "instructions": "Be brief.",
        "color": "blue", "face_color": "black", "shape": "star", "model_id": own,
        "reasoning_effort": "low", "toolkits": ["market", "account", "market"],
        "connectors": [], "may_trade": true, "paper": true, "archived": true, "position": 3,
    });
    let made = with(&conn, &Bot::blank(), set).unwrap();
    let made = store::insert(&conn, USER, made, at(0)).unwrap();
    assert_eq!(
        store::get(&conn, made.id, USER).unwrap(),
        Some(made.clone())
    );
    let read = made.to_json();
    for (field, value) in [
        ("name", json!("Desk")),
        ("toolkits", json!(["account", "market"])),
        ("connectors", json!([])),
        ("model_id", json!(own)),
        ("may_trade", json!(true)),
        ("paper", json!(true)),
        ("archived", json!(true)),
        ("position", json!(3)),
        ("skills", Value::Null),
        ("automations_on", json!(true)),
        ("created_at", json!("2026-10-09T04:30:00+00:00")),
    ] {
        assert_eq!(read[field], value, "{}", field);
    }
    // Another user's id names nothing.
    assert_eq!(store::get(&conn, made.id, "other").unwrap(), None);
    // Every field goes back to unset, and a save moves only its own row.
    let other = bot(&conn, "Other");
    let cleared = with(
        &conn,
        &made,
        json!({"description": " ", "instructions": null, "color": "", "face_color": null,
            "shape": null, "model_id": null, "reasoning_effort": null, "toolkits": null,
            "connectors": null, "may_trade": false, "paper": false, "archived": false}),
    )
    .unwrap();
    let saved = store::save(&conn, USER, cleared, at(9)).unwrap();
    let blank = Bot {
        id: made.id,
        name: "Desk".into(),
        position: 3,
        created_at: made.created_at.clone(),
        updated_at: saved.updated_at.clone(),
        ..Bot::blank()
    };
    assert_eq!(saved, blank);
    assert_eq!(store::list(&conn, USER).unwrap(), [other, blank]);
}

#[test]
fn a_new_bot_may_not_trade() {
    let (_dir, db) = db();
    let conn = db.conn().unwrap();
    let made = with(&conn, &Bot::blank(), json!({"name": "Desk"})).unwrap();
    let made = store::insert(&conn, USER, made, at(0)).unwrap();
    assert!(!made.may_trade && !made.sandbox && !made.archived);
    // Nor does a row written without a word about it.
    conn.execute(
        "INSERT INTO ag_bot (user_id, name, created_at, updated_at) VALUES (?1, 'Bare', 't', 't')",
        [USER],
    )
    .unwrap();
    let bots = store::list(&conn, USER).unwrap();
    assert_eq!(bots.len(), 2);
    assert!(bots.iter().all(|b| !b.may_trade));
}

/// Read as "none chosen", a list that is not one would give the bot every
/// toolkit and connector.
#[test]
fn a_list_that_cannot_be_read_is_an_error_and_never_every_tool() {
    let (_dir, db) = db();
    let conn = db.conn().unwrap();
    let id = bot(&conn, "Desk").id;
    for column in ["toolkits", "connectors"] {
        for broken in ["", "market", "{}", "[1]"] {
            for (table, of) in [("ag_bot", id), ("ag_builtin_bot", None)] {
                let set = format!("UPDATE {} SET {} = ?1", table, column);
                conn.execute(&set, [Some(broken)]).unwrap();
                assert!(
                    store::get(&conn, of, USER).is_err(),
                    "{} {}",
                    column,
                    broken
                );
                conn.execute(&set, [None::<&str>]).unwrap();
            }
        }
    }
    assert!(store::get(&conn, id, USER).is_ok());
}

/// The web's sentences.
#[test]
fn what_a_request_may_not_set_is_refused_and_nothing_else_changes() {
    let (_dir, db) = db();
    let conn = db.conn().unwrap();
    let off = model(&conn, "gpt-off", false);
    let desk = bot(&conn, "Desk");
    for (values, why) in [
        (json!({"name": " "}), "name is required"),
        (
            json!({"name": "x".repeat(81)}),
            "name is longer than 80 characters",
        ),
        (
            json!({"description": "x".repeat(301)}),
            "description is longer than 300 characters",
        ),
        (
            json!({"instructions": "x".repeat(6001)}),
            "instructions is longer than 6000 characters",
        ),
        (
            json!({"color": "x".repeat(21)}),
            "color is longer than 20 characters",
        ),
        (
            json!({"face_color": "red"}),
            "face_color must be one of white, black, or null",
        ),
        (
            json!({"shape": "cube"}),
            "shape must be one of candle, circle, squircle, capsule, blob, egg, drop, cloud, ghost, shield, hexagon, diamond, star, or null",
        ),
        (
            json!({"reasoning_effort": "max"}),
            "reasoning_effort must be one of off, low, medium, high, or null",
        ),
        (
            json!({"toolkits": "market"}),
            "toolkits must be a list of names, or null for all of them",
        ),
        (
            json!({"toolkits": ["market", 1]}),
            "toolkits must be a list of names, or null for all of them",
        ),
        (
            json!({"toolkits": ["orders", "market", "chart"]}),
            "toolkits names what does not exist: chart, orders",
        ),
        (
            json!({"connectors": ["gone"]}),
            "connectors names what does not exist: gone",
        ),
        (
            json!({"skills": "openscript"}),
            "skills must be a list of skill names",
        ),
        (
            json!({"skills": ["openscript", 1]}),
            "skills must be a list of skill names",
        ),
        (
            json!({"skills": ["x", "openscript", "a"]}),
            "skills names what does not exist: a, x",
        ),
        (json!({"may_trade": 1}), "may_trade must be true or false"),
        (json!({"may_trade": "true"}), "may_trade must be true or false"),
        (json!({"paper": null}), "paper must be true or false"),
        (json!({"archived": "no"}), "archived must be true or false"),
        (json!({"position": 1.5}), "position must be a whole number"),
        (json!({"position": true}), "position must be a whole number"),
        (
            json!({"model_id": "1"}),
            "model_id must be a model's id, or null for the default model",
        ),
        (json!({"model_id": 999}), "model_id names no enabled model"),
        (json!({"model_id": off}), "model_id names no enabled model"),
    ] {
        assert_eq!(with(&conn, &desk, values.clone()), Err(why.into()), "{}", values);
    }
    // At the limit, and what the page may not say here is left alone.
    let long = "é".repeat(80);
    let set = with(
        &conn,
        &desk,
        json!({"name": long, "id": 7, "automations_on": false, "user_id": "other"}),
    );
    assert_eq!(set, Ok(Bot { name: long, ..desk }));
}

#[test]
fn deleting_a_bot_leaves_its_chats_and_their_spending_with_the_builtin_bot() {
    let (_dir, db) = db();
    let conn = db.conn().unwrap();
    let (desk, other) = (bot(&conn, "Desk"), bot(&conn, "Other"));
    let chats: Vec<i64> = [desk.id, other.id]
        .iter()
        .map(|id| {
            let chat = chat_of(&conn, *id);
            conn.execute(
                "INSERT INTO ag_usage (ts, kind, billing, conversation_id, user_id, bot_id)
                 VALUES ('t', 'turn', 'metered', ?1, ?2, ?3)",
                rusqlite::params![chat, USER, id],
            )
            .unwrap();
            chat
        })
        .collect();
    let renamed = Bot {
        name: "New".into(),
        ..desk.clone()
    };
    let told = history::changes(&conn, &desk, &renamed);
    store::record(&conn, USER, desk.id, &told, at(1)).unwrap();
    store::record(&conn, USER, other.id, &told, at(1)).unwrap();
    let desk = desk.id.unwrap();
    let delete = |user| store::delete(&conn, desk, user, at(2)).unwrap();
    assert_eq!(delete("other"), None);
    assert_eq!(delete(USER), Some(Vec::new()), "nothing waited");
    assert_eq!(delete(USER), None);
    for table in ["ag_conversation", "ag_usage"] {
        let of: Vec<Option<i64>> = conn
            .prepare(&format!("SELECT bot_id FROM {} ORDER BY id", table))
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(of, [None, other.id], "{}", table);
    }
    assert!(chats::get_conversation(&conn, chats[0], USER)
        .unwrap()
        .is_some());
    assert!(store::changes(&conn, USER, Some(desk)).unwrap().is_empty());
    assert_eq!(store::changes(&conn, USER, other.id).unwrap().len(), 1);
    // The number of a deleted bot is never another's.
    let last = other.id.unwrap();
    assert!(store::delete(&conn, last, USER, at(2)).unwrap().is_some());
    assert!(bot(&conn, "Next").id.unwrap() > last);
}

/// The web's `delete_bot`: what a bot asked is not answered by the built-in
/// one, and another bot's question stays.
#[test]
fn what_a_deleted_bot_asked_leaves_the_inbox() {
    let (_dir, db) = db();
    let conn = db.conn().unwrap();
    let (desk, other) = (bot(&conn, "Desk").id, bot(&conn, "Other").id);
    let asks = |of: Option<i64>, in_a_chat: bool| {
        let chat = in_a_chat.then(|| chat_of(&conn, of));
        let item = NewItem {
            conversation: chat,
            bot_id: of,
            ..NewItem::new(USER, Kind::Question, "chat", "SBIN", "Buy it?")
        };
        items::open(&conn, &item, at(1)).unwrap().unwrap()
    };
    let gone = [asks(desk, true), asks(desk, false)];
    let kept = [asks(other, true), asks(other, false), asks(None, true)];
    store::delete(&conn, desk.unwrap(), USER, at(2)).unwrap();
    let waits = items::waiting(&conn, USER, at(2)).unwrap().rows;
    let waits: Vec<i64> = waits.iter().rev().map(|item| item.id).collect();
    assert_eq!(waits, kept);
    for id in gone {
        let item = items::of_user(&conn, USER, id, at(2)).unwrap();
        assert_eq!(item.unwrap().outcome.as_deref(), Some(store::DELETED));
    }
}

#[test]
fn a_deleted_model_is_no_bots_choice_any_more() {
    let (_dir, db) = db();
    let conn = db.conn().unwrap();
    let (gone, kept) = (model(&conn, "gone", true), model(&conn, "kept", true));
    let of = |id| json!({ "model_id": id });
    let builtin = store::get(&conn, None, USER).unwrap().unwrap();
    let builtin = with(&conn, &builtin, of(gone)).unwrap();
    store::save(&conn, USER, builtin, at(1)).unwrap();
    let mut ids = Vec::new();
    for chosen in [gone, kept] {
        let b = with(&conn, &bot(&conn, "Desk"), of(chosen)).unwrap();
        ids.push(store::save(&conn, USER, b, at(1)).unwrap().id);
    }
    models::delete(&conn, gone, at(2)).unwrap();
    let chosen = |id| store::get(&conn, id, USER).unwrap().unwrap().model_id;
    assert_eq!(
        (chosen(None), chosen(ids[0]), chosen(ids[1])),
        (None, None, Some(kept))
    );
}

#[test]
fn the_history_says_what_each_save_changed_and_who() {
    let (_dir, db) = db();
    let conn = db.conn().unwrap();
    let own = model(&conn, "GPT Own", true);
    let desk = bot(&conn, "Desk");
    let saved = with(
        &conn,
        &desk,
        json!({
            "name": "Night  desk", "instructions": "y".repeat(1200), "model_id": own,
            "toolkits": [], "may_trade": true, "paper": true, "archived": true, "position": 4,
        }),
    )
    .unwrap();
    let told = history::changes(&conn, &desk, &saved);
    let read: Vec<(&str, &str)> = told.iter().map(|c| (c.field, c.summary.as_str())).collect();
    assert_eq!(
        read,
        [
            ("name", "Name: \"Desk\" to \"Night desk\""),
            ("instructions", "Instructions: 0 to 1,200 characters"),
            ("model_id", "Model: the default model to GPT Own"),
            ("toolkits", "Tools: all to none"),
            ("may_trade", "Trading: off to on"),
            ("paper", "Trade in the sandbox: off to on"),
            ("archived", "Archived"),
        ],
        "its place in the sidebar is not a change of the bot"
    );
    store::record(&conn, USER, desk.id, &told, at(1)).unwrap();
    let back = with(
        &conn,
        &saved,
        json!({"archived": false, "instructions": ""}),
    )
    .unwrap();
    let told = history::changes(&conn, &saved, &back);
    store::record(&conn, USER, desk.id, &told, at(2)).unwrap();
    // The newest save first, each in the editor's order, by the trader.
    let all = store::changes(&conn, USER, desk.id).unwrap();
    let order: Vec<&str> = all.iter().map(|c| c["field"].as_str().unwrap()).collect();
    assert_eq!(order[..3], ["instructions", "archived", "name"]);
    assert!(all.iter().all(|c| c["actor"] == "person"));
    assert_eq!(all[1]["summary"], "Restored");
    assert_eq!(all[0]["at"], "2026-10-09T04:30:02+00:00");
    // The earlier instructions, whole, to put back.
    assert_eq!(
        (&all[0]["before"], &all[0]["restorable"]),
        (&json!("y".repeat(1200)), &json!(true))
    );
    // The built-in bot has a history of its own.
    assert!(store::changes(&conn, USER, None).unwrap().is_empty());
    assert!(history::changes(&conn, &back, &back).is_empty());
}

/// Instructions a key was written into are shown with the key masked, and
/// are not offered back: the editor would save the mask in its place.
#[test]
fn a_key_in_the_instructions_is_masked_and_that_version_is_not_offered_back() {
    let (_dir, db) = db();
    let conn = db.conn().unwrap();
    // Put together here so that no scanner reads it as a key.
    let secret = ["sk", "ABCDEFGHIJKLMNOPQRST"].join("-");
    let desk = Bot {
        instructions: Some(format!("Use {} for it.", secret)),
        ..bot(&conn, "Desk")
    };
    let after = with(
        &conn,
        &desk,
        json!({"instructions": format!("No {}", secret)}),
    )
    .unwrap();
    let told = history::changes(&conn, &desk, &after);
    store::record(&conn, USER, desk.id, &told, at(1)).unwrap();
    let stored = rows(&conn, "ag_bot_change").join("\n");
    assert!(
        stored.contains("for it.") && !stored.contains(&secret),
        "{}",
        stored
    );
    let read = store::changes(&conn, USER, desk.id).unwrap();
    assert_eq!(read[0]["restorable"], false);
}

#[test]
fn the_newest_two_hundred_changes_are_kept_and_fifty_shown() {
    let (_dir, db) = db();
    let conn = db.conn().unwrap();
    let (desk, other) = (bot(&conn, "0"), bot(&conn, "Other"));
    let mut before = desk.clone();
    for n in 1..=205 {
        let after = Bot {
            name: n.to_string(),
            ..before.clone()
        };
        let told = history::changes(&conn, &before, &after);
        store::record(&conn, USER, desk.id, &told, at(n)).unwrap();
        if n == 1 {
            store::record(&conn, USER, other.id, &told, at(n)).unwrap();
        }
        before = after;
    }
    assert_eq!(rows(&conn, "ag_bot_change").len(), 201);
    let shown = store::changes(&conn, USER, desk.id).unwrap();
    assert_eq!(shown.len(), 50);
    assert_eq!(shown[0]["after"], "\"205\"");
    assert_eq!(store::changes(&conn, USER, other.id).unwrap().len(), 1);
}

/// The section names the bot, its job and its instructions; the built-in
/// bot has one from its first own word.
#[test]
fn the_prompt_section_is_what_the_trader_wrote() {
    let text = |b: &Bot| b.section().map(|s| (s.title.clone(), s.body.clone()));
    let builtin = Bot {
        name: BUILTIN_NAME.into(),
        ..Bot::blank()
    };
    assert_eq!(text(&builtin), None);
    let own = Bot {
        id: Some(4),
        ..builtin.clone()
    };
    assert_eq!(
        text(&own),
        Some(("YOU ARE OPENALGO".into(), "Your name is OpenAlgo.".into()))
    );
    for told in [
        Bot {
            name: "Vega".into(),
            ..builtin.clone()
        },
        Bot {
            description: Some("Watches SBIN".into()),
            ..builtin.clone()
        },
        Bot {
            instructions: Some("Be brief.".into()),
            ..builtin
        },
    ] {
        assert!(told.section().is_some(), "{:?}", told);
    }
}
