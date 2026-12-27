//! A trailing stop's last move is always saved, and a save on its way never
//! overwrites a stop the trader has changed meanwhile.

use super::*;

/// A sandbox stop at 95 that trails 5 behind the high.
fn trailing(mode: &str) -> SlUpsert {
    SlUpsert {
        trailing_enabled: Some(true),
        trailing_step: Some(5.0),
        ..leg(mode)
    }
}

fn saved_stop(m: &M) -> Option<f64> {
    m.store.active_sl(None).unwrap()[0].current_sl
}

/// Trailed to 105 and saved; then, 800 ms later, to 120, which no save has
/// written yet.
async fn moved_inside_the_window(m: &M) {
    m.mon.process_tick(OPT, "NFO", 110.0).await;
    m.mon.wait_idle().await;
    assert_eq!(saved_stop(m), Some(105.0));
    m.clock.advance(chrono::Duration::milliseconds(800));
    m.mon.process_tick(OPT, "NFO", 125.0).await;
    let held = m.mon.leg("analyze", OPT, "NFO", "MIS").unwrap();
    assert_eq!(held.current_sl, Some(120.0));
}

/// C6: a move within 1.5 s of the last save stayed in memory until the next
/// new high, for ever when none came. It is saved and pushed once the
/// window is over.
#[tokio::test]
async fn the_last_move_of_a_trailing_stop_is_saved_when_its_window_ends() {
    let m = monitor();
    m.store.upsert_sl(&trailing("analyze")).unwrap();
    m.mon.sync().await;
    moved_inside_the_window(&m).await;
    // No new high comes.
    m.mon.process_tick(OPT, "NFO", 122.0).await;
    let saved = within(Duration::from_secs(3), || saved_stop(&m) == Some(120.0)).await;
    assert!(saved, "the row holds {:?}", saved_stop(&m));
    m.mon.wait_idle().await;
    let pushed = m.ui.events.lock().last().cloned().unwrap();
    assert_eq!(pushed.1["current_sl"], json!(120.0));
    assert_eq!(m.mon.task_count(), 0, "nothing is left waiting");
    m.mon.stop().await;
}

/// C6: OpenAlgo loses its broker session (a logout, 03:00) right after the
/// move: the next start enforces the trailed level.
#[tokio::test]
async fn a_stop_of_the_monitor_saves_the_last_trailing_move() {
    let m = monitor();
    m.store.upsert_sl(&trailing("analyze")).unwrap();
    m.mon.sync().await;
    moved_inside_the_window(&m).await;
    m.mon.stop().await;
    m.mon.sync().await;
    let held = m.mon.leg("analyze", OPT, "NFO", "MIS").unwrap();
    assert_eq!(
        (held.current_sl, held.highest_price),
        (Some(120.0), Some(125.0))
    );
}

/// C6: the same at a quit, by its deadline.
#[tokio::test]
async fn a_quit_saves_the_last_trailing_move() {
    let m = monitor();
    m.store.upsert_sl(&trailing("analyze")).unwrap();
    m.mon.sync().await;
    moved_inside_the_window(&m).await;
    m.mon
        .finish(tokio::time::Instant::now() + Duration::from_secs(5))
        .await;
    assert_eq!(saved_stop(&m), Some(120.0));
}

/// C-V1: the trader moves the stop to 122 and switches trailing off; a tick
/// judged by the old stop before the next sync moves the old trail. Its
/// save must not reach the new stop, and nothing tells the page it did.
#[tokio::test]
async fn a_late_trail_save_never_reaches_a_stop_the_trader_changed() {
    let m = monitor();
    m.store.upsert_sl(&trailing("analyze")).unwrap();
    m.mon.sync().await;
    m.store
        .upsert_sl(&SlUpsert {
            trailing_enabled: Some(false),
            current_sl: Some(122.0),
            ..leg("analyze")
        })
        .unwrap();
    m.mon.process_tick(OPT, "NFO", 125.0).await;
    m.mon.wait_idle().await;
    assert_eq!(saved_stop(&m), Some(122.0), "the trader's level stays");
    assert!(
        m.ui.events.lock().is_empty(),
        "{:?}",
        m.ui.events.lock().clone()
    );
    m.mon.sync().await;
    let held = m.mon.leg("analyze", OPT, "NFO", "MIS").unwrap();
    assert_eq!(held.current_sl, Some(122.0));
}

/// The trader saves only a target while the last trailing move is not yet
/// written: the stop keeps the trailed level, not the one written before.
#[tokio::test]
async fn a_target_saved_on_a_trailing_stop_keeps_its_last_move() {
    let h = H::new().await;
    let (cookie, csrf) = session(&h);
    wait_for(|| h.ctx.scalping.monitor.is_running()).await;
    let mon = h.ctx.scalping.monitor.clone();
    let save = |body: Value| {
        let r = req(
            Method::POST,
            "/scalping/api/sl",
            Some(body),
            Some(&cookie),
            Some(&csrf),
        );
        call(&h, r)
    };
    let (s, b) = save(
        json!({"symbol": OPT, "exchange": "NFO", "product": "MIS", "side": "BUY",
        "quantity": 65, "entry_price": 100, "initial_sl": 95, "trailing_enabled": true,
        "trailing_step": 5}),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{}", b);
    wait_for(|| mon.leg_count() == 1).await;
    mon.process_tick(OPT, "NFO", 110.0).await;
    mon.wait_idle().await;
    h.clock.advance(chrono::Duration::milliseconds(800));
    mon.process_tick(OPT, "NFO", 125.0).await;
    let (s, b) = save(
        json!({"symbol": OPT, "exchange": "NFO", "product": "MIS", "side": "BUY",
        "quantity": 65, "target": 150}),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{}", b);
    assert_eq!(b["data"]["current_sl"], json!(120.0));
    assert_eq!(b["data"]["target"], json!(150.0));
    wait_for(|| {
        mon.leg("live", OPT, "NFO", "MIS")
            .is_some_and(|l| l.target == Some(150.0))
    })
    .await;
    let held = mon.leg("live", OPT, "NFO", "MIS").unwrap();
    assert_eq!(held.current_sl, Some(120.0));
    h.shutdown().await;
}

/// The trader changes the target while a move waits to be saved, and the price
/// goes on. The waiting save was the old version's and ended with it, and the
/// new version's move started none of its own: the row and the page kept 120
/// while 125 was enforced.
#[tokio::test]
async fn a_move_waiting_to_be_saved_outlives_a_change_of_the_stop() {
    let m = monitor();
    m.store.upsert_sl(&trailing("analyze")).unwrap();
    m.mon.sync().await;
    moved_inside_the_window(&m).await;
    m.store
        .upsert_sl(&SlUpsert {
            current_sl: Some(120.0),
            target: Some(150.0),
            ..trailing("analyze")
        })
        .unwrap();
    m.mon.sync().await;
    m.mon.process_tick(OPT, "NFO", 130.0).await;
    let held = m.mon.leg("analyze", OPT, "NFO", "MIS").unwrap();
    assert_eq!((held.current_sl, held.target), (Some(125.0), Some(150.0)));
    let saved = within(Duration::from_secs(3), || saved_stop(&m) == Some(125.0)).await;
    assert!(saved, "the row holds {:?}", saved_stop(&m));
    m.mon.wait_idle().await;
    let pushed = m.ui.events.lock().last().cloned().unwrap();
    assert_eq!(pushed.1["current_sl"], json!(125.0));
    assert_eq!(m.mon.task_count(), 0, "nothing is left waiting");
    m.mon.stop().await;
}

/// A target is saved while another write holds the database, and the stop
/// trails on meanwhile. The save took the level from before its wait, and the
/// stop dropped back to it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_target_saved_on_a_busy_database_keeps_the_newest_move() {
    let h = H::new().await;
    let (cookie, csrf) = session(&h);
    let mon = h.ctx.scalping.monitor.clone();
    wait_for(|| mon.is_running()).await;
    let store = &h.ctx.scalping.store;
    store.upsert_sl(&trailing("live")).unwrap();
    mon.sync().await;
    mon.process_tick(OPT, "NFO", 110.0).await;
    mon.wait_idle().await;
    h.clock.advance(chrono::Duration::milliseconds(800));
    mon.process_tick(OPT, "NFO", 125.0).await;

    let writer = hold_the_writes(&h.ctx.sqlite, 1000);
    let prices = mon.clone();
    let price = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(300)).await;
        prices.process_tick(OPT, "NFO", 145.0).await;
    });
    let target = json!({"symbol": OPT, "exchange": "NFO", "product": "MIS", "side": "BUY",
        "quantity": 65, "target": 200});
    let r = req(
        Method::POST,
        "/scalping/api/sl",
        Some(target),
        Some(&cookie),
        Some(&csrf),
    );
    let (s, b) = call(&h, r).await;
    assert_eq!(s, StatusCode::OK, "{b}");
    price.await.unwrap();
    join(writer).await;
    assert_eq!(b["data"]["current_sl"], json!(140.0), "{b}");
    mon.sync().await;
    let held = mon.leg("live", OPT, "NFO", "MIS").unwrap();
    assert_eq!((held.current_sl, held.target), (Some(140.0), Some(200.0)));
    h.shutdown().await;
}
