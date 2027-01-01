//! Slack and Discord connected and disconnected from the settings page, and
//! their connections from there on (the web's `test_agent_chat_app_routes.py`,
//! `_lifecycle.py` and `_socket.py`): whose tokens are kept, and that a
//! connection that was ended hands over nothing more.

use super::own_bots::{
    discord_token, one, tokens, OwnBots, ANOTHER_BOT_TOKEN, APPLICATION, APP_TOKEN, BOT_TOKEN,
    PICKED,
};
use crate::agent::chat::tests::within;
use crate::agent::chat_apps::messenger;
use crate::agent::leaving::masked;
use crate::messaging::channels::ChannelName;
use axum::http::StatusCode;
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use std::time::Duration;

const SLACK_SOCKET: &str = "POST /slack/apps.connections.open";
const LOST: &str = "The connection dropped. OpenAlgo connects again by itself.";

/// Nothing of `app` is kept.
fn is_forgotten(b: &OwnBots, app: &str) -> bool {
    let conn = b.h.ctx().sqlite.conn().unwrap();
    let rows =
        |sql: &str, like: String| -> i64 { conn.query_row(sql, [like], |r| r.get(0)).unwrap() };
    let secrets = "SELECT COUNT(*) FROM ag_secret WHERE name LIKE ?1";
    let settings = "SELECT COUNT(*) FROM ag_setting WHERE key LIKE ?1";
    rows(secrets, format!("chat_app:{}:%", app)) == 0
        && rows(settings, format!("chat_app_{}%", app)) == 0
}

/// What the bot asked Discord to be sent, for each connection.
fn intents(b: &OwnBots) -> Vec<u64> {
    let frames = b.fake.frames();
    let identified = frames.iter().filter(|f| f["op"] == 2);
    identified
        .map(|f| f["d"]["intents"].as_u64().unwrap())
        .collect()
}

/// The web's `test_slack_tokens_are_checked_sealed_and_the_connection_started`.
#[tokio::test]
async fn slack_is_asked_about_its_tokens_and_connected() {
    let b = OwnBots::new(vec![]).await;
    let (s, v) = b.put("slack", tokens("slack")).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert_eq!(v["data"]["tokens"], "set");
    assert_eq!(v["data"]["running"], true);
    b.connected("slack").await;
    assert_eq!(
        b.standing("slack").await,
        json!({
            "tokens": "set",
            "bot_name": "openalgo",
            "workspace": "Desk",
            "channel_id": null,
            "running": true,
            "connected": true,
            "problem": null,
        })
    );
    // Each token went to the call it is for, in the header.
    let asked = b.fake.of("POST /slack/auth.test");
    assert_eq!(asked[0].with, format!("Bearer {}", BOT_TOKEN));
    for socket in b.fake.of(SLACK_SOCKET) {
        assert_eq!(socket.with, format!("Bearer {}", APP_TOKEN));
    }
    assert!(b.fake.frames().is_empty(), "nothing was asked over it");
}

/// The web's `test_a_discord_token_is_checked_sealed_and_the_connection_started`,
/// `test_it_identifies_with_direct_messages_only_when_no_channel_is_picked` and
/// `test_ready_registers_the_slash_commands_once`.
#[tokio::test]
async fn discord_is_asked_about_its_token_and_connected() {
    let b = OwnBots::new(vec![]).await;
    b.connect("discord").await;
    assert_eq!(b.standing("discord").await["bot_name"], "openalgo");
    assert_eq!(intents(&b), [1 << 12]);
    let token = discord_token("TOKEN");
    assert_eq!(b.fake.frames()[0]["d"]["token"], json!(token));
    for asked in b.fake.all() {
        assert_eq!(asked.with, format!("Bot {}", token), "{}", asked.what);
    }
    let commands = format!("PUT /discord/applications/{}/commands", APPLICATION);
    b.fake.asked(&commands, 1).await;
    // Once since the start, however often it connects.
    b.connect("discord").await;
    b.fake.opened(2).await;
    b.a_moment().await;
    assert_eq!(b.fake.of(&commands).len(), 1);
}

/// The web's `test_no_token_is_ever_returned_or_stored_in_the_clear` and
/// `test_saved_tokens_are_masked_in_logs_and_outgoing_text`.
#[tokio::test]
async fn no_token_is_shown_kept_in_the_clear_or_sent() {
    let b = OwnBots::new(vec![]).await;
    let (_, slack) = b.put("slack", tokens("slack")).await;
    let (_, discord) = b.put("discord", tokens("discord")).await;
    let listed = b.listed().await;
    let seen = [slack.to_string(), discord.to_string(), listed.to_string()];
    let kept: Vec<Vec<u8>> = {
        let conn = b.h.ctx().sqlite.conn().unwrap();
        let sql = "SELECT CAST(value AS BLOB) FROM ag_setting
                   UNION ALL SELECT CAST(ciphertext AS BLOB) FROM ag_secret";
        let mut asked = conn.prepare(sql).unwrap();
        let rows = asked.query_map([], |r| r.get(0)).unwrap();
        let values = rows.map(Result::unwrap).collect();
        values
    };
    assert!(kept.len() >= 5, "{}", kept.len());
    let discord = discord_token("TOKEN");
    for token in [APP_TOKEN, BOT_TOKEN, &discord] {
        assert!(seen.iter().all(|text| !text.contains(token)));
        for value in &kept {
            assert!(!String::from_utf8_lossy(value).contains(token));
        }
        let said = masked(b.h.ctx(), &format!("the token is {}", token));
        assert!(!said.contains(token), "{}", said);
    }
}

/// The web's
/// `test_a_token_of_the_wrong_shape_is_refused_before_asking_the_platform`.
#[tokio::test]
async fn what_is_no_token_of_the_app_is_not_sent_to_it() {
    let b = OwnBots::new(vec![]).await;
    for (app, tokens) in [
        (
            "slack",
            json!({"app_token": BOT_TOKEN, "bot_token": BOT_TOKEN}),
        ),
        (
            "slack",
            json!({"app_token": APP_TOKEN, "bot_token": "xoxp-TEST-TOKEN-USER"}),
        ),
        ("slack", json!({"bot_token": BOT_TOKEN})),
        ("discord", json!({"bot_token": "not a token"})),
        (
            "discord",
            json!({"bot_token": discord_token("TOKEN"), "extra": "zq9"}),
        ),
        ("discord", json!({"bot_token": 12})),
    ] {
        let (s, v) = b.put(app, json!({"tokens": tokens})).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{}", v);
        let why = v["message"].as_str().unwrap();
        for token in tokens.as_object().unwrap().values() {
            let token = token.as_str().unwrap_or("12");
            assert!(!why.contains(token), "{}", why);
        }
        assert!(is_forgotten(&b, app));
    }
    for body in [json!({}), json!({"tokens": "xoxb"})] {
        assert_eq!(b.put("slack", body).await.0, StatusCode::BAD_REQUEST);
    }
    assert!(b.fake.all().is_empty());
}

/// The web's `test_tokens_the_platform_refuses_are_not_saved`.
#[tokio::test]
async fn tokens_the_app_does_not_take_are_not_kept() {
    let b = OwnBots::new(vec![]).await;
    let refused = json!({"ok": false, "error": "invalid_auth"});
    for (app, asked, status, answer, says) in [
        (
            "slack",
            "POST /slack/auth.test",
            200,
            &refused,
            "the bot token",
        ),
        ("slack", SLACK_SOCKET, 200, &refused, "the app-level token"),
        (
            "slack",
            "POST /slack/auth.test",
            500,
            &Value::Null,
            "could not reach Slack",
        ),
        (
            "discord",
            "GET /discord/users/@me",
            401,
            &json!({}),
            "the bot token",
        ),
        (
            "discord",
            "GET /discord/applications/@me",
            503,
            &json!({}),
            "could not reach Discord",
        ),
        // An answer that does not say whose bot it is.
        (
            "discord",
            "GET /discord/users/@me",
            200,
            &json!({}),
            "the bot token",
        ),
        (
            "slack",
            "POST /slack/auth.test",
            200,
            &json!({"ok": true}),
            "the bot token",
        ),
    ] {
        b.fake.next(asked, status, answer.clone());
        let (s, v) = b.put(app, tokens(app)).await;
        assert_eq!(s, StatusCode::CONFLICT, "{}", v);
        let why = v["message"].as_str().unwrap();
        assert!(why.contains(says), "{}: {}", asked, why);
        assert!(is_forgotten(&b, app), "{}", asked);
        assert_eq!(b.standing(app).await["tokens"], "missing");
    }
    assert_eq!(b.fake.sockets().0, 0);
}

/// Refused, new tokens change nothing of the connection that runs.
#[tokio::test]
async fn refused_tokens_leave_the_connection_as_it_is() {
    let b = OwnBots::new(vec![]).await;
    b.connect("slack").await;
    let no = json!({"ok": false, "error": "invalid_auth"});
    b.fake.next("POST /slack/auth.test", 200, no);
    let another = json!({"tokens": {"app_token": APP_TOKEN, "bot_token": ANOTHER_BOT_TOKEN}});
    assert_eq!(b.put("slack", another).await.0, StatusCode::CONFLICT);
    assert_eq!(b.standing("slack").await["connected"], true);
    assert_eq!(b.fake.sockets(), (1, 0));
}

/// The web's `test_an_unknown_app_is_not_found` and
/// `test_slack_has_no_channel_to_pick`.
#[tokio::test]
async fn only_slack_and_discord_are_connected_here() {
    let b = OwnBots::new(vec![]).await;
    for app in ["teams", "telegram", "whatsapp"] {
        for (method, body) in [
            ("PUT", Some(tokens("slack"))),
            ("PATCH", Some(json!({"channel_id": null}))),
            ("DELETE", None),
        ] {
            let (s, v) = b.h.json(method, &one(app), body).await;
            assert_eq!(s, StatusCode::NOT_FOUND, "{} {}: {}", method, app, v);
        }
    }
    let to = json!({"channel_id": PICKED});
    let (s, _) = b.h.json("PATCH", &one("slack"), Some(to)).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}

/// The web's `TestTheDiscordChannel`.
#[tokio::test]
async fn the_picked_channel_is_asked_for_kept_and_cleared() {
    let b = OwnBots::new(vec![]).await;
    let pick = async |id: Value| {
        let to = json!({"channel_id": id});
        b.h.json("PATCH", &one("discord"), Some(to)).await
    };
    let (s, v) = pick(json!(PICKED)).await;
    assert_eq!(
        (s, &v["message"]),
        (
            StatusCode::CONFLICT,
            &json!("Connect it first, then pick the channel.")
        )
    );
    b.connect("discord").await;
    for wrong in [
        json!("general"),
        json!("12"),
        json!(666_666_666_666_666_666_u64),
        json!("1".repeat(30)),
    ] {
        assert_eq!(pick(wrong).await.0, StatusCode::BAD_REQUEST);
    }
    let (s, v) = pick(json!(PICKED)).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert_eq!(v["data"]["channel_id"], PICKED);
    b.connected("discord").await;
    b.fake.sockets_left(1).await;
    // Connected again with the same bot it stays; another bot has none.
    b.connect("discord").await;
    assert_eq!(b.standing("discord").await["channel_id"], PICKED);
    assert_eq!(pick(Value::Null).await.0, StatusCode::OK);
    b.connected("discord").await;
    assert_eq!(b.standing("discord").await["channel_id"], Value::Null);
    let all = (1 << 12) | (1 << 9) | (1 << 15);
    assert_eq!(intents(&b), [1 << 12, all, all, 1 << 12]);

    pick(json!(PICKED)).await;
    let another = json!({"tokens": {"bot_token": discord_token("OTHER")}});
    assert_eq!(b.put("discord", another).await.0, StatusCode::OK);
    assert_eq!(b.standing("discord").await["channel_id"], Value::Null);
}

/// The web's `TestPairingCodes`.
#[tokio::test]
async fn a_code_is_for_a_bot_that_runs() {
    let b = OwnBots::new(vec![]).await;
    for app in ["slack", "discord"] {
        let path = format!("/agent/api/channels/{}/code", app);
        let (s, v) = b.h.json("POST", &path, None).await;
        assert_eq!(s, StatusCode::CONFLICT);
        assert!(v["message"].as_str().unwrap().starts_with("Connect "));
        b.connect(app).await;
        let (s, v) = b.h.json("POST", &path, None).await;
        assert_eq!(s, StatusCode::OK, "{}", v);
        assert_eq!(v["data"]["bot_username"], "openalgo");
    }
    // WhatsApp has no bot to send one to, whichever other runs.
    let path = "/agent/api/channels/whatsapp/code";
    assert_eq!(b.h.json("POST", path, None).await.0, StatusCode::CONFLICT);
}

/// The web's `test_disconnect_stops_removes_the_tokens_and_ends_the_pairing`
/// and `test_disconnecting_one_app_leaves_the_others`.
#[tokio::test]
async fn disconnected_nothing_of_it_is_left() {
    let b = OwnBots::new(vec![]).await;
    b.connect("slack").await;
    b.pair_slack().await;
    b.connect("discord").await;
    b.pair_discord().await;
    let account = b.account(ChannelName::Slack);
    assert!(messenger::to(b.h.ctx(), &account).await.is_some());

    let (s, v) = b.h.json("DELETE", &one("slack"), None).await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert_eq!(v["data"]["tokens"], "missing");
    assert_eq!(v["data"]["running"], false);
    assert!(is_forgotten(&b, "slack"));
    assert!(messenger::to(b.h.ctx(), &account).await.is_none());
    b.fake.sockets_left(1).await;
    let left = b.pairings().await;
    assert_eq!(left.len(), 1);
    assert_eq!(left[0]["kind"], "discord");
    assert_eq!(b.standing("discord").await["connected"], true);
}

/// The web's `test_over_a_connect_still_checking_its_tokens`.
#[tokio::test]
async fn a_disconnect_wins_over_a_connect_that_still_checks() {
    let b = OwnBots::new(vec![]).await;
    let go_on = b.fake.holds(SLACK_SOCKET);
    let connecting = b.put("slack", tokens("slack"));
    let disconnecting = async {
        b.fake.asked(SLACK_SOCKET, 1).await;
        let (s, _) = b.h.json("DELETE", &one("slack"), None).await;
        assert_eq!(s, StatusCode::OK);
        go_on.notify_one();
    };
    let ((s, v), ()) = tokio::join!(connecting, disconnecting);
    assert_eq!(s, StatusCode::CONFLICT, "{}", v);
    assert!(is_forgotten(&b, "slack"));
    assert_eq!(b.standing("slack").await["running"], false);
    assert_eq!(b.fake.sockets().0, 0);
}

/// The web's `test_two_starts_at_once_leave_one_connection_and_a_stop_leaves_none`.
#[tokio::test]
async fn two_connects_at_once_leave_one_connection() {
    let b = OwnBots::new(vec![]).await;
    let ((one_, _), (two, _)) = tokio::join!(
        b.put("discord", tokens("discord")),
        b.put("discord", tokens("discord")),
    );
    assert_eq!((one_, two), (StatusCode::OK, StatusCode::OK));
    b.connected("discord").await;
    b.fake.sockets_left(1).await;
    b.a_moment().await;
    let (opened, closed) = b.fake.sockets();
    assert_eq!(opened - closed, 1);
    b.signs_out().await;
    b.fake.sockets_left(0).await;
}

/// SECURITY: they run only while somebody is signed in. A sign-out waits
/// until both are over, nothing starts one after it, and the next sign-in
/// opens what is saved.
#[tokio::test]
async fn they_run_only_while_somebody_is_signed_in() {
    let b = OwnBots::new(vec![]).await;
    b.connect("slack").await;
    b.connect("discord").await;
    // One that runs is left alone.
    b.starts_saved().await;
    assert_eq!(b.fake.sockets(), (2, 0));

    b.signs_out().await;
    let connections = b.h.ctx().agent.chat_apps().connections();
    for app in [ChannelName::Slack, ChannelName::Discord] {
        assert!(connections.live(app).is_none());
    }
    b.fake.sockets_left(0).await;
    b.starts_saved().await;
    b.a_moment().await;
    assert_eq!(b.fake.sockets().0, 2, "nobody is signed in");
}

/// The quit closes them too, and none is opened after it.
#[tokio::test]
async fn the_quit_closes_them() {
    let b = OwnBots::new(vec![]).await;
    b.connect("discord").await;
    b.h.ctx().shutdown().await;
    b.fake.sockets_left(0).await;
    b.starts_saved().await;
    b.a_moment().await;
    assert_eq!(b.fake.sockets().0, 1);
}

/// The web's `test_saved_connections_start_with_the_server`, which here is a
/// sign-in.
#[tokio::test]
async fn what_is_saved_is_opened_at_a_sign_in() {
    let b = OwnBots::new(vec![]).await;
    b.connect("discord").await;
    b.h.ctx().agent.close_chat_apps().await;
    b.fake.sockets_left(0).await;
    b.starts_saved().await;
    b.connected("discord").await;
    assert_eq!(b.fake.sockets().0, 2);
    assert_eq!(b.standing("slack").await["running"], false);
}

/// The web's `test_a_disconnect_envelope_opens_a_new_socket` and
/// `test_reconnect_closes_the_socket_and_identifies_on_a_new_one`.
#[tokio::test]
async fn a_new_socket_is_opened_when_the_app_asks_for_one() {
    for (app, asks) in [
        (
            "slack",
            json!({"type": "disconnect", "reason": "refresh_requested"}),
        ),
        ("discord", json!({"op": 7})),
        ("discord", json!({"op": 9, "d": false})),
    ] {
        let b = OwnBots::new(vec![]).await;
        b.connect(app).await;
        b.fake.sends(&asks);
        b.fake.opened(2).await;
        b.fake.sockets_left(1).await;
        b.connected(app).await;
        assert_eq!(b.standing(app).await["problem"], Value::Null);
    }
}

/// The web's `test_a_dropped_connection_tries_again_and_says_so`.
#[tokio::test]
async fn a_connection_that_dropped_says_so_and_is_opened_again() {
    let b = OwnBots::new(vec![]).await;
    b.connect("slack").await;
    // Slack gives no socket for a moment.
    let go_on = b.fake.holds(SLACK_SOCKET);
    b.fake.hangs_up(1011);
    b.fake.asked(SLACK_SOCKET, 3).await;
    let now = b.standing("slack").await;
    assert_eq!(now["running"], true);
    assert_eq!(now["connected"], false);
    assert_eq!(now["problem"], LOST);
    go_on.notify_one();
    b.connected("slack").await;
    assert_eq!(b.standing("slack").await["problem"], Value::Null);
}

/// The web's `test_a_refused_app_token_stops_for_good_and_says_why`,
/// `test_a_refused_token_stops_for_good_and_says_why` and
/// `test_intents_not_turned_on_stop_for_good_and_say_which`.
#[tokio::test]
async fn a_connection_the_app_refuses_is_over() {
    for (app, code, says) in [
        ("slack", 0, "app-level token"),
        ("discord", 4004, "the bot token"),
        ("discord", 4013, "Message Content"),
        ("discord", 4014, "Message Content"),
    ] {
        let b = OwnBots::new(vec![]).await;
        b.connect(app).await;
        let before = b.fake.all().len();
        if code == 0 {
            let no = json!({"ok": false, "error": "token_revoked"});
            b.fake.next(SLACK_SOCKET, 200, no);
            b.fake.sends(&json!({"type": "disconnect"}));
        } else {
            b.fake.hangs_up(code);
        }
        let over = async {
            while b.standing(app).await["running"] == true {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        within("the connection to be over", over).await;
        let now = b.standing(app).await;
        assert_eq!(now["connected"], false);
        assert!(now["problem"].as_str().unwrap().contains(says), "{}", now);
        b.a_moment().await;
        assert_eq!(b.fake.sockets().0, 1, "it is not tried again");
        let asked = b.fake.all().len() - before;
        assert!(asked <= 2, "{}: {}", app, asked);
    }
}

/// The web's `test_a_heartbeat_asked_for_is_sent_with_the_last_sequence`.
#[tokio::test]
async fn discord_hears_the_number_of_the_newest_event() {
    let b = OwnBots::new(vec![]).await;
    b.connect("discord").await;
    let beats = |f: &Value| f["op"] == 1;
    b.fake.sends(&json!({"op": 1}));
    assert_eq!(b.fake.heard(1, beats).await[0], json!({"op": 1, "d": 1}));
    b.fake
        .sends(&json!({"op": 0, "t": "TYPING_START", "s": 42, "d": {}}));
    b.fake.sends(&json!({"op": 1}));
    assert_eq!(b.fake.heard(2, beats).await[1], json!({"op": 1, "d": 42}));
}

/// A line on which Discord no longer takes a heartbeat is dead, however open
/// its socket looks.
#[tokio::test]
async fn a_heartbeat_that_is_not_taken_opens_a_new_socket() {
    let b = OwnBots::new(vec![]).await;
    b.fake.deaf.store(true, Ordering::SeqCst);
    *b.fake.beats_every.lock() = 60;
    b.connect("discord").await;
    b.fake.opened(2).await;
}

/// Slack is told within its three seconds that an envelope arrived, whatever
/// is being done; and one that comes again is not read again.
#[tokio::test]
async fn an_envelope_is_acknowledged_before_it_is_read() {
    let b = OwnBots::new(vec![]).await;
    b.connect("slack").await;
    // Nothing that is read gets on.
    b.fake.holds("POST /slack/chat.postMessage");
    for n in ["one", "two", "three"] {
        b.fake.sends(&json!({
            "type": "events_api",
            "envelope_id": n,
            "payload": {"event_id": n, "event": {
                "type": "message", "channel_type": "im", "user": "U1", "channel": "D1",
                "text": "pair",
            }},
        }));
    }
    let taken = b.fake.heard(3, |f| f["envelope_id"].is_string()).await;
    let taken: Vec<&str> = taken
        .iter()
        .map(|f| f["envelope_id"].as_str().unwrap())
        .collect();
    assert_eq!(taken, ["one", "two", "three"]);
    // And what waits does not keep a sign-out waiting.
    tokio::time::timeout(Duration::from_secs(5), b.signs_out())
        .await
        .unwrap();
    b.fake.sockets_left(0).await;
}
