//! Who is signed in is asked off the loop that judges the prices: the answer
//! can come from the database, and with no free connection every stop would
//! wait for it, up to ten seconds. The recheck of 29 December.

use super::true_words::protects_the_other;
use super::*;
use std::sync::atomic::Ordering;
use std::time::Instant;

impl M {
    /// The answers so far to who is signed in.
    fn asked(&self) -> u32 {
        self.gw.asked.load(Ordering::SeqCst)
    }
}

/// An order of the page has no answer, so OpenAlgo asks every second who is
/// signed in, and each answer reads the database. No connection is free for
/// three seconds: a price is judged all the same. Once one is free the trader
/// is told of the order, and by then it is known whose session it is.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_price_is_judged_while_it_is_asked_who_is_signed_in() {
    let m = monitor();
    *m.gw.net.lock() = 260;
    let trails = SlUpsert {
        trailing_enabled: Some(true),
        trailing_step: Some(5.0),
        ..leg("live")
    };
    m.store.upsert_sl(&trails).unwrap();
    m.mon.sync().await;
    m.presses("SELL", 130, None).await;
    m.clock.advance(chrono::Duration::seconds(11));
    *m.gw.keys.lock() = Some(m.db.clone());
    let db = m.db.clone();
    let holder = tokio::task::spawn_blocking(move || hold_the_pool(&db, 3000));
    let holder = holder.await.unwrap();
    let before = m.asked();
    m.mon.start();
    let asks = within(Duration::from_secs(2), || m.asked() > before).await;
    assert!(asks, "it is asked who is signed in");
    let sent_at = Instant::now();
    send_tick(&m, 110.0);
    let moved = || {
        let stop = m.mon.leg("live", OPT, "NFO", "MIS").unwrap();
        stop.current_sl == Some(105.0)
    };
    let judged = within(Duration::from_secs(8), moved).await;
    let after = sent_at.elapsed();
    let held = !holder.is_finished();
    join(holder).await;
    assert!(judged, "the stop never moved");
    assert!(
        after < Duration::from_secs(1) && held,
        "judged {after:?} after it came, the database held: {held}"
    );
    let the_other = protects_the_other(130);
    let words = [OPT, "SELL of 130", the_other.as_str()];
    let is_told = within(Duration::from_secs(5), || m.heard(0, &words) == 1).await;
    assert!(is_told, "{:?}", m.alerts.lock());
    m.mon.stop().await;
}

/// An exit is not kept waiting between its decision and its order by what is
/// only said beside it: that uses the last answer.
#[tokio::test]
async fn an_exit_asks_who_is_signed_in_once() {
    let m = M::with_a_stop_on(260).await;
    m.presses("SELL", 130, None).await;
    m.passes_with(15, &[]).await;
    let before = m.asked();
    m.price_after(1, 94.0).await;
    assert_eq!(m.sent(), [-130]);
    assert_eq!(m.asked() - before, 1, "before the position book is read");
}
