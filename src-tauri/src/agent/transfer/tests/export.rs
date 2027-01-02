//! The file an export writes, beside the one the web's exporter wrote from
//! the same agent.

use super::*;
use crate::agent::also_send::SetWith;
use crate::agent::bots::learned_skills::{store as skills, Rules};
use crate::agent::bots::memory::store::{self as notes, Actor, Change};
use crate::agent::chatgpt::custody::Began;
use crate::agent::conversations::store as chats;
use crate::agent::mcp::permissions::{Permission, Permissions};
use crate::agent::mcp::store::{self as connectors, AuthMethod, Draft, Tested};
use crate::agent::models::secrets;
use crate::agent::routines::checks::asked;
use crate::agent::routines::service as routines;
use crate::agent::safety::audit::{self, Entry, Phase};
use crate::agent::settings::store::write_all;
use crate::agent::skills::{store as packs, uploads};
use crate::agent::watches::level::Level;
use crate::agent::watches::store::{self as watches, NewWatch, Target};
use chrono::{DateTime, TimeZone, Utc};
use std::collections::BTreeMap;

/// The saved key the made-up trader typed into a chat.
const SAVED_KEY: &str = "planted-vault-value-3344";
const SKILL: &str = "---\nname: swing-scan\ndescription: Use when scanning for swings\n---\n\nHigher lows. See levels.md.\n";
const LEVELS: &str = "# Levels\n\nMark yesterday's high and low.\n";
const LOOKS_LIKE_A_KEY: &str = "0123456789abcdef0123456789abcdef01234567";

/// 1 July 2026, 04:30 UTC and `seconds`.
pub(super) fn at(seconds: u32, micros: u32) -> DateTime<Utc> {
    let day = Utc.with_ymd_and_hms(2026, 7, 1, 4, 30, 0).unwrap();
    day + chrono::Duration::seconds(seconds.into()) + chrono::Duration::microseconds(micros.into())
}

pub(super) fn by(actor: Actor, summary: &str) -> Change {
    Change {
        actor,
        summary: summary.into(),
        conversation_id: None,
    }
}

pub(super) fn remembers(h: &Harness, bot: Option<i64>, state: State) {
    let conn = h.ctx().sqlite.conn().unwrap();
    let change = by(Actor::Person, "Edited by you");
    notes::write(&conn, &of(bot), &state, &change, at(17, 0)).unwrap();
}

fn learns(h: &Harness, bot: Option<i64>, name: &str, body: &str, earlier: i64) {
    let rules = Rules {
        description: "Use when planning a trade".into(),
        body: body.into(),
    };
    let change = match earlier {
        0 => by(Actor::Person, "Written by you"),
        _ => by(Actor::Bot, "Added the stop"),
    };
    let conn = h.ctx().sqlite.conn().unwrap();
    skills::write(
        &conn,
        &of(bot),
        name,
        Some(&rules),
        earlier,
        &change,
        at(17, 0),
    )
    .unwrap();
}

pub(super) fn chat(
    h: &Harness,
    bot: Option<i64>,
    title: &str,
    said: [(&str, &str, Option<Value>); 2],
) -> i64 {
    let new = chats::NewConversation {
        user: USER.into(),
        title: Some(title.into()),
        surface: "chat".into(),
        bot_id: bot,
    };
    let conn = h.ctx().sqlite.conn().unwrap();
    let id = chats::insert_conversation(&conn, &new, at(15, 250_000))
        .unwrap()
        .id;
    for (role, text, tools) in said {
        let now = at(16, 0);
        chats::add_message(&conn, id, role, text, tools.as_ref(), None, now).unwrap();
    }
    id
}

fn connector(h: &Harness, key: &str, title: &str, url: &str, signs_in: bool) {
    let header = (
        "Authorization".to_string(),
        "Bearer planted-header-77aa".into(),
    );
    let draft = Draft {
        key: key.into(),
        title: title.into(),
        url: url.into(),
        description: "Prices and news".into(),
        use_for: "Use for news of a company".into(),
        headers: signs_in.then_some(header).into_iter().collect(),
        auth_method: if signs_in {
            AuthMethod::Header
        } else {
            AuthMethod::None
        },
        sign_in: None,
    };
    connectors::create(h.ctx(), Began::now(h.ctx()), &draft, &Tested::default()).unwrap();
    if !signs_in {
        connectors::set_enabled(h.ctx(), key, false).unwrap();
    }
}

/// A call of the bot's answers, a minute after the one before.
pub(super) fn called(h: &Harness, minute: u32, chat: i64, entry: Entry) {
    let back = h.ctx().now();
    h.t.clock
        .set(at(0, 0) + chrono::Duration::minutes(minute.into()));
    let entry = Entry {
        conversation_id: Some(chat),
        sandbox_only: Some(true),
        ..entry
    };
    audit::write(h.ctx(), entry).unwrap();
    h.t.clock.set(back);
}

/// The agent the web's file was made from, in this app's store.
fn seeded(h: &Harness) -> i64 {
    let app = h.ctx();
    let conn = app.sqlite.conn().unwrap();
    secrets::set(&conn, &app.security, "provider:openai", SAVED_KEY).unwrap();
    connector(
        h,
        "alpha",
        "Alpha data",
        "https://mcp.example.com/sse?api_key=planted-url-key-5566&region=in",
        true,
    );
    connector(
        h,
        "beta_news",
        "Beta news",
        "https://news.example.com/mcp",
        false,
    );
    let pack = BTreeMap::from([
        ("SKILL.md".to_string(), SKILL.as_bytes().to_vec()),
        ("levels.md".to_string(), LEVELS.as_bytes().to_vec()),
    ]);
    let pack = uploads::checked_files(pack, str::to_string).unwrap();
    assert!(packs::add(&conn, &pack, app.now()).unwrap());
    let look = Bot {
        description: Some("Weekly options".into()),
        color: Some("teal".into()),
        face_color: Some("black".into()),
        shape: Some("hexagon".into()),
        automations_on: true,
        ..Bot::default()
    };
    let desk = Bot {
        name: "Options desk".into(),
        instructions: Some(format!(
            "Keep answers short.\nMy key is {}.",
            LOOKS_LIKE_A_KEY
        )),
        toolkits: Some(vec!["market".into()]),
        connectors: Some(vec!["alpha".into()]),
        skills: Some(vec!["swing-scan".into()]),
        may_trade: true,
        sandbox: true,
        ..look.clone()
    };
    let plain = Bot {
        name: "Research".into(),
        description: Some("Reads, never trades “anything”".into()),
        ..look
    };
    let desk = bots::insert(&conn, USER, desk, app.now()).unwrap().id;
    bots::insert(&conn, USER, plain, app.now()).unwrap();
    write_all(&conn, &[("max_order_value", "50000.00".into())]).unwrap();
    drop(conn);
    remembers(
        h,
        desk,
        State {
            notes: [
                "- 2026-06-01 · from chat \"Morning\" · prefers weekly expiries",
                "- 2026-06-02 · keeps the stop at 1% of capital · until 2099-01-01",
                "Always answer in English",
                "- 2020-11-01 · trades BANKNIFTY on Thursdays · until 2020-11-02",
                "- ~~2020-11-03 · risks 2% a trade~~ · superseded 2020-11-04",
                "- 2026-06-03 · my account number ends 4411",
            ]
            .join("\n"),
            archive: "- 2020-10-01 · liked FINNIFTY once · moved 2020-11-01".into(),
            forgotten: "account number".into(),
            revision: 0,
        },
    );
    remembers(
        h,
        None,
        State {
            notes: "- 2026-06-04 · trades NIFTY only".into(),
            ..State::default()
        },
    );
    learns(h, desk, "trade-plan", "- Size first", 0);
    learns(h, desk, "trade-plan", "- Size first\n- Then the stop", 1);
    learns(h, None, "morning-scan", "- Scan the gainers", 0);
    let step = json!([{
        "id": "c1", "name": "get_quote",
        "args": {"api_key": "planted-tool-arg-1212", "symbol": "NIFTY"},
        "ok": true, "result": {"ltp": 24500.05},
        // The page of a connector's it came with, which no file carries.
        "app": {"server": "alpha", "tool": "get_quote", "page": "a".repeat(64), "call": "b".repeat(64)},
    }]);
    let typed = format!("My saved key is {}. Weekly or monthly?", SAVED_KEY);
    let morning = chat(
        h,
        desk,
        "Morning",
        [
            ("user", &typed, None),
            ("assistant", "Noted, weekly expiries.", Some(step)),
        ],
    );
    chat(
        h,
        None,
        "First look",
        [
            ("user", "What moved today?", None),
            ("assistant", "Banks led — see the gainers.", None),
        ],
    );
    called(
        h,
        1,
        morning,
        Entry {
            args: Some(json!({
                "action": "BUY", "quantity": 75, "symbol": "NIFTY28JUL26FUT", "exchange": "NFO",
                "product": "NRML", "pricetype": "MARKET",
            })),
            ok: Some(true),
            order_ids: Some(vec!["2607010001".into()]),
            ..Entry::new(Phase::Result, "place_order")
        },
    );
    called(
        h,
        2,
        morning,
        Entry {
            args: Some(json!({"order_id": "2607010001"})),
            ok: Some(false),
            ..Entry::new(Phase::Result, "cancel_order")
        },
    );
    automated(h, desk);
    desk.unwrap()
}

/// Its automation, and its watch for a price.
fn automated(h: &Harness, bot: Option<i64>) {
    let conn = h.ctx().sqlite.conn().unwrap();
    let values = json!({"name": "Open check", "task": "Check the open",
                        "schedule": "weekdays at 09:20"});
    // Made now: the clock runs a time that came while OpenAlgo was closed,
    // and the run opens a chat that the web's file has not.
    let made = routines::make(&conn, &of(bot), &asked(values), h.ctx().now());
    made.unwrap().unwrap();
    let new = NewWatch {
        user: USER,
        bot,
        conversation: main_chat_of(&conn, bot),
        symbol: "NIFTY",
        exchange: "NSE",
        target: &Target::Price(Level {
            above: true,
            price: 24_500.0,
        }),
        note: "Tell me",
        price: None,
        // Still to come: the clock ends one whose time is over.
        expires_at: h.ctx().now() + chrono::Duration::hours(1),
        set_with: &SetWith::default(),
        outside: false,
    };
    watches::add(&conn, &new, at(16, 0)).unwrap().unwrap();
}

/// The chat the web's file has of a bot.
fn main_chat_of(conn: &rusqlite::Connection, bot: Option<i64>) -> i64 {
    let sql = "SELECT MIN(id) FROM ag_conversation WHERE bot_id IS ?";
    conn.query_row(sql, [bot], |r| r.get(0)).unwrap()
}

/// A skill's history with the rules before and after each change read from
/// their JSON text: the web sorts its fields, the desktop does not.
fn told(mut skills: Value) -> Value {
    for skill in skills.as_array_mut().unwrap() {
        for change in skill["history"].as_array_mut().unwrap() {
            for version in ["before", "after"] {
                let read = change[version]
                    .as_str()
                    .map(|t| serde_json::from_str(t).unwrap());
                change[version] = read.unwrap_or(Value::Null);
            }
        }
    }
    skills
}

/// A journal with the arguments of each call as sorted words.
fn in_words(mut journal: Value) -> Value {
    for call in journal["calls"].as_array_mut().unwrap() {
        let mut words: Vec<&str> = call["line"].as_str().unwrap().split(' ').collect();
        words.sort_unstable();
        call["line"] = json!(words);
    }
    journal
}

#[tokio::test]
async fn a_file_is_written_as_the_web_writes_it() {
    let h = desk().await;
    seeded(&h);
    let (headers, ours) = exported(&h, "?chats=1").await;
    assert_eq!(headers["content-type"], "application/zip");
    assert_eq!(headers["cache-control"], "no-store");
    assert_eq!(
        headers["content-disposition"],
        "attachment; filename=\"openalgo-agent-2026-10-09.zip\""
    );
    let (ours, webs) = (unzipped(&ours), unzipped(WEB_EXPORT));
    let names = |parts: &[(String, String)]| -> Vec<String> {
        parts.iter().map(|(path, _)| path.clone()).collect()
    };
    assert_eq!(names(&ours), names(&webs));
    let mut differs = Vec::new();
    for ((path, ours), (_, webs)) in ours.iter().zip(&webs) {
        let (ours, webs) = compared(path, ours, webs);
        if ours != webs {
            differs.push(format!("{}\n ours {}\n webs {}", path, ours, webs));
        }
    }
    assert!(differs.is_empty(), "{}", differs.join("\n"));
}

/// A part of both files as far as the two apps write the same: as it is, or
/// as JSON without what only one of them has.
fn compared(path: &str, ours: &str, webs: &str) -> (Value, Value) {
    let values = || -> (Value, Value) {
        (
            serde_json::from_str(ours).unwrap(),
            serde_json::from_str(webs).unwrap(),
        )
    };
    match path {
        "manifest.json" => {
            let (ours, mut webs) = values();
            // Another moment and maker.
            webs["openalgo_version"] = json!(env!("CARGO_PKG_VERSION"));
            webs["exported_at"] = json!("2026-10-09T04:30:00+00:00");
            (ours, webs)
        }
        "settings.json" => {
            let (ours, mut webs) = values();
            // Of the engines, which are not here.
            let listed = webs["settings"].as_object_mut().unwrap();
            listed.remove("engine_retest");
            (ours, webs)
        }
        "connectors.json" => {
            let (mut ours, webs) = values();
            let listed = ours["connectors"].as_array_mut().unwrap();
            listed.retain(|connector| connector["source"] == "custom");
            (ours, webs)
        }
        path if path.ends_with("/skills.json") => {
            let (ours, webs) = values();
            (told(ours), told(webs))
        }
        // The fields of a schedule are sorted here.
        path if path.ends_with("/routines.json") => values(),
        path if path.ends_with("/watches.json") => {
            let (ours, mut webs) = values();
            // Another end: the web's is over by now.
            for watch in webs.as_array_mut().unwrap() {
                watch["expires_at"] = json!("2026-10-09T05:30:00+00:00");
            }
            (ours, webs)
        }
        // The fields of a step and the further arguments of a call are sorted
        // here, and in the order they were sent in on the web.
        path if path.ends_with("/chats.json") => values(),
        path if path.ends_with("/journal.json") => {
            let (ours, webs) = values();
            (in_words(ours), in_words(webs))
        }
        // What looks like a key is written as one word here, and with its
        // length on the web.
        _ => (
            json!(ours),
            json!(webs.replace("«redacted 40 chars»", "[redacted]")),
        ),
    }
}

#[tokio::test]
async fn an_export_says_what_it_would_hold() {
    let h = desk().await;
    let desk = seeded(&h);
    let (status, all) = h.json("GET", &format!("{}/summary", API), None).await;
    assert_eq!(status, StatusCode::OK, "{}", all);
    let all = &all["data"];
    assert_eq!((&all["bots"], &all["uploaded"]), (&json!(3), &json!(1)));
    assert_eq!(all["connectors"], 2);
    assert_eq!(all["chats"]["count"], 2);
    assert_eq!(all["chats"]["messages"], 4);
    assert_eq!(all.get("bot_chats"), None);
    let one = format!("{}/summary?bot={}", API, desk);
    let (_, one) = h.json("GET", &one, None).await;
    assert_eq!(one["data"]["bot_chats"]["count"], 1);
    for unknown in ["999", "teleport", "-1"] {
        for route in ["summary", "export"] {
            let path = format!("{}/{}?bot={}", API, route, unknown);
            let (status, body) = h.json("GET", &path, None).await;
            assert_eq!(status, StatusCode::NOT_FOUND);
            assert_eq!(body["message"], "Bot not found");
        }
    }
}

/// One bot's file holds that bot with what it uses, and nothing that is the
/// whole Agent's.
#[tokio::test]
async fn one_bot_goes_alone_with_what_it_uses() {
    let h = desk().await;
    let desk = seeded(&h);
    let (headers, file) = exported(&h, &format!("?bot={}&memory=0", desk)).await;
    assert_eq!(
        headers["content-disposition"],
        "attachment; filename=\"openalgo-bot-options-desk-2026-10-09.zip\""
    );
    let names: Vec<String> = unzipped(&file).into_iter().map(|(path, _)| path).collect();
    assert_eq!(
        names,
        [
            "manifest.json",
            "bots/bot-0/bot.json",
            "bots/bot-0/skills.json",
            "bots/bot-0/routines.json",
            "bots/bot-0/watches.json",
            "connectors.json",
            "skills/swing-scan/SKILL.md",
            "skills/swing-scan/levels.md",
        ]
    );
    let listed = part(&file, "connectors.json");
    let listed: Vec<&Value> = listed["connectors"].as_array().unwrap().iter().collect();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0]["key"], "alpha");
    let (_, builtin) = exported(&h, "?bot=builtin").await;
    assert_eq!(part(&builtin, "manifest.json")["counts"]["bots"], 1);
    assert_eq!(part(&builtin, "bots/builtin/bot.json")["builtin"], true);
}

/// What a connector's tools may do goes as the trader set it, for each that
/// has a setting of its own and for the others.
#[tokio::test]
async fn a_file_says_what_the_trader_let_a_connector_do() {
    let h = desk().await;
    seeded(&h);
    for (default, own) in [
        (Permission::Ask, Permission::Allow),
        (Permission::Block, Permission::Ask),
        (Permission::Allow, Permission::Block),
    ] {
        let set = Permissions {
            default,
            own: BTreeMap::from([("quotes".to_string(), own)]),
            ..Permissions::default()
        };
        connectors::set_permissions(h.ctx(), "beta_news", |_| Ok(set)).unwrap();
        let (_, file) = exported(&h, "").await;
        let listed = part(&file, "connectors.json");
        let all = listed["connectors"].as_array().unwrap();
        let beta = all.iter().find(|c| c["key"] == "beta_news").unwrap();
        assert_eq!(beta["default_permission"], default.as_str());
        assert_eq!(beta["tool_permissions"], json!({"quotes": own.as_str()}));
    }
}

/// More than a file may hold is cut at its oldest end, and what an import
/// would refuse is not written.
#[tokio::test]
async fn what_is_too_long_for_a_file_is_cut_so_it_can_be_read_again() {
    let h = desk().await;
    let long = "x".repeat(3_000);
    remembers(
        &h,
        None,
        State {
            notes: format!("- 2026-06-04 · {}", long),
            ..State::default()
        },
    );
    chat(
        &h,
        None,
        "Long",
        [
            ("user", "hello", None),
            ("assistant", &"y".repeat(200_001), None),
        ],
    );
    let (_, file) = exported(&h, "?chats=1").await;
    let notes = part(&file, "bots/builtin/memory.json");
    assert_eq!(notes["notes"].as_array().unwrap().len(), 3);
    let chats = part(&file, "bots/builtin/chats.json");
    let text = chats[0]["messages"][1]["content"].as_str().unwrap();
    assert_eq!(text.chars().count(), 200_000);
    let review = reviewed(&h, &file, &json!({})).await;
    assert_eq!(review["bots"][0]["counts"]["facts"]["added"], 3);
}

/// Counted before one of the chats is read.
#[tokio::test]
async fn chats_no_import_would_take_are_not_handed_out() {
    let h = desk().await;
    let said = [("user", "hello", None), ("assistant", "hi", None)];
    let long = chat(&h, None, "Long", said);
    let conn = h.ctx().sqlite.conn().unwrap();
    // Ten messages of eleven million characters.
    conn.execute(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 10)
         INSERT INTO ag_message (conversation_id, role, content, created_at)
         SELECT ?1, 'user', hex(zeroblob(5500000)), '2026-07-01T04:30:16.000000' FROM n",
        [long],
    )
    .unwrap();
    drop(conn);
    let path = format!("{}/export?chats=1", API);
    let (status, body) = h.json("GET", &path, None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{}", body);
    let why = body["message"].as_str().unwrap();
    assert!(why.contains("Export without the chats"), "{}", why);
    let (_, file) = exported(&h, "").await;
    assert_eq!(part(&file, "manifest.json")["chats"], false);
}
