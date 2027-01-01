//! What a bot was asked to forget, looked for in the whole file.

use super::export::{at, by, called, chat, remembers};
use super::*;
use crate::agent::bots::learned_skills::{store as skills, Rules};
use crate::agent::bots::memory::store::Actor;
use crate::agent::safety::audit::{Entry, Phase};
use crate::agent::tools::answer::json_result;
use regex::Regex;

const LEFT_OUT: &str = "(left out: it names something this bot was asked to forget)";

/// The parts of a file that name the phrase, however its gap is written.
fn naming(file: &[u8]) -> Vec<String> {
    let phrase = Regex::new(r"(?i)quiet[\s\\n]+river").unwrap();
    let parts = unzipped(file).into_iter();
    parts
        .filter(|(_, text)| phrase.is_match(text))
        .map(|(path, _)| path)
        .collect()
}

fn learns(h: &Harness, bot: i64, body: &str, summary: &str, earlier: i64) {
    let rules = Rules {
        description: "Use when planning a trade".into(),
        body: body.into(),
    };
    let conn = h.ctx().sqlite.conn().unwrap();
    let (owner, change) = (of(Some(bot)), by(Actor::Person, summary));
    let name = "trade-plan";
    skills::write(
        &conn,
        &owner,
        name,
        Some(&rules),
        earlier,
        &change,
        at(17, 0),
    )
    .unwrap();
}

fn forgets(h: &Harness, bot: i64) {
    let state = State {
        forgotten: "Quiet  River".into(),
        ..memory_of(h.ctx(), Some(bot))
    };
    remembers(h, Some(bot), state);
}

/// A bot whose chat and call came from a file, each naming the phrase.
async fn came_from_a_file(h: &Harness) -> i64 {
    let when = "2026-06-30T04:31:00+00:00";
    let file = agent_file(&[
        ("bots/bot-1/bot.json", bot_part(json!({}), json!({}))),
        (
            "bots/bot-1/journal.json",
            json!({"calls": [{"at": when, "tool": "place_order",
            "line": "note=quiet river (no answer came back: check it at your broker)",
            "outcome": "failed", "paper": false, "order_ids": [], "chat": "Quiet river, earlier"}]}),
        ),
        (
            "bots/bot-1/chats.json",
            json!([{"title": "Quiet river, earlier", "surface": "chat", "created_at": when,
            "messages": [
                {"role": "user", "content": "The quiet river one?", "created_at": when},
                {"role": "assistant", "content": "Yes.", "created_at": when}]}]),
        ),
    ]);
    imported(h, &file, &json!({})).await;
    bots_of(h.ctx()).remove(0).id.unwrap()
}

/// One phrase in a note, an archive line, a skill's history, a chat's title,
/// a message, a tool step and a call, of its own and from a file.
#[tokio::test]
async fn nothing_a_bot_forgot_is_in_its_file() {
    let h = desk().await;
    let bot = came_from_a_file(&h).await;
    remembers(
        &h,
        Some(bot),
        State {
            notes: "- 2026-06-01 · sells at Quiet River\n- 2026-06-02 · prefers weeklies".into(),
            archive: "- 2020-10-01 · liked the quiet river · moved 2020-11-01".into(),
            ..State::default()
        },
    );
    learns(
        &h,
        bot,
        "- Start at the quiet river",
        "Added the quiet river",
        0,
    );
    learns(&h, bot, "- Size first", "Made it shorter", 1);
    let page = json_result("fetch_url", &json!({"text": "North.\nQuiet river"}), &[]);
    let step = json!([{"id": "c1", "name": "fetch_url", "args": {}, "ok": true,
        "result": page.text()}]);
    let own = chat(
        &h,
        Some(bot),
        "Quiet river plan",
        [
            ("user", "Where was the quiet\nriver?", None),
            ("assistant", "North of here.", Some(step)),
        ],
    );
    // Further into an argument than the journal's line shows.
    let note = format!("{} quiet river", "x".repeat(60));
    let args = json!({"action": "BUY", "symbol": "SBIN", "note": note});
    let order = Entry {
        args: Some(args),
        ok: Some(true),
        order_ids: Some(vec!["2607010001".into()]),
        ..Entry::new(Phase::Result, "place_order")
    };
    called(&h, 1, own, order);
    let query = format!("?bot={}&chats=1", bot);
    let all = ["skills", "memory", "journal", "chats"];
    let all = all.map(|part| format!("bots/bot-0/{}.json", part));
    assert_eq!(naming(&exported(&h, &query).await.1), all);

    forgets(&h, bot);

    let (_, file) = exported(&h, &query).await;
    assert_eq!(naming(&file), Vec::<String>::new());
    let calls = part(&file, &all[2])["calls"].clone();
    let lost = format!(
        "{} (no answer came back: check it at your broker)",
        LEFT_OUT
    );
    for (call, outcome, line, ids) in [
        (&calls[0], "failed", lost.as_str(), json!([])),
        (&calls[1], "done", LEFT_OUT, json!(["2607010001"])),
    ] {
        assert_eq!(call["tool"], "place_order");
        assert_eq!(
            (&call["outcome"], &call["line"]),
            (&json!(outcome), &json!(line))
        );
        assert_eq!((&call["order_ids"], &call["chat"]), (&ids, &Value::Null));
    }
    let chats = part(&file, &all[3]);
    for (chat, answer) in [(&chats[0], "Yes."), (&chats[1], "North of here.")] {
        assert_eq!(chat["title"], Value::Null);
        let messages = chat["messages"].as_array().unwrap();
        assert_eq!(messages.len(), 1, "{}", chat);
        assert_eq!(messages[0]["content"], answer);
        assert_eq!(messages[0]["tools"], Value::Null);
    }
    let history = part(&file, &all[0])[0]["history"].clone();
    assert_eq!(history[0]["summary"], LEFT_OUT);
    assert_eq!(history[0]["after"], Value::Null);
    assert_eq!(history[1]["before"], Value::Null);
    assert!(history[1]["after"].as_str().unwrap().contains("Size first"));
    assert_eq!(part(&file, &all[1])["archive"], json!([]));
}

/// How many skills the export page says still name something forgotten.
async fn named(h: &Harness, query: &str) -> Value {
    let (_, body) = h
        .json("GET", &format!("{}/summary{}", API, query), None)
        .await;
    body["data"]["forgotten_in_skills"].clone()
}

/// The trader sees and uses it, so it is not cut; the page says it is there.
#[tokio::test]
async fn a_skill_in_use_that_names_it_goes_whole_and_is_counted() {
    let h = desk().await;
    let bot = came_from_a_file(&h).await;
    learns(&h, bot, "- Start at the quiet river", "Written by you", 0);
    let one = format!("?bot={}", bot);
    assert_eq!(named(&h, "").await, 0);

    forgets(&h, bot);

    assert_eq!(named(&h, "").await, 1);
    assert_eq!(named(&h, &one).await, 1);
    assert_eq!(named(&h, "?bot=builtin").await, 0);
    let (_, file) = exported(&h, &one).await;
    let skill = part(&file, "bots/bot-0/skills.json")[0].clone();
    assert_eq!(skill["body"], "- Start at the quiet river");
    assert_eq!(skill["history"][0]["after"], Value::Null);
}
