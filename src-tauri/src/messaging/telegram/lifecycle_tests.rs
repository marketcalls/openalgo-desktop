//! Starts and stops that meet: a sign-in's resume beside Stop Bot, and a
//! start beside a sign-out. Nothing here reaches Telegram.

use super::*;
use crate::brokers::BrokerRegistry;
use crate::security::Unlocked;
use crate::state::testing::{build, TestCtx};

/// An unlocked app whose bot the trader left started.
fn left_started() -> TestCtx {
    let t = build(BrokerRegistry::with(vec![]), chrono::Utc::now());
    t.ctx.security.install(&Unlocked::random().unwrap());
    TelegramService::update_config(
        &t.ctx,
        db::ConfigUpdate {
            token: Some(Some("123:ABC".into())),
            is_active: Some(true),
            ..Default::default()
        },
    );
    t
}

/// The settings were read before the bot's lock was free, so a bot stopped
/// meanwhile was started again behind the trader's back.
#[tokio::test]
async fn a_resume_that_waited_for_a_stop_does_not_undo_it() {
    let t = left_started();
    let telegram = &t.ctx.messaging.telegram;
    let stopping = telegram.lifecycle.lock().await;
    let resume = tokio::spawn({
        let ctx = t.ctx.clone();
        async move { ctx.messaging.telegram.resume(&ctx).await }
    });
    // The resume runs up to the lock this test holds.
    tokio::task::yield_now().await;
    TelegramService::save_active(&t.ctx, false).unwrap();
    drop(stopping);
    resume.await.unwrap();
    assert!(telegram.lifecycle.lock().await.is_none());
}

/// A start let through while a sign-out was still ending the old task was
/// then marked as not running: it polled, and order alerts were held back.
#[tokio::test]
async fn a_start_waits_for_a_sign_out_that_is_ending_the_bot() {
    let telegram = Arc::new(TelegramService::new());
    let cancel = CancellationToken::new();
    let run_of = |gen, cancel: &CancellationToken| PollRun {
        gen,
        cancel: cancel.clone(),
        wake: Arc::new(Notify::new()),
        join: tokio::spawn({
            let cancel = cancel.clone();
            async move {
                cancel.cancelled().await;
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }),
    };
    *telegram.lifecycle.lock().await = Some(run_of(1, &cancel));
    telegram.running.store(true, Ordering::SeqCst);

    let sign_out = tokio::spawn({
        let telegram = telegram.clone();
        async move { telegram.shutdown().await }
    });
    cancel.cancelled().await;
    // The next sign-in's bot, as `launch` and its task record it.
    let next = CancellationToken::new();
    {
        let mut lc = telegram.lifecycle.lock().await;
        assert!(lc.is_none());
        *lc = Some(run_of(2, &next));
        telegram.running.store(true, Ordering::SeqCst);
    }
    sign_out.await.unwrap();
    assert!(
        telegram.is_running(),
        "the new bot is marked as not running"
    );
    telegram.shutdown().await;
    assert!(!telegram.is_running());
}
