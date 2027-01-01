//! What is read of each kind of file, and what refuses it.

use super::*;
use crate::agent::skills::store as packs;
use std::fmt::Write as _;

const NEWER: &str =
    "This file was made by a newer OpenAlgo. Update OpenAlgo, then import it again.";

/// One bot with these further parts.
fn one_bot(parts: &[(&str, Value)]) -> Vec<u8> {
    let mut all = vec![("bots/bot-1/bot.json", bot_part(json!({}), json!({})))];
    all.extend(parts.iter().cloned());
    agent_file(&all)
}

/// The web's own file is read whole, and the routine and the watch in it are
/// left out in words.
#[tokio::test]
async fn a_file_the_web_wrote_is_read() {
    let h = desk().await;
    let before = rows(h.ctx());
    let review = reviewed(&h, WEB_EXPORT, &json!({})).await;
    assert_eq!(review["kind"], "openalgo");
    assert_eq!(review["label"], "OpenAlgo export of 2026-07-02");
    assert_eq!(review["openalgo_version"], "3.0.0");
    assert_eq!(review["imported_before"], false);
    assert_eq!(review["nothing_new"], false);
    let bots = review["bots"].as_array().unwrap();
    let names: Vec<&str> = bots.iter().map(|b| b["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["OpenAlgo", "Options desk", "Research"]);
    let counts = &bots[1]["counts"];
    for (kind, added) in [
        ("facts", 3),
        ("skills", 1),
        ("calls", 2),
        ("chats", 1),
        ("routines", 0),
        ("watches", 0),
    ] {
        assert_eq!(
            counts[kind],
            json!({"added": added, "skipped": 0}),
            "{}",
            kind
        );
    }
    assert_eq!(bots[1]["archive_lines"], 1);
    let said = bots[1]["notes"].to_string();
    assert!(said.contains("1 routine was left out"), "{}", said);
    assert!(said.contains("1 price watch was left out"), "{}", said);
    assert!(said.contains("cannot take automations yet"), "{}", said);
    assert_eq!(review["packs"]["added"], json!(["swing-scan"]));
    assert_eq!(
        review["connectors"]["added"],
        json!(["Alpha data", "Beta news"])
    );
    assert_eq!(rows(h.ctx()), before, "a review stores nothing");
}

#[tokio::test]
async fn a_file_made_to_do_harm_is_refused_whole() {
    let h = desk().await;
    for path in [
        "../evil.json",
        "/etc/passwd",
        "C:/x.json",
        "bots/../../x.json",
        "..\\x.json",
    ] {
        let why = refused(&h, &one_bot(&[(path, json!("x"))])).await;
        assert!(
            why.contains("a path that points outside it"),
            "{}: {}",
            path,
            why
        );
    }
    let twice = build(&[("manifest.json", b"{}"), ("manifest.json", b"{}")]);
    assert!(refused(&h, &twice).await.contains("twice"));
}

/// A file that says it is small and is not, packs a lot into a little, or
/// stops half-way.
#[test]
fn a_zip_is_bounded_before_it_is_unpacked() {
    use crate::agent::transfer::archive::{unpacked, MAX_ENTRIES};
    use crate::agent::transfer::package::Stop;
    let why = |data: &[u8]| match unpacked(data, |_| true) {
        Err(Stop::Refused(why)) => why,
        other => panic!("{:?}", other.map(|parts| parts.len())),
    };
    let zeros = vec![0u8; 8 << 20];
    assert!(why(&build(&[("a.json", &zeros)])).contains("a.json"));
    let names: Vec<String> = (0..=MAX_ENTRIES)
        .map(|n| format!("skills/a/{}.md", n))
        .collect();
    let many: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), &b"x"[..])).collect();
    assert!(why(&build(&many)).contains("an import holds at most 2,000"));
    let whole = build(&[("manifest.json", b"{}"), ("b.json", b"[1, 2, 3]")]);
    for cut in [whole.len() / 2, whole.len() - 1, 5] {
        assert!(why(&whole[..cut]).starts_with("The zip is damaged"));
    }
}

/// Each thing a zip may not declare is refused for what it is, before a byte
/// is unpacked: another guard that happens to refuse the same file would hide
/// that one is gone.
#[test]
fn what_a_zip_declares_is_refused_by_name() {
    use crate::agent::transfer::archive::{unpacked, MAX_ENTRY_BYTES, MAX_UNPACKED_BYTES};
    use crate::agent::transfer::package::Stop;
    const MODE: usize = 38;
    const SIZE: usize = 24;
    // `value` written over a field of every entry in the zip's directory.
    let declares = |names: &[&str], content: &[u8], field: usize, value: u32| {
        let parts: Vec<(&str, &[u8])> = names.iter().map(|name| (*name, content)).collect();
        let mut file = build(&parts);
        let entries: Vec<usize> = (0..file.len() - 4)
            .filter(|&at| file[at..].starts_with(b"PK\x01\x02"))
            .collect();
        assert_eq!(entries.len(), names.len());
        for at in entries {
            file[at + field..at + field + 4].copy_from_slice(&value.to_le_bytes());
        }
        match unpacked(&file, |_| true) {
            Err(Stop::Refused(why)) => why,
            other => panic!("{:?}", other.map(|parts| parts.len())),
        }
    };
    let link = declares(&["a.json"], b"b.json", MODE, 0o120_777 << 16);
    assert!(link.contains("holds a link (a.json)"), "{}", link);

    let size = u32::try_from(MAX_ENTRY_BYTES + 1).unwrap();
    let large = declares(&["a.json"], b"{}", SIZE, size);
    assert!(large.contains("one part of an import may be"), "{}", large);

    let small = vec![0u8; 2 << 20];
    let dense = declares(&["a.json"], &small, SIZE, 2 << 20);
    assert!(dense.contains("times its packed size"), "{}", dense);

    let third = u32::try_from(MAX_UNPACKED_BYTES / 3 + 1).unwrap();
    let all = declares(&["a.json", "b.json", "c.json"], b"{}", SIZE, third);
    assert!(all.starts_with("The file unpacks to"), "{}", all);
}

/// The size a zip declares is never trusted: one that unpacks to more is
/// damaged, and its memory is not made for it.
#[test]
fn a_zip_that_lies_about_its_size_is_refused() {
    use crate::agent::transfer::archive::unpacked;
    let mut file = build(&[("manifest.json", &[b'x'; 5_000])]);
    let declared = 5_000u32.to_le_bytes();
    let places: Vec<usize> = (0..file.len() - 4)
        .filter(|&i| file[i..i + 4] == declared)
        .collect();
    assert_eq!(places.len(), 2, "the entry and the directory each say it");
    for at in places {
        file[at..at + 4].copy_from_slice(&10u32.to_le_bytes());
    }
    assert!(unpacked(&file, |_| true).is_err());
}

#[tokio::test]
async fn a_file_that_is_not_one_says_what_is_wrong() {
    let h = desk().await;
    let newer = |version: Value| {
        let mut head = manifest();
        head["version"] = version;
        zipped(&[("manifest.json", head)])
    };
    assert_eq!(refused(&h, &newer(json!(2))).await, NEWER);
    assert!(refused(&h, &newer(json!("1"))).await.contains("version"));
    let wrong = one_bot(&[("bots/bot-1/memory.json", json!({"notes": "not a list"}))]);
    assert!(refused(&h, &wrong).await.contains("bot bot-1"));
    let lines = one_bot(&[("bots/bot-1/memory.json", json!({"notes": ["one\ntwo"]}))]);
    assert!(refused(&h, &lines).await.contains("more than one line"));
    let headless = agent_file(&[("bots/bot-1/memory.json", json!({"notes": []}))]);
    assert!(refused(&h, &headless).await.contains("has no profile"));
    let long = one_bot(&[
        ("bots/bot-1/bot.json.bak", json!("x")),
        ("notes.txt", json!("x")),
    ]);
    let review = reviewed(&h, &long, &json!({})).await;
    assert_eq!(
        review["bots"].as_array().unwrap().len(),
        1,
        "what it does not know is not read"
    );
}

/// A document that nests without end, holds a half of a character, or more
/// values than an import takes.
#[tokio::test]
async fn a_document_that_cannot_be_read_is_refused() {
    let h = desk().await;
    let deep = "[".repeat(200_000);
    assert!(
        refused(&h, &one_bot(&[("bots/bot-1/memory.json", json!(deep))]))
            .await
            .contains("memory")
    );
    let lone = json!("{\"notes\": [\"\\ud83d\"]}");
    assert!(refused(&h, &one_bot(&[("bots/bot-1/memory.json", lone)]))
        .await
        .contains("memory"));
}

/// A field that is called like a key or a password refuses the file, in
/// every part of it, however it is written.
#[tokio::test]
async fn a_field_named_like_a_credential_refuses_the_file() {
    let h = desk().await;
    for name in [
        "api_key",
        "brokerPassword",
        "access_token",
        "Cookie",
        "totp_secret",
    ] {
        let profile = bot_part(json!({name: "x"}), json!({}));
        let why = refused(&h, &agent_file(&[("bots/bot-1/bot.json", profile)])).await;
        assert!(why.contains(&format!("a field named {}", name)), "{}", why);
        let connectors = json!({"connectors": [{"key": "a", "source": "custom", "title": "A",
            "url": "https://a.example.com/mcp", "extra": {name: "x"}}]});
        let why = refused(&h, &agent_file(&[("connectors.json", connectors)])).await;
        assert!(why.contains("may be a key or a password"), "{}", why);
    }
    a_minute_later(&h);
    // What a tool was called with is masked, like all text, and its names
    // are someone else's.
    let chat = json!([{"title": "Morning", "surface": "chat", "created_at": "2026-07-01T04:30:15+00:00",
        "messages": [{"role": "assistant", "content": "Done.", "created_at": "2026-07-01T04:30:16+00:00",
            "tools": [{"id": "c1", "name": "get_quote", "args": {"api_key": "planted-tool-arg-1212"},
                       "app": {"server": "draw", "tool": "x", "page": "a".repeat(64), "call": "b".repeat(64)}}]}]}]);
    let file = one_bot(&[("bots/bot-1/chats.json", chat)]);
    imported(&h, &file, &json!({})).await;
    let kept = counted(
        h.ctx(),
        "SELECT COUNT(*) FROM ag_message WHERE tools LIKE '%planted-tool%'",
    );
    assert_eq!(kept, 0);
    // Nor is the page of a connector's that a file names one of this app's.
    let steps = "SELECT COUNT(*) FROM ag_message WHERE tools LIKE '%get_quote%'";
    assert_eq!(counted(h.ctx(), steps), 1);
    let pages = format!("{steps} AND tools LIKE '%\"app\"%'");
    assert_eq!(counted(h.ctx(), &pages), 0);
}

fn skill_file(name: &str) -> String {
    format!(
        "---\nname: {}\ndescription: Use when scanning\n---\n\nHigher lows.\n",
        name
    )
}

/// A folder as the page sends it.
fn folder(files: &[(&str, &str)]) -> Vec<u8> {
    let files: Vec<Value> = files
        .iter()
        .map(|(path, text)| json!({"path": path, "text": text}))
        .collect();
    json!({ "files": files }).to_string().into_bytes()
}

#[tokio::test]
async fn skills_come_as_a_zip_a_folder_or_one_page() {
    let h = desk().await;
    let zip = zipped(&[
        ("one/SKILL.md", json!(skill_file("swing-scan"))),
        ("one/pages/levels.md", json!("# Levels")),
        ("two/SKILL.md", json!(skill_file("gap-scan"))),
        ("__MACOSX/one/SKILL.md", json!("x")),
    ]);
    let review = reviewed(&h, &zip, &json!({})).await;
    assert_eq!(
        (&review["kind"], &review["bots"]),
        (&json!("skills"), &json!([]))
    );
    assert_eq!(review["packs"]["added"], json!(["swing-scan", "gap-scan"]));
    let sent_folder = folder(&[("mine/SKILL.md", &skill_file("fold-scan"))]);
    let (status, body) = sent(&h, "check", &[("folder", "1")], sent_folder).await;
    assert_eq!(status, StatusCode::OK, "{}", body);
    assert_eq!(body["data"]["packs"]["added"], json!(["fold-scan"]));
    let page = skill_file("page-scan").into_bytes();
    let (status, body) = sent(&h, "check", &[("file", "SKILL.md")], page).await;
    assert_eq!(status, StatusCode::OK, "{}", body);
    assert_eq!(body["data"]["packs"]["added"], json!(["page-scan"]));

    imported(&h, &zip, &json!({})).await;
    let stored = packs::list(&h.ctx().sqlite.conn().unwrap()).unwrap();
    assert_eq!(stored.len(), 2);
    assert!(stored
        .iter()
        .any(|pack| pack.files.contains_key("pages/levels.md")));
    let again = reviewed(&h, &zip, &json!({})).await;
    assert_eq!(again["packs"]["skipped"], json!(["swing-scan", "gap-scan"]));
    assert_eq!(again["nothing_new"], true);
}

/// Only text pages come: a program in a skill refuses it, as an upload does.
#[tokio::test]
async fn a_skill_with_a_program_in_it_is_refused() {
    let h = desk().await;
    let with = |path: &str| {
        zipped(&[
            ("one/SKILL.md", json!(skill_file("swing-scan"))),
            (path, json!("echo")),
        ])
    };
    for path in ["one/run.sh", "one/tool.py", "one/lib.so"] {
        assert!(refused(&h, &with(path)).await.contains("one"), "{}", path);
    }
    let twins = zipped(&[
        ("one/SKILL.md", json!(skill_file("swing-scan"))),
        ("two/SKILL.md", json!(skill_file("swing-scan"))),
    ]);
    assert!(refused(&h, &twins)
        .await
        .contains("Two skills in it are named swing-scan"));
}

/// A skill whose name is taken by another comes under a free one.
#[tokio::test]
async fn a_skill_with_a_taken_name_gets_another() {
    let h = desk().await;
    let first = zipped(&[("SKILL.md", json!(skill_file("swing-scan")))]);
    imported(&h, &first, &json!({})).await;
    let other = skill_file("swing-scan").replace("Higher lows", "Lower highs");
    let told = imported(&h, &zipped(&[("SKILL.md", json!(other))]), &json!({})).await;
    assert_eq!(told["packs"], json!(["swing-scan-2"]));
    let stored = packs::list(&h.ctx().sqlite.conn().unwrap()).unwrap();
    let renamed = stored
        .iter()
        .find(|pack| pack.name == "swing-scan-2")
        .unwrap();
    assert!(renamed.files["SKILL.md"].contains("name: swing-scan-2"));
}

fn earlier_bot(fields: Value) -> Vec<u8> {
    let mut bot = json!({"name": "Scout"});
    let fields = fields.as_object().cloned().unwrap_or_default();
    bot.as_object_mut().unwrap().extend(fields);
    json!({"format": "openalgo.bot", "version": 1, "bot": bot})
        .to_string()
        .into_bytes()
}

/// A file of one bot an earlier OpenAlgo made.
#[tokio::test]
async fn an_earlier_bot_file_comes_in_as_a_new_bot() {
    let h = desk().await;
    let file = earlier_bot(json!({
        "name": "Options desk", "description": "Weekly options", "instructions": "Keep answers short.",
        "color": "teal", "face_color": "black", "shape": "hexagon", "toolkits": ["market", "teleport"],
        "skills": [{"name": "trade-plan", "description": "Use when planning a trade",
                    "body": "- Size first\n- Then the stop"}],
        "memory": "- 2026-12-04 · prefers weekly expiries",
        "id": 99, "may_trade": true, "paper": true, "model_id": 5, "position": -4,
    }));
    let review = reviewed(&h, &file, &json!({})).await;
    assert_eq!(
        (&review["kind"], &review["label"]),
        (&json!("bot_file"), &json!("Options desk"))
    );
    let told = imported(&h, &file, &json!({})).await;
    let made = bots_of(h.ctx()).remove(0);
    assert_eq!(told["bots"][0]["bot_id"], json!(made.id));
    assert_eq!(
        (made.name.as_str(), made.toolkits.clone()),
        ("Options desk", Some(vec!["market".to_string()]))
    );
    assert_eq!(
        (made.may_trade, made.sandbox, made.model_id, made.position),
        (false, false, None, 0)
    );
    assert_eq!(
        made.connectors,
        Some(Vec::new()),
        "a file reaches no connector here"
    );
    let kept = memory_of(h.ctx(), made.id);
    assert_eq!(
        kept.notes,
        "- 2026-12-04 · imported from \"Options desk\" · prefers weekly expiries"
    );

    // Into the bot it made, it adds nothing.
    let again = reviewed(&h, &file, &json!({})).await;
    let shown = &again["bots"][0];
    assert_eq!(
        (&shown["target"], &shown["earlier"]),
        (&json!("new"), &json!(made.id))
    );
    assert_eq!(again["imported_before"], true);
    let merged = json!({"bots": {(shown["key"].as_str().unwrap()): made.id}});
    assert_eq!(reviewed(&h, &file, &merged).await["nothing_new"], true);
    imported(&h, &file, &merged).await;
    assert_eq!(bots_of(h.ctx()).len(), 1);
}

#[tokio::test]
async fn an_earlier_bot_file_that_breaks_a_rule_is_refused_with_the_reason() {
    let h = desk().await;
    let skill = |name: &str| json!({"name": name, "description": "Use when a", "body": "x"});
    let files = [
        (
            json!({"format": "openalgo.bot", "version": 2, "bot": {"name": "S"}})
                .to_string()
                .into_bytes(),
            "This file was made by a newer OpenAlgo.",
        ),
        (
            json!({"format": "openalgo.bot", "version": 1})
                .to_string()
                .into_bytes(),
            "The file has no bot in it.",
        ),
        (
            earlier_bot(json!({"name": ""})),
            "The bot's name is required.",
        ),
        (
            earlier_bot(json!({"shape": "cube"})),
            "The bot's shape must be one of",
        ),
        (
            earlier_bot(json!({"skills": [skill("Trade Plan")]})),
            "Skill 1: A skill name is lowercase words",
        ),
        (
            earlier_bot(json!({"skills": [skill("trade-plan"), skill("trade-plans")]})),
            "The file has two skills named like trade-plans.",
        ),
        (
            earlier_bot(json!({"memory": "x\n".repeat(500)})),
            "Memory holds at most",
        ),
    ];
    for (file, reason) in files {
        let why = refused(&h, &file).await;
        assert!(why.starts_with(reason), "{}: {}", reason, why);
    }
}

/// What another assistant answers to the prompt.
fn reply() -> Value {
    json!({"format": "openalgo.assistant", "version": 1, "assistant": "ChatGPT", "bots": [{
        "name": "Trading buddy", "job": "Plans my trades", "instructions": "Be brief.",
        "memories": ["Asked about FINNIFTY"], "facts": ["Trades NIFTY only"],
        "skills": [{"name": "Trade plan", "description": "Use when planning", "instructions": "Size first"}],
        "routines": [{"name": "Open check", "instruction": "Check the open", "cron": "20 9 * * 1-5"}],
        "apps": [{"name": "Gmail"}, {"name": "Notes", "address": "https://notes.example.com/mcp"}],
    }]})
}

#[tokio::test]
async fn another_assistants_reply_is_read_as_a_person_copies_it() {
    let h = desk().await;
    let text = serde_json::to_string_pretty(&reply()).unwrap();
    let mut curly = String::new();
    let mut open = false;
    for c in text.chars() {
        match c {
            '"' => {
                open = !open;
                curly.push(if open { '“' } else { '”' });
            }
            c => curly.push(c),
        }
    }
    let mut chatty = String::new();
    writeln!(
        chatty,
        "Here it is:\n```json\n{}\n```\nAnything else?",
        text
    )
    .unwrap();
    let trailing = text.replace("\"Gmail\"", "\"Gmail\",");
    for copied in [text.clone(), chatty, curly, trailing] {
        let review = reviewed(&h, copied.as_bytes(), &json!({})).await;
        assert_eq!(review["kind"], "assistant");
        let bot = &review["bots"][0];
        assert_eq!(
            (&bot["name"], &bot["target"]),
            (&json!("Trading buddy"), &json!("new"))
        );
        assert_eq!(bot["counts"]["facts"]["added"], 2);
        assert_eq!(bot["counts"]["skills"]["added"], 1);
        assert_eq!(review["connectors"]["added"], json!(["Notes"]));
        let said = review["notes"].to_string();
        assert!(said.contains("Gmail has no server address"), "{}", said);
        assert!(said.contains("cannot take automations yet"), "{}", said);
    }
    imported(&h, text.as_bytes(), &json!({})).await;
    let made = bots_of(h.ctx()).remove(0);
    let kept = memory_of(h.ctx(), made.id);
    assert!(kept.notes.contains("Trades NIFTY only"), "{}", kept.notes);
    assert!(
        kept.notes.contains("imported from \"ChatGPT\""),
        "{}",
        kept.notes
    );
    assert!(
        kept.archive.contains("Routine to set up again"),
        "{}",
        kept.archive
    );

    let damaged = refused(&h, &text.as_bytes()[..text.len() / 2]).await;
    assert!(
        damaged.starts_with("OpenAlgo could not read the reply"),
        "{}",
        damaged
    );
    let mut keyed = reply();
    keyed["bots"][0]["api_key"] = json!("x");
    let why = refused(&h, keyed.to_string().as_bytes()).await;
    assert!(why.contains("the field \"api_key\""), "{}", why);
}

#[tokio::test]
async fn the_prompt_names_the_format_it_asks_for() {
    let h = desk().await;
    let (status, body) = h.json("GET", &format!("{}/prompt", API), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["data"]["format"], "openalgo.assistant");
    let prompt = body["data"]["prompt"].as_str().unwrap();
    assert!(prompt.contains("\"openalgo.assistant\"") && !prompt.contains('\r'));
}

/// An upload that is empty or too large, and a folder that is not one.
#[tokio::test]
async fn an_upload_has_a_size() {
    let h = desk().await;
    let (status, body) = sent(&h, "check", &[("file", "a.zip")], Vec::new()).await;
    assert_eq!(
        (status, &body["message"]),
        (StatusCode::BAD_REQUEST, &json!("Choose a file to import."))
    );
    let large = vec![b' '; (32 << 20) + 1];
    let (status, body) = sent(&h, "check", &[("file", "a.zip")], large).await;
    assert_eq!(
        (status, &body["message"]),
        (
            StatusCode::PAYLOAD_TOO_LARGE,
            &json!("An import is at most 32 MB.")
        )
    );
    for not_one in ["[]", "{\"files\": 3}", "x"] {
        let (status, body) = sent(&h, "check", &[("folder", "1")], not_one.to_string()).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{}", body);
    }
}
