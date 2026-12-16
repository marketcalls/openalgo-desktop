//! What `AppState::shutdown` leaves running.

use super::testing::build;
use crate::brokers::BrokerRegistry;
use std::sync::{mpsc, Arc};
use std::time::Duration;

/// Work an app task left on the blocking pool holds the app until it
/// ends, and aborting the task does not end it. Shutdown returned while it
/// still ran, so the app outlived its shutdown: `Arc::strong_count` 2 in
/// `upgrade_from_previous_build_keeps_every_secret_readable` under a
/// loaded full run. Shutdown now waits for it.
#[tokio::test]
async fn shutdown_waits_for_blocking_work_its_tasks_left() {
    let t = build(BrokerRegistry::with(vec![]), chrono::Utc::now());
    let (started_tx, started) = mpsc::channel::<()>();
    let (release, released) = mpsc::channel::<()>();
    let weak = Arc::downgrade(&t.ctx);
    t.ctx.spawn(async move {
        let Some(ctx) = weak.upgrade() else { return };
        let _ = ctx
            .blocking(move |_| {
                let _ = started_tx.send(());
                // Ends on its own when shutdown does not wait for it.
                let _ = released.recv_timeout(Duration::from_secs(2));
                Ok(())
            })
            .await;
    });
    tokio::task::spawn_blocking(move || started.recv())
        .await
        .unwrap()
        .unwrap();

    t.ctx.shutdown().await;
    let held = Arc::strong_count(&t.ctx);
    let _ = release.send(());
    assert_eq!(held, 1, "blocking work outlived shutdown");
}
