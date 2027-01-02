use super::*;
use std::sync::atomic::{AtomicU32, Ordering};

/// "Check again" pressed in a loop, from any page: one look at a time, and a
/// pause before the next. A new path is looked for at once.
#[tokio::test(start_paused = true)]
async fn looks_somebody_presses_for_have_a_pause_between() {
    let engines = Engines::default();
    let looks = Arc::new(AtomicU32::new(0));
    let press = |at_once| {
        let looks = looks.clone();
        engines.begin_look(at_once, async move {
            looks.fetch_add(1, Ordering::Relaxed);
        });
    };
    let ended = async || {
        while runs(engines.looking.lock().as_ref()) {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    };
    let began = Instant::now();
    press(false);
    press(false);
    ended().await;
    assert_eq!(looks.load(Ordering::Relaxed), 1);
    assert!(began.elapsed() < PAUSE);
    for _ in 0..3 {
        press(false);
        ended().await;
    }
    assert_eq!(looks.load(Ordering::Relaxed), 4);
    assert!(began.elapsed() >= PAUSE * 3);
    let now = Instant::now();
    press(true);
    ended().await;
    assert!(now.elapsed() < PAUSE);
}
