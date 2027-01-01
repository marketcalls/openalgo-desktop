//! A file's bot going into one that is here.

use super::*;
use crate::agent::bots::learned_skills::store as skills;

const FACT: &str = "- 2026-06-01 · prefers weekly expiries";

/// A bot of a file with a memory, a skill, a call and a chat.
fn full() -> Vec<u8> {
    agent_file(&[
        (
            "bots/bot-1/bot.json",
            bot_part(json!({"toolkits": ["market"]}), json!({"may_trade": true})),
        ),
        (
            "bots/bot-1/memory.json",
            json!({"notes": [FACT, "- 2026-06-02 · my account number ends 4411"],
            "archive": ["- 2020-10-01 · liked FINNIFTY once · moved 2020-11-01"]}),
        ),
        (
            "bots/bot-1/skills.json",
            json!([{"name": "trade-plan", "description": "Use when planning",
            "body": "- Size first", "enabled": true, "history": []}]),
        ),
        (
            "bots/bot-1/journal.json",
            json!({"calls": [{"at": "2026-07-01T04:31:00+00:00",
            "tool": "place_order", "line": "action=BUY", "outcome": "done", "paper": false,
            "order_ids": ["2607010001"], "chat": "Morning"}]}),
        ),
        (
            "bots/bot-1/chats.json",
            json!([{"title": "Morning", "surface": "chat",
            "created_at": "2026-07-01T04:30:15+00:00", "messages": [
                {"role": "user", "content": "Weekly or monthly?", "created_at": "2026-07-01T04:30:16+00:00"},
                {"role": "assistant", "content": "Weekly.", "created_at": "2026-07-01T04:30:17+00:00"}]}]),
        ),
    ])
}

/// A bot here with instructions, a model and a memory of its own.
fn mine(h: &Harness, memory: State) -> i64 {
    let conn = h.ctx().sqlite.conn().unwrap();
    let bot = Bot {
        name: "Mine".into(),
        instructions: Some("My own words.".into()),
        toolkits: Some(vec!["options".into()]),
        may_trade: true,
        sandbox: true,
        ..Bot::default()
    };
    let id = bots::insert(&conn, USER, bot, h.ctx().now()).unwrap().id;
    let change = memory::store::Change {
        actor: memory::store::Actor::Person,
        summary: "Edited by you".into(),
        conversation_id: None,
    };
    memory::store::write(&conn, &of(id), &memory, &change, h.ctx().now()).unwrap();
    id.unwrap()
}

/// The bot here keeps what it is. Only the ticked notes reach what its
/// answers read; the others are where it can look them up.
#[tokio::test]
async fn a_bot_here_keeps_what_it_is_and_gets_only_what_was_ticked() {
    let h = desk().await;
    let id = mine(
        &h,
        State {
            notes: "- 2026-05-01 · mine".into(),
            archive: "- 2020-01-01 · old".into(),
            forgotten: "account number".into(),
            revision: 0,
        },
    );
    let before = bots_of(h.ctx()).remove(0);
    let into = json!({"bots": {"bot-1": id}});
    let review = reviewed(&h, &full(), &into).await;
    let shown = &review["bots"][0];
    assert_eq!(shown["offers"], json!(["description", "instructions"]));
    assert_eq!(shown["fills"], json!([]));
    let offered =
        "- 2026-06-01 · imported from \"OpenAlgo export of 2026-07-02\" · prefers weekly expiries";
    assert_eq!(
        shown["note_offers"],
        json!([offered]),
        "the forgotten one is not offered"
    );
    assert_eq!(shown["note_takes"], json!([]));

    imported(&h, &full(), &into).await;
    let kept = memory_of(h.ctx(), Some(id));
    assert_eq!(kept.notes, "- 2026-05-01 · mine");
    assert!(
        kept.archive.starts_with("- 2020-01-01 · old\n"),
        "{}",
        kept.archive
    );
    assert!(
        kept.archive.contains("prefers weekly expiries")
            && kept.archive.contains("Keep answers short.")
    );
    assert!(!kept.archive.contains("4411") && !kept.notes.contains("4411"));
    let after = bots_of(h.ctx()).remove(0);
    assert_eq!(
        after, before,
        "its job, look, tools, switches and model are its own"
    );
    let learned = skills::list(&h.ctx().sqlite.conn().unwrap(), &of(Some(id))).unwrap();
    assert_eq!((learned.len(), learned[0].enabled), (1, false));

    // The same file again brings nothing, and the trader can undo it.
    assert_eq!(reviewed(&h, &full(), &into).await["nothing_new"], true);
    let path = format!("/agent/api/bots/{}/memory/changes", id);
    let (_, changes) = h.json("GET", &path, None).await;
    assert!(
        changes
            .to_string()
            .contains("Imported from OpenAlgo export of 2026-07-02"),
        "{}",
        changes
    );
}

#[tokio::test]
async fn ticked_notes_and_instructions_are_taken_over() {
    let h = desk().await;
    let id = mine(&h, State::default());
    let note =
        "- 2026-06-01 · imported from \"OpenAlgo export of 2026-07-02\" · prefers weekly expiries";
    let choices = json!({
        "bots": {"bot-1": id}, "take": {"bot-1": true},
        "notes": {"bot-1": [note, "- 2026-06-01 · never in the file"]},
    });
    let review = reviewed(&h, &full(), &choices).await;
    assert_eq!(review["bots"][0]["note_takes"], json!([note]));
    assert_eq!(
        review["bots"][0]["fills"],
        json!(["description", "instructions"])
    );
    imported(&h, &full(), &choices).await;
    assert_eq!(memory_of(h.ctx(), Some(id)).notes, note);
    let after = bots_of(h.ctx()).remove(0);
    assert_eq!(after.instructions.as_deref(), Some("Keep answers short."));
    assert_eq!(after.description.as_deref(), Some("Weekly options"));
    assert_eq!(after.toolkits, Some(vec!["options".to_string()]));
    assert!(
        after.may_trade && after.sandbox,
        "its switches are not the file's"
    );
    let changes = counted(h.ctx(), "SELECT COUNT(*) FROM ag_bot_change");
    assert_eq!(changes, 2, "its history says what came");
}

/// An import never makes room by dropping what the bot here keeps.
#[tokio::test]
async fn what_does_not_fit_is_left_out_and_nothing_of_the_bots_own() {
    let h = desk().await;
    let most = memory::notes::MAX_ARCHIVE_BYTES;
    let line = |n: usize| format!("- 2020-01-01 · own line {} {}", n, "x".repeat(60));
    let fitting = (most - 300) / (line(1_000).len() + 1);
    let archive = (0..fitting)
        .map(|n| line(1_000 + n))
        .collect::<Vec<_>>()
        .join("\n");
    let id = mine(
        &h,
        State {
            archive: archive.clone(),
            ..State::default()
        },
    );
    let lines: Vec<String> = (0..50)
        .map(|n| format!("- 2026-06-01 · from the file {}", n))
        .collect();
    let file = agent_file(&[
        (
            "bots/bot-1/bot.json",
            bot_part(
                json!({"description": null, "instructions": null}),
                json!({}),
            ),
        ),
        (
            "bots/bot-1/memory.json",
            json!({"notes": [], "archive": lines}),
        ),
    ]);
    let into = json!({"bots": {"bot-1": id}});
    let review = reviewed(&h, &file, &into).await;
    assert!(
        review["bots"][0]["notes"]
            .to_string()
            .contains("older lines did not fit"),
        "{}",
        review
    );
    imported(&h, &file, &into).await;
    let kept = memory_of(h.ctx(), Some(id)).archive;
    assert!(kept.starts_with(&archive), "every line of its own is there");
    assert!(kept.contains("from the file 49") && !kept.contains("from the file 0 "));
    assert!(kept.len() <= most);
}

/// A learned skill whose name is taken comes under another, and one that is
/// the same is not added again.
#[tokio::test]
async fn skills_keep_apart() {
    let h = desk().await;
    let id = mine(&h, State::default());
    let into = json!({"bots": {"bot-1": id}});
    imported(&h, &full(), &into).await;
    let other = agent_file(&[
        ("bots/bot-1/bot.json", bot_part(json!({}), json!({}))),
        (
            "bots/bot-1/skills.json",
            json!([{"name": "trade-plan", "description": "Use when planning",
            "body": "- Stop first", "enabled": true, "history": []}]),
        ),
    ]);
    let told = imported(&h, &other, &into).await;
    let renamed = json!([{"what": "skill", "from": "trade-plan", "to": "trade-plan-2"}]);
    assert_eq!(told["bots"][0]["renamed"], renamed);
    let learned = skills::list(&h.ctx().sqlite.conn().unwrap(), &of(Some(id))).unwrap();
    let names: Vec<&str> = learned.iter().map(|skill| skill.name.as_str()).collect();
    assert_eq!(names, ["trade-plan", "trade-plan-2"]);
}
