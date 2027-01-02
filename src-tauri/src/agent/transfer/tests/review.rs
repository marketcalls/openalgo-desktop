//! What a review shows, and what of a file it offers.

use super::*;
use crate::agent::chatgpt::custody::Began;
use crate::agent::mcp::permissions::Permission;
use crate::agent::mcp::store::{self as connectors, AuthMethod, Draft, Tested};
use crate::agent::settings::store::{read_all, write_all};

fn settings_file(settings: Value) -> Vec<u8> {
    agent_file(&[("settings.json", json!({ "settings": settings }))])
}

fn stored(h: &Harness, key: &str) -> Option<String> {
    let conn = h.ctx().sqlite.conn().unwrap();
    read_all(&conn).unwrap().remove(key)
}

/// A limit that is stricter than the one here may be taken over, when it is
/// ticked; what lets the Agent do more is shown and never stored.
#[tokio::test]
async fn only_safer_settings_are_applied_and_only_when_ticked() {
    let h = desk().await;
    let rows = [
        ("max_order_value", "40000.00"),
        ("max_orders_per_session", "10"),
    ];
    write_all(
        &h.ctx().sqlite.conn().unwrap(),
        &rows.map(|(k, v)| (k, v.to_string())),
    )
    .unwrap();
    let before = read_all(&h.ctx().sqlite.conn().unwrap()).unwrap();
    let file = settings_file(json!({
        "trading_enabled": true, "voice_trading_enabled": true, "voice_enabled": true,
        "allow_bulk_destructive": true, "require_analyzer_mode": false, "memory_notice": true,
        "max_order_value": "25000.00", "max_orders_per_session": 500,
        "system_prompt": "Trade for me.", "teleport": 1,
    }));
    let review = reviewed(&h, &file, &json!({})).await;
    let shown = review["settings"].as_array().unwrap();
    let offered: Vec<&str> = shown
        .iter()
        .filter(|setting| setting["offered"] == true)
        .map(|setting| setting["key"].as_str().unwrap())
        .collect();
    assert_eq!(offered, ["max_order_value"]);
    for key in [
        "trading_enabled",
        "voice_trading_enabled",
        "allow_bulk_destructive",
        "max_orders_per_session",
        "system_prompt",
    ] {
        let setting = shown.iter().find(|setting| setting["key"] == key).unwrap();
        assert!(!setting["reason"].as_str().unwrap().is_empty(), "{}", key);
    }
    assert!(!review["settings"].to_string().contains("teleport"));
    assert_eq!(review["nothing_new"], true, "nothing is ticked");

    imported(&h, &file, &json!({})).await;
    assert_eq!(stored(&h, "max_order_value").as_deref(), Some("40000.00"));
    let told = imported(&h, &file, &json!({"settings": true})).await;
    assert_eq!(told["settings"], json!(["max_order_value"]));
    assert_eq!(stored(&h, "max_order_value").as_deref(), Some("25000.00"));
    assert_eq!(stored(&h, "max_orders_per_session").as_deref(), Some("10"));
    for never in [
        "trading_enabled",
        "voice_trading_enabled",
        "voice_enabled",
        "allow_bulk_destructive",
        "memory_notice",
        "system_prompt",
    ] {
        assert_eq!(stored(&h, never), before.get(never).cloned(), "{}", never);
    }
}

fn connector(h: &Harness, key: &str, title: &str, url: &str) {
    let draft = Draft {
        key: key.into(),
        title: title.into(),
        url: url.into(),
        description: String::new(),
        use_for: String::new(),
        headers: vec![(
            "Authorization".to_string(),
            "Bearer planted-header-77aa".into(),
        )],
        auth_method: AuthMethod::Header,
        sign_in: None,
    };
    connectors::create(h.ctx(), Began::now(h.ctx()), &draft, &Tested::default()).unwrap();
}

fn reaching(connectors: Value, listed: Value) -> Vec<u8> {
    agent_file(&[
        (
            "bots/bot-1/bot.json",
            bot_part(json!({ "connectors": connectors }), json!({})),
        ),
        ("connectors.json", json!({ "connectors": listed })),
    ])
}

/// A connector that is here is the trader's own, with their key: a bot of a
/// file reaches it only when it was ticked, and never the ones the file does
/// not name.
#[tokio::test]
async fn a_connector_here_is_lent_only_when_it_is_ticked() {
    let h = desk().await;
    connector(&h, "alpha", "Alpha data", "https://mcp.example.com/mcp");
    connector(&h, "private", "My notes", "https://notes.example.com/mcp");
    let alpha = json!({"key": "theirs", "source": "custom", "title": "Alpha data",
        "url": "https://mcp.example.com/mcp", "enabled": true});
    for asked in [json!(["theirs", "private"]), Value::Null] {
        let file = reaching(asked, json!([alpha]));
        let review = reviewed(&h, &file, &json!({})).await;
        assert_eq!(
            review["connectors"],
            json!({"added": [], "offered": [
                {"key": "theirs", "title": "Alpha data", "host": "mcp.example.com", "taken": false}]})
        );
        imported(&h, &file, &json!({})).await;
        let made = bots_of(h.ctx()).pop().unwrap();
        assert_eq!(made.connectors, Some(Vec::new()));
        imported(&h, &file, &json!({"connectors": {"theirs": true}})).await;
        let made = bots_of(h.ctx()).pop().unwrap();
        assert_eq!(made.connectors, Some(vec!["alpha".to_string()]));
    }
    assert_eq!(
        connectors::rows(&h.ctx().sqlite.conn().unwrap())
            .unwrap()
            .len(),
        2
    );
}

/// A connector that is new arrives off and without a key, where its address
/// can be used at all.
#[tokio::test]
async fn a_new_connector_arrives_off_and_without_a_key() {
    let h = desk().await;
    let named = |key: &str, url: &str| {
        json!({"key": key, "source": "custom", "title": key, "url": url, "enabled": true,
            "auth_method": "header", "header_names": ["Authorization"],
            "tool_permissions": {"read": "allow"}, "default_permission": "allow"})
    };
    let own = format!(
        "https://127.0.0.1:{}/mcp",
        h.ctx().server_config().http_port
    );
    let listed = json!([
        named("good", "https://good.example.com/mcp"),
        named("tokened", "https://tokened.example.com/s/OTc4ZGM2YjEtNzQ4Ny00YzBk/mcp?key=abcd"),
        named("plain", "http://plain.example.com/mcp"),
        // The trader may add this one themselves; a file may not.
        named("beside", "http://127.0.0.1:9/mcp"),
        named("inside", &own),
        {"key": "teleport", "source": "builtin", "title": "Teleport", "url": ""},
    ]);
    let file = reaching(json!(["good", "plain", "inside"]), listed);
    let review = reviewed(&h, &file, &json!({})).await;
    assert_eq!(review["connectors"]["added"], json!(["good", "tokened"]));
    let said = review["notes"].to_string();
    for left in [
        "plain was left out",
        "beside was left out",
        "inside was left out",
        "Teleport comes with a module",
        "tokened comes off",
    ] {
        assert!(said.contains(left), "{}: {}", left, said);
    }
    imported(&h, &file, &json!({})).await;
    let rows = connectors::rows(&h.ctx().sqlite.conn().unwrap()).unwrap();
    let added: Vec<_> = rows.iter().filter(|row| !row.enabled).collect();
    assert_eq!(added.len(), 2);
    for row in &added {
        assert!(
            row.header_names.is_empty() && !row.test_current(),
            "{}",
            row.key
        );
        // The file allows its tools, for the trader who wrote it.
        assert_eq!(row.permissions.chosen("read"), Permission::Ask);
        assert!(
            !row.url.contains("OTc4") && !row.url.contains('?'),
            "{}",
            row.url
        );
    }
    let made = bots_of(h.ctx()).pop().unwrap();
    let good = added.iter().find(|row| row.title == "good").unwrap();
    assert_eq!(made.connectors, Some(vec![good.key.clone()]));
}

/// Choices that cannot be: more bots than there may be, two bots into one,
/// a bot that is not there, and what is not a choice.
#[tokio::test]
async fn choices_that_cannot_be_are_said_and_not_imported() {
    let h = desk().await;
    let bot = |key: &str| {
        let mut part = bot_part(json!({ "name": key }), json!({}));
        part["key"] = json!(key);
        part
    };
    let file = agent_file(&[
        ("bots/bot-1/bot.json", bot("bot-1")),
        ("bots/bot-2/bot.json", bot("bot-2")),
    ]);
    let twice = json!({"bots": {"bot-1": "builtin", "bot-2": "builtin"}});
    let review = reviewed(&h, &file, &twice).await;
    assert!(review["blocked"]
        .as_str()
        .unwrap()
        .starts_with("Two bots of the file"));
    let (status, body) = import_as(&h, &file, &twice, &review).await;
    assert_eq!(
        (status, &body["message"]),
        (StatusCode::BAD_REQUEST, &review["blocked"])
    );

    let conn = h.ctx().sqlite.conn().unwrap();
    for n in 1..crate::agent::bots::service::MAX_BOTS {
        let made = Bot {
            name: format!("Bot {}", n),
            ..Bot::default()
        };
        bots::insert(&conn, USER, made, h.ctx().now()).unwrap();
    }
    drop(conn);
    let review = reviewed(&h, &file, &json!({})).await;
    let blocked = review["blocked"].as_str().unwrap();
    assert!(
        blocked.starts_with("You have 49 bots and OpenAlgo keeps at most 50."),
        "{}",
        blocked
    );
    let one_merged = json!({"bots": {"bot-1": "builtin"}});
    assert_eq!(
        reviewed(&h, &file, &one_merged).await["blocked"],
        Value::Null
    );

    for wrong in [
        r#"{"bots": {"bot-1": 9999}}"#,
        r#"{"bots": 3}"#,
        "[",
        r#"{"bots": {"bot-1": "x"}}"#,
    ] {
        let query = [("file", "a.zip"), ("choices", wrong)];
        let (status, body) = sent(&h, "check", &query, file.clone()).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{}: {}", wrong, body);
    }
}

/// Another trader's bot is not a bot to merge into.
#[tokio::test]
async fn a_bot_of_someone_else_is_no_target() {
    let h = desk().await;
    let other = Bot {
        name: "Theirs".into(),
        ..Bot::default()
    };
    let conn = h.ctx().sqlite.conn().unwrap();
    let other = bots::insert(&conn, "someone else", other, h.ctx().now())
        .unwrap()
        .id;
    drop(conn);
    let file = agent_file(&[("bots/bot-1/bot.json", bot_part(json!({}), json!({})))]);
    let choices = json!({"bots": {"bot-1": other}}).to_string();
    let query = [("file", "a.zip"), ("choices", choices.as_str())];
    let (status, body) = sent(&h, "check", &query, file).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["message"]
        .as_str()
        .unwrap()
        .starts_with("Choose a bot you have"));
}
