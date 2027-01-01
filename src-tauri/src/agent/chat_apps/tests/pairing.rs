//! Pairing from Telegram and the settings page (the web's `TestPairing`,
//! `TestTheTradingSwitch` and `TestRoutes` in
//! `test/test_agent_chat_apps.py`).

use super::telegram_kit::{message, Telegram, CODE, GROUP, STRANGER, TRADER};
use crate::agent::chat_apps::codes::{LOCKED, WRONG};
use crate::agent::chat_apps::store;
use crate::messaging::channels::ChannelName;
use crate::services::auth_service::AuthService;
use crate::state::AppState;
use axum::http::StatusCode;
use chrono::Duration;
use serde_json::{json, Value};

const ONE: &str = "/agent/api/channels/telegram";

async fn change(t: &Telegram, body: Value) -> (StatusCode, Value) {
    t.h.json("PATCH", ONE, Some(body)).await
}

/// The web's `test_pair_and_unpair_from_telegram` and
/// `test_the_page_makes_a_code_and_lists_the_pairing`.
#[tokio::test]
async fn a_code_from_the_page_pairs_the_account_that_sends_it() {
    let t = Telegram::new(vec![]).await;
    let (_, listed) = t.h.json("GET", "/agent/api/channels", None).await;
    assert_eq!(
        listed,
        json!({"status": "success", "data": {
            "channels": [],
            "telegram": {"running": true, "bot_username": "openalgo_test_bot"},
        }})
    );
    let (s, made) = t.h.json("POST", CODE, None).await;
    assert_eq!(s, StatusCode::OK);
    let made = &made["data"];
    assert_eq!(made["bot_username"], "openalgo_test_bot");
    assert!(made["expires_at"].as_str().unwrap().ends_with("+00:00"));
    let typed = format!("/pair {}", made["code"].as_str().unwrap());
    assert_eq!(
        t.told(&typed).await,
        "Paired with OpenAlgo as trader. Messages you send here go to your bots. \
         /unpair ends the pairing."
    );
    let listed = t.listed().await;
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0]["label"], "@trader");
    assert_eq!(listed[0]["trading"], false);
    // The code is spent: another account gets nothing for it.
    t.gets(message(STRANGER, STRANGER, &typed)).await;
    assert_eq!(t.fake.texts().last().unwrap(), WRONG);
    assert_eq!(t.listed().await, listed);

    assert_eq!(
        t.told("/unpair").await,
        "Unpaired. This account no longer reaches your bots."
    );
    assert!(t.listed().await.is_empty());
    assert_eq!(t.told("/unpair").await, "This account is not paired.");
}

/// The web's `test_no_code_says_how` and `test_a_wrong_code_says_so`; after
/// five wrong ones not even the right one counts.
#[tokio::test]
async fn a_code_that_is_missing_or_wrong_says_so() {
    let t = Telegram::new(vec![]).await;
    let how = t.told("/pair").await;
    assert!(how.starts_with("Send /pair and the code"), "{}", how);
    for _ in 0..4 {
        assert_eq!(t.told("/pair ABCD-EFGH-JKMN").await, WRONG);
    }
    assert_eq!(t.told("/pair ABCD-EFGH-JKMN").await, LOCKED);
    let right = format!("/pair {}", t.code().await);
    assert_eq!(t.told(&right).await, LOCKED);
    assert!(t.listed().await.is_empty());
}

/// A group is not answered, whoever writes there. A code sent there ends and
/// pairs nobody, and that is the one thing said.
#[tokio::test]
async fn a_code_sent_in_a_group_ends_and_pairs_nobody() {
    let t = Telegram::new(vec![]).await;
    let typed = format!("/pair {}", t.code().await);
    for text in [
        "/pair",
        "/pair ABCD-EFGH-JKMN",
        "/unpair",
        "/pair@openalgo_test_bot",
    ] {
        t.gets(message(TRADER, GROUP, text)).await;
    }
    assert!(t.fake.texts().is_empty(), "{:?}", t.fake.texts());
    t.gets(message(TRADER, GROUP, &typed)).await;
    let told = t.fake.texts();
    assert_eq!(told.len(), 1);
    assert!(
        told[0].starts_with("That code was sent where others"),
        "{}",
        told[0]
    );
    assert!(t.listed().await.is_empty());
    assert_eq!(t.told(&typed).await, WRONG);
}

/// A paired trader's account is theirs in the private chat only, and nobody
/// else ends the pairing.
#[tokio::test]
async fn nobody_else_ends_the_pairing() {
    let t = Telegram::new(vec![]).await;
    t.pair().await;
    t.gets(message(TRADER, GROUP, "/unpair")).await;
    t.gets(message(STRANGER, STRANGER, "/unpair")).await;
    // Said once an hour to a stranger.
    t.gets(message(STRANGER, STRANGER, "/unpair")).await;
    assert_eq!(t.fake.texts().len(), 2, "{:?}", t.fake.texts());
    assert_eq!(t.listed().await.len(), 1);
}

/// A code works in the session of OpenAlgo it was made in: after the trader
/// signed out it pairs nobody, though its ten minutes are not over.
#[tokio::test]
async fn a_code_ends_when_the_trader_signs_out() {
    let t = Telegram::new(vec![]).await;
    let typed = format!("/pair {}", t.code().await);
    t.h.ctx().sessions.remove(t.h.browser_session());
    assert_eq!(t.told(&typed).await, WRONG);
    let rows = "SELECT count(*) FROM ag_channel";
    let conn = t.h.ctx().sqlite.conn().unwrap();
    let paired: i64 = conn.query_row(rows, [], |r| r.get(0)).unwrap();
    assert_eq!(paired, 0);
}

/// The web's `test_an_expired_code_pairs_nobody`, from the app.
#[tokio::test]
async fn a_code_lasts_ten_minutes() {
    let t = Telegram::new(vec![]).await;
    let typed = format!("/pair {}", t.code().await);
    t.h.t.clock.advance(Duration::minutes(10));
    assert_eq!(t.told(&typed).await, WRONG);
}

/// The web's `TestTheTradingSwitch`, and the pause beside it.
#[tokio::test]
async fn the_page_switches_a_pairing() {
    let t = Telegram::new(vec![]).await;
    for body in [json!({"trading": true}), json!({"enabled": false})] {
        assert_eq!(change(&t, body).await.0, StatusCode::NOT_FOUND);
    }
    t.pair().await;
    for body in [
        json!({}),
        json!({"trading": "yes"}),
        json!({"trading": true, "enabled": 1}),
    ] {
        let (s, v) = change(&t, body).await;
        assert_eq!((s, &v["kind"]), (StatusCode::BAD_REQUEST, &json!("input")));
    }
    let paired = &t.listed().await[0];
    assert_eq!(
        (&paired["trading"], &paired["enabled"]),
        (&json!(false), &json!(true))
    );

    let (s, v) = change(&t, json!({"trading": true})).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v, json!({"status": "success", "trading": true}));
    let (_, v) = change(&t, json!({"enabled": false})).await;
    assert_eq!(v, json!({"status": "success", "enabled": false}));
    let paired = &t.listed().await[0];
    assert_eq!(
        (&paired["trading"], &paired["enabled"]),
        (&json!(true), &json!(false))
    );
    // Paired again, it trades no more, whoever turned that on.
    t.pair().await;
    assert_eq!(t.listed().await[0]["trading"], false);
}

/// The web's `test_no_code_while_the_telegram_bot_is_stopped`,
/// `test_unpairing_from_the_page` and `test_an_unknown_app_is_not_found`.
#[tokio::test]
async fn the_page_unpairs_and_needs_a_bot_that_runs() {
    let t = Telegram::new(vec![]).await;
    t.pair().await;
    assert_eq!(t.h.json("DELETE", ONE, None).await.0, StatusCode::OK);
    assert_eq!(t.h.json("DELETE", ONE, None).await.0, StatusCode::NOT_FOUND);
    assert!(t.listed().await.is_empty());
    t.bot_runs(false);
    let (s, v) = t.h.json("POST", CODE, None).await;
    assert_eq!((s, &v["kind"]), (StatusCode::CONFLICT, &json!("config")));
    for (method, path) in [
        ("POST", "/agent/api/channels/fax/code"),
        ("DELETE", "/agent/api/channels/fax"),
    ] {
        let (s, v) = t.h.json(method, path, None).await;
        assert_eq!(
            (s, &v["message"]),
            (StatusCode::NOT_FOUND, &json!("Unknown chat app"))
        );
    }
}

/// Whatever replaces the account or its password ends every pairing and every
/// code with it: a phone paired before is a stranger after.
async fn nobody_stays_paired_after(end: fn(&AppState)) {
    let t = Telegram::new(vec![]).await;
    t.pair().await;
    change(&t, json!({"trading": true})).await;
    let code = t.code().await;
    let app = t.h.ctx();
    let (session, user) = crate::session::of_the_app(app).unwrap();
    end(app);
    let left = store::of_user(&app.sqlite.conn().unwrap(), &user).unwrap();
    assert!(left.is_empty(), "{:?}", left);
    let (codes, now) = (app.agent.chat_apps().codes(), app.now());
    let typed = codes.take(ChannelName::Telegram, "5550002", &code, Some(&session), now);
    assert_eq!(typed, Err(WRONG), "the code went too");
}

#[tokio::test]
async fn an_account_reset_ends_every_pairing() {
    nobody_stays_paired_after(|app| AuthService::reset_account(app).unwrap()).await;
}

/// The web keeps the pairing.
#[tokio::test]
async fn a_password_change_ends_every_pairing() {
    nobody_stays_paired_after(|app| {
        let new = "Fresh@12345";
        AuthService::change_password(app, "trader", "Str0ng!Passw0rd", new, new).unwrap();
    })
    .await;
}

#[tokio::test]
async fn a_fresh_start_ends_every_pairing() {
    nobody_stays_paired_after(|app| {
        AuthService::start_fresh(app, "Fresh@12345", "Fresh@12345").unwrap();
    })
    .await;
}
