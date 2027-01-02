//! The chat apps the trader paired stay on this computer: nothing of them goes
//! out in a file, and no file changes one.

use super::*;
use crate::agent::chat_apps::tests::own_bots::{
    discord_says, discord_token, typed, OwnBots, BOT, DIRECT, TRADER,
};
use crate::agent::testing::Reply;
use crate::messaging::channels::ChannelName;

/// A trader who wrote from Discord, and whose account there trades with their
/// bot "Desk".
async fn paired() -> (OwnBots, i64) {
    let b = OwnBots::new(vec![Reply::Text(vec!["It is up."])]).await;
    b.connect("discord").await;
    b.pair_discord().await;
    b.fake.sends(&typed(TRADER, DIRECT, "How is SBIN?"));
    b.fake.asked(&discord_says(DIRECT), 2).await;
    b.settled(ChannelName::Discord).await;
    let (s, v) =
        b.h.json("POST", "/agent/api/bots", Some(json!({"name": "Desk"})))
            .await;
    assert_eq!(s, StatusCode::CREATED, "{}", v);
    let desk = v["data"]["id"].as_i64().unwrap();
    b.fake.sends(&typed(TRADER, DIRECT, "bot 2"));
    b.fake.asked(&discord_says(DIRECT), 3).await;
    b.switch("discord", json!({"trading": true})).await;
    assert_eq!(b.pairings().await[0]["bot_id"], desk);
    (b, desk)
}

/// Every row of the chat apps, as it is stored.
fn stored(app: &AppState) -> Vec<String> {
    let conn = app.sqlite.conn().unwrap();
    let mut all = Vec::new();
    for sql in [
        "SELECT json_array(id, user_id, kind, external_id, chat_id, through, bot_id,
                           conversation_id, enabled, trading, switched) FROM ag_channel",
        "SELECT json_array(name, hex(ciphertext)) FROM ag_secret",
        "SELECT json_array(key, value) FROM ag_setting WHERE key LIKE 'chat_app%'",
    ] {
        let mut rows = conn.prepare(sql).unwrap();
        let rows = rows.query_map([], |r| r.get::<_, String>(0)).unwrap();
        all.extend(rows.map(|row| row.unwrap()));
    }
    all
}

/// SECURITY: whoever reads the file learns no token, no account and no code,
/// and not that there is a pairing.
#[tokio::test]
async fn nothing_of_a_pairing_leaves_in_a_file() {
    let (b, desk) = paired().await;
    let code = b.code("discord").await;
    let token = discord_token("TOKEN");
    for query in ["?chats=1".to_string(), format!("?bot={}&chats=1", desk)] {
        let (_, data) = exported(&b.h, &query).await;
        let parts = unzipped(&data);
        assert!(!parts.is_empty());
        for (path, text) in parts {
            for kept in [
                token.as_str(),
                TRADER,
                DIRECT,
                BOT,
                &code,
                "chat_app",
                "discord",
            ] {
                assert!(!text.contains(kept), "{} holds {}", path, kept);
            }
        }
    }
}

/// SECURITY: a file pairs nobody, turns no trading on and brings no token, and
/// a bot that came with it is the bot of no pairing.
#[tokio::test]
async fn a_file_changes_no_pairing() {
    let (b, desk) = paired().await;
    let before = stored(b.h.ctx());
    assert!(before.len() > 2, "{:?}", before);
    let (_, whole) = exported(&b.h, "?chats=1").await;
    let another = json!({
        "chat_app_discord": "{\"channel_id\": \"500000000000000009\"}",
        "chat_app_slack": "{}",
        "max_order_value": "1000",
    });
    let crafted = agent_file(&[
        ("bots/bot-1/bot.json", bot_part(json!({}), json!({}))),
        ("settings.json", json!({ "settings": another })),
    ]);
    for (file, choices) in [
        (whole, json!({})),
        (crafted.clone(), json!({"settings": true})),
        (crafted, json!({"bots": {"bot-1": desk}})),
    ] {
        imported(&b.h, &file, &choices).await;
        assert_eq!(stored(b.h.ctx()), before);
    }
    assert!(bots_of(b.h.ctx()).len() > 2, "bots came with the files");
    let account = b.account(ChannelName::Discord);
    assert_eq!(account.id, TRADER);
    assert_eq!(b.pairings().await[0]["bot_id"], desk);
}
