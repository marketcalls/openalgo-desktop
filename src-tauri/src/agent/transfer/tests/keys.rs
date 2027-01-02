//! No key goes out in a file, comes in from one, or is said anywhere.

use super::*;
use crate::agent::redact::named::tests::NAMED;
use crate::agent::transfer::exporter::{export, Scope};
use crate::agent::transfer::intake::{package_of, Upload};
use crate::agent::transfer::mask::Masker;
use crate::agent::transfer::package::Stop;
use crate::services::tunnel::fake::capture_logs;
use crate::state::testing::TestCtx;
use crate::trading::chart_sync::credentials::{held, tests::seed_every_store};

/// The app with a key of every kind it stores.
fn app_with_every_key() -> (TestCtx, Vec<String>) {
    let t = crate::state::testing::build(
        crate::brokers::BrokerRegistry::new(),
        crate::agent::tools::testkit::friday_morning(),
    );
    seed_every_store(&t.ctx);
    let kept: Vec<String> = held(&t.ctx)
        .unwrap()
        .values()
        .into_iter()
        .map(str::to_string)
        .collect();
    assert!(kept.len() > 15, "only {} kinds of key", kept.len());
    (t, kept)
}

fn none_of(keys: &[String], text: &str, place: &str) {
    for key in keys {
        assert!(!text.contains(key.as_str()), "{} holds {}", place, key);
    }
}

/// Every key the app stores, written into every text the Agent keeps, is in
/// no part of the file and in no line of the log.
#[tokio::test]
async fn no_key_of_the_app_leaves_in_a_file() {
    let (t, keys) = app_with_every_key();
    let logs = capture_logs();
    let all = keys.join(" and ");
    let conn = t.ctx.sqlite.conn().unwrap();
    let mut ids = vec![None];
    for key in &keys {
        // A name takes no more than one.
        let bot = Bot {
            name: key.chars().take(80).collect(),
            description: Some(key.chars().take(300).collect()),
            instructions: Some(all.chars().take(6_000).collect()),
            skills: Some(vec![key.clone()]),
            connectors: Some(vec![key.clone()]),
            ..Bot::default()
        };
        ids.push(bots::insert(&conn, USER, bot, t.ctx.now()).unwrap().id);
    }
    let step =
        json!([{"id": "c", "name": "get_quote", "args": {"q": all}, "result": {"said": all}}])
            .to_string();
    for id in &ids {
        // Past the stores' own masking, as an earlier version may have kept it.
        let key = id.unwrap_or(0);
        conn.execute(
            "INSERT INTO ag_memory (user_id, bot_id, notes, archive, forgotten, revision, updated_at)
             VALUES (?1, ?2, ?3, ?3, '', 1, '2026-07-01 04:30:15.000000')",
            rusqlite::params![USER, key, format!("- 2026-06-01 \u{b7} {}", all)],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO ag_skill (user_id, bot_id, name, description, body, enabled, revision, created_at, updated_at)
             VALUES (?1, ?2, 'plan', ?3, ?3, 1, 1, '2026-07-01 04:30:15.000000', '2026-07-01 04:30:15.000000')",
            rusqlite::params![USER, key, all],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO ag_imported_call (user_id, bot_id, at, tool, line, outcome, order_ids, chat)
             VALUES (?1, ?2, '2026-07-01 04:30:15.000000', ?3, ?3, 'done', ?4, ?3)",
            rusqlite::params![USER, id, all, json!([all]).to_string()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO ag_conversation (user_id, title, surface, bot_id, created_at, updated_at)
             VALUES (?1, ?2, 'chat', ?3, '2026-07-01 04:30:15.000000', '2026-07-01 04:30:15.000000')",
            rusqlite::params![USER, all, id],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO ag_message (conversation_id, role, content, tools, created_at)
             VALUES (?1, 'assistant', ?2, ?3, '2026-07-01 04:30:15.000000')",
            rusqlite::params![conn.last_insert_rowid(), all, step],
        )
        .unwrap();
    }
    for (n, key) in keys.iter().enumerate() {
        let address = format!("https://a{}.example.com/{}/mcp?token={}", n, key, key);
        conn.execute(
            "INSERT INTO ag_mcp_server (key, source, title, url, description, use_for, enabled,
                 header_names, auth_method, config_rev, created_at, updated_at)
             VALUES (?1, 'custom', ?1, ?2, ?3, ?3, 1, ?4, 'header', 0, 't', 't')",
            rusqlite::params![key, address, all, json!([key]).to_string()],
        )
        .unwrap();
        let pages = json!({
            "SKILL.md": format!("---\nname: {}\ndescription: {}\n---\n\n{}\n", key, key, all),
            format!("{}.md", key): all,
        });
        conn.execute(
            "INSERT INTO ag_uploaded_skill (name, description, files, sha256, uploaded_at)
             VALUES (?1, ?2, ?3, 'x', '2026-07-01 04:30:15.000000')",
            rusqlite::params![key, all, pages.to_string()],
        )
        .unwrap();
    }
    for setting in ["system_prompt", "voice_agent_name"] {
        conn.execute(
            "INSERT OR REPLACE INTO ag_setting (key, value) VALUES (?1, ?2)",
            [setting, &all],
        )
        .unwrap();
    }
    let masker = Masker::read(&t.ctx).unwrap();
    for bot in std::iter::once(None).chain(ids.iter().copied().map(Some)) {
        let scope = Scope {
            bot,
            memory: true,
            chats: true,
        };
        let made = export(&t.ctx, &conn, USER, scope, &masker).unwrap();
        none_of(&keys, &made.file_name, "the file's name");
        for (path, text) in unzipped(&made.data) {
            none_of(&keys, &path, "a path");
            none_of(&keys, &text, &path);
        }
        // What is written can be read again.
        let now = t.ctx.now();
        if let Err(why) = package_of(Upload::File("a.zip".into(), made.data), &masker, now) {
            panic!("{:?}: {:?}", bot, why);
        }
    }
    none_of(&keys, &logs.text(), "the log");
}

/// A password or a token of another service, which this app does not know, is
/// in no part of the file where the text names it (the web's
/// `test_every_common_key_shape_stays_out_of_memory_chats_and_skills`).
#[tokio::test]
async fn no_secret_a_text_names_leaves_in_a_file() {
    let h = desk().await;
    let texts: Vec<String> = NAMED
        .iter()
        .map(|(text, secret)| text.replacen('%', secret, 1))
        .collect();
    let conn = h.ctx().sqlite.conn().unwrap();
    let notes: Vec<String> = texts
        .iter()
        .map(|text| format!("- 2026-06-01 \u{b7} {}", text))
        .collect();
    let said = texts.join("\n");
    for (statement, text) in [
        (
            "INSERT INTO ag_memory (user_id, bot_id, notes, archive, forgotten, revision, updated_at)
             VALUES (?1, 0, ?2, ?2, '', 1, '2026-07-01 04:30:15.000000')",
            notes.join("\n"),
        ),
        (
            "INSERT INTO ag_skill (user_id, bot_id, name, description, body, enabled, revision, created_at, updated_at)
             VALUES (?1, 0, 'plan', 'The plan', ?2, 1, 1, '2026-07-01 04:30:15.000000', '2026-07-01 04:30:15.000000')",
            said.clone(),
        ),
        (
            "INSERT INTO ag_conversation (user_id, title, surface, created_at, updated_at)
             VALUES (?1, ?2, 'chat', '2026-07-01 04:30:15.000000', '2026-07-01 04:30:15.000000')",
            "Saved".to_string(),
        ),
    ] {
        conn.execute(statement, rusqlite::params![USER, text]).unwrap();
    }
    conn.execute(
        "INSERT INTO ag_message (conversation_id, role, content, created_at)
         VALUES (?1, 'assistant', ?2, '2026-07-01 04:30:15.000000')",
        rusqlite::params![conn.last_insert_rowid(), format!("Saved:\n{}", said)],
    )
    .unwrap();
    let scope = Scope {
        bot: None,
        memory: true,
        chats: true,
    };
    let masker = Masker::read(h.ctx()).unwrap();
    let made = export(h.ctx(), &conn, USER, scope, &masker).unwrap();
    let whole: String = unzipped(&made.data)
        .into_iter()
        .map(|(_, text)| text)
        .collect();
    // The notes, the skill and the chat are in it, without the values.
    assert!(whole.contains("Saved:"));
    assert!(whole.matches("x-session-token: [redacted]").count() >= 3);
    for (text, secret) in NAMED {
        assert!(!whole.contains(secret), "{} of {:?}", secret, text);
    }
}

/// A key of this app in a file from elsewhere is masked before the review
/// shows it or a refusal repeats it.
#[tokio::test]
async fn no_key_comes_in_or_is_repeated() {
    let (t, keys) = app_with_every_key();
    let logs = capture_logs();
    let masker = Masker::read(&t.ctx).unwrap();
    let now = chrono::Utc::now();
    for key in &keys {
        let profile = bot_part(
            json!({"name": key, "description": key, "instructions": key}),
            json!({}),
        );
        let note = format!("- 2026-06-01 \u{b7} {}", key);
        let good = agent_file(&[
            ("bots/bot-1/bot.json", profile),
            (
                "bots/bot-1/memory.json",
                json!({"notes": [note], "archive": [note]}),
            ),
            (
                "connectors.json",
                json!({"connectors": [{"key": "a", "source": "custom", "title": key,
                "url": format!("https://a.example.com/{}/mcp", key), "description": key}]}),
            ),
            ("settings.json", json!({"settings": {"system_prompt": key}})),
            (
                "skills/plan/SKILL.md",
                json!(format!(
                    "---\nname: plan\ndescription: {}\n---\n\n{}\n",
                    key, key
                )),
            ),
        ]);
        let package = package_of(Upload::File("a.zip".into(), good), &masker, now).unwrap();
        none_of(
            std::slice::from_ref(key),
            &format!("{:?}", package),
            "what was read",
        );
        // Where a text has no place, the refusal does not repeat it.
        let bad = [
            agent_file(&[(
                "bots/bot-1/bot.json",
                bot_part(json!({"shape": key}), json!({})),
            )]),
            agent_file(&[(
                "bots/bot-1/bot.json",
                bot_part(json!({"toolkits": key}), json!({})),
            )]),
            key.clone().into_bytes(),
        ];
        for file in bad {
            match package_of(Upload::File("a.zip".into(), file), &masker, now) {
                Err(Stop::Refused(why)) => none_of(std::slice::from_ref(key), &why, "a refusal"),
                other => panic!("{:?}", other.map(|package| package.label)),
            }
        }
    }
    none_of(&keys, &logs.text(), "the log");
}

/// While the saved keys cannot be read nothing is exported or read in.
#[tokio::test]
async fn nothing_moves_while_the_keys_cannot_be_read() {
    let h = desk().await;
    let conn = h.ctx().sqlite.conn().unwrap();
    crate::agent::models::secrets::set(
        &conn,
        &h.ctx().security,
        "provider:openai",
        "planted-value-1234",
    )
    .unwrap();
    // A value is sealed to the name it is saved under.
    conn.execute("UPDATE ag_secret SET name = 'provider:other'", [])
        .unwrap();
    drop(conn);
    let before = rows(h.ctx());
    let (status, body) = h.json("GET", &format!("{}/export", API), None).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{}", body);
    let (status, body) = sent(&h, "check", &[("file", "a.zip")], WEB_EXPORT.to_vec()).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{}", body);
    assert_eq!(rows(h.ctx()), before);
}
