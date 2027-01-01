//! A phone that is linked in place of another: nothing of the run that was
//! started for the one before is left, and what it still hands on is not done.

use super::testkit::{link, receives_as, Phone, Received};
use super::{ConnSettings, CONNECTING_MESSAGE};
use crate::brokers::BrokerRegistry;
use crate::state::testing::{build, TestCtx};
use std::sync::Arc;
use std::time::Duration;

const BEFORE: &str = "2026-10-02 09:00:00";
const NOW: &str = "2026-10-02 09:30:00";

fn app() -> TestCtx {
    let t = build(BrokerRegistry::with(vec![]), chrono::Utc::now());
    t.ctx.messaging.whatsapp.set_settings(ConnSettings {
        ws_url: Some("ws://127.0.0.1:9/ws/chat".into()),
        http_blocked: true,
        version: Some((2, 3000, 1)),
        ..ConnSettings::default()
    });
    t
}

#[tokio::test]
async fn a_command_of_the_phone_before_is_not_run() {
    let t = app();
    let whatsapp = &t.ctx.messaging.whatsapp;
    let phone = Arc::new(Phone::default());
    phone.connect();
    *whatsapp.phone.write() = Some(phone.clone());
    let before = link(&t.ctx, "trader", BEFORE);
    receives_as(&t.ctx, &before, Received::to_self("/help")).await;
    assert_eq!(phone.told(1).await.len(), 1);

    // Linked by somebody else, or again by the same trader.
    for (owner, when) in [("someone", NOW), ("trader", "2026-10-02 10:00:00")] {
        let now = link(&t.ctx, owner, when);
        let sent = phone.sent().len();
        for text in ["/help", "/closeall", "/positions"] {
            receives_as(&t.ctx, &before, Received::to_self(text)).await;
        }
        assert_eq!(phone.sent().len(), sent, "{:?}", phone.sent());
        receives_as(&t.ctx, &now, Received::to_self("/help")).await;
        assert_eq!(phone.told(sent + 1).await.len(), sent + 1);
    }

    super::db::clear_session(&t.ctx.sqlite.conn().unwrap()).unwrap();
    let sent = phone.sent().len();
    receives_as(&t.ctx, &before, Received::to_self("/help")).await;
    assert_eq!(phone.sent().len(), sent, "no phone is linked");
}

#[tokio::test]
async fn pairing_ends_a_run_that_still_tries_to_connect() {
    let t = app();
    let whatsapp = &t.ctx.messaging.whatsapp;
    let before = link(&t.ctx, "trader", BEFORE);
    let run = whatsapp.tries_as(&before).await;

    // A bot that is connected is stopped by the trader first, as before.
    whatsapp
        .running
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let (ok, said) = whatsapp.start_pair(&t.ctx, None, None, None).await;
    assert!(!ok && said.contains("Stop it before"), "{}", said);
    assert!(!run.is_told_to_end());
    whatsapp
        .running
        .store(false, std::sync::atomic::Ordering::SeqCst);

    // The pairing waits until that run is over.
    let (app, pairs) = (t.ctx.clone(), t.ctx.clone());
    let pairing = tokio::spawn(async move {
        let whatsapp = &pairs.messaging.whatsapp;
        whatsapp.start_pair(&pairs, None, None, None).await
    });
    while !run.is_told_to_end() {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(!pairing.is_finished());
    run.let_go();
    assert!(pairing.await.unwrap().0);
    assert!(!app.messaging.whatsapp.tasks_alive().await.1);
    app.messaging.whatsapp.shutdown().await;
}

#[tokio::test]
async fn a_bot_that_starts_ends_the_run_of_the_phone_before() {
    let t = app();
    let whatsapp = &t.ctx.messaging.whatsapp;
    let before = link(&t.ctx, "trader", BEFORE);
    let run = whatsapp.tries_as(&before).await;
    run.let_go();
    let (ok, said) = whatsapp.start_bot(&t.ctx).await;
    assert_eq!((ok, said.as_str()), (false, CONNECTING_MESSAGE));
    assert!(!run.is_told_to_end(), "it is of the phone that is linked");

    link(&t.ctx, "someone", NOW);
    // The session of this test is none, so its own run does not come up.
    assert!(!whatsapp.start_bot(&t.ctx).await.0);
    assert!(run.is_told_to_end());
    assert!(!whatsapp.tasks_alive().await.1);
}

#[tokio::test]
async fn no_run_starts_while_the_phone_is_being_unlinked() {
    let t = app();
    let before = link(&t.ctx, "trader", BEFORE);
    let run = t.ctx.messaging.whatsapp.tries_as(&before).await;
    let app = t.ctx.clone();
    let unlinked = tokio::spawn(async move { app.messaging.whatsapp.unlink(&app).await });
    while !run.is_told_to_end() {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let app = t.ctx.clone();
    let started = tokio::spawn(async move { app.messaging.whatsapp.start_bot(&app).await });
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!started.is_finished(), "it waits for the unlink");
    run.let_go();
    assert!(unlinked.await.unwrap().0);
    let (ok, said) = started.await.unwrap();
    assert_eq!((ok, said.as_str()), (false, super::NOT_PAIRED_MESSAGE));
    assert!(!t.ctx.messaging.whatsapp.tasks_alive().await.1);
}

/// A sign-out ends a run that only tries to connect, too.
#[tokio::test]
async fn a_sign_out_leaves_no_run() {
    let t = app();
    let before = link(&t.ctx, "trader", BEFORE);
    let run = t.ctx.messaging.whatsapp.tries_as(&before).await;
    run.let_go();
    t.ctx.messaging.shutdown().await;
    assert!(run.is_told_to_end());
    assert!(!t.ctx.messaging.whatsapp.tasks_alive().await.1);
}
