//! An entry on a contract that still has a stop: when that stop is looked at
//! before the order goes out, what the trader reads when it is in the way,
//! and that no stop is removed under an order on its way.

use super::closes::Page;
use super::leftover::{holds, pass, post, quote, stops, with_a_live_stop};
use super::*;

pub(super) const ORDER: &str = "/scalping/api/order";

pub(super) fn why(b: &Value) -> &str {
    b["message"].as_str().unwrap_or_default()
}

/// The next read of the position book waits at the broker for `release`.
fn hold_the_book(h: &H) -> Arc<PlaceGate> {
    let gate = Arc::new(PlaceGate::default());
    *h.mock.positions_gate.lock() = Some(gate.clone());
    gate
}

// --------------------------------------------- which stop is looked at

/// Yesterday's stop is hit all the time, so the monitor is asking for the
/// position half of the time. That was taken for "an exit is under way", and
/// the entry went out unchecked and was sold at once.
#[tokio::test(start_paused = true)]
async fn an_entry_is_refused_while_the_old_stop_is_asking_for_its_position() {
    let (h, who) = with_a_live_stop().await;
    holds(&h, None);
    quote(&h, 80.0);
    let gate = hold_the_book(&h);
    let mon = h.ctx.scalping.monitor.clone();
    mon.process_tick(OPT, "NFO", 80.0).await;
    gate.entered.notified().await;
    let (s, b) = post(&h, &who, ORDER, "BUY").await;
    assert!(placed(&h).is_empty(), "sent: {:?}", placed(&h));
    assert_eq!(s, StatusCode::CONFLICT, "{b}");
    gate.release.notify_one();
    mon.wait_idle().await;
    assert!(placed(&h).is_empty());
    h.shutdown().await;
}

/// The same with a book that shows the old position closed: its stop goes
/// first, and what asked for the position finds it gone.
#[tokio::test(start_paused = true)]
async fn an_old_stop_that_is_asking_for_its_position_goes_before_an_entry() {
    let (h, who) = with_a_live_stop().await;
    holds(&h, Some(0));
    quote(&h, 80.0);
    let gate = hold_the_book(&h);
    let mon = h.ctx.scalping.monitor.clone();
    mon.process_tick(OPT, "NFO", 80.0).await;
    gate.entered.notified().await;
    let (s, b) = post(&h, &who, ORDER, "BUY").await;
    assert_eq!(s, StatusCode::OK, "{b}");
    holds(&h, Some(65));
    gate.release.notify_one();
    mon.wait_idle().await;
    assert_eq!(placed(&h), [("BUY".to_string(), 65)], "sold at once");
    assert_eq!(stops(&h), 0);
    h.shutdown().await;
}

/// OpenAlgo was started, or the trader signed in, a moment ago: the stop is as
/// old as its row says, not as the monitor. One the trader saves now is new.
#[tokio::test(start_paused = true)]
async fn yesterdays_stop_is_looked_at_right_after_a_start() {
    let h = H::new().await;
    let who = session(&h);
    let mon = h.ctx.scalping.monitor.clone();
    wait_for(|| mon.is_running()).await;
    mon.stop().await;
    h.ctx.scalping.store.upsert_sl(&leg("live")).unwrap();
    let saved = "UPDATE scalping_sl_state SET updated_at = '2026-10-02 09:30:00'";
    h.ctx.sqlite.conn().unwrap().execute(saved, []).unwrap();
    holds(&h, None);
    quote(&h, 80.0);
    mon.start();
    wait_for(|| mon.leg_count() == 1).await;
    let (s, b) = post(&h, &who, ORDER, "BUY").await;
    assert!(placed(&h).is_empty(), "sent: {:?}", placed(&h));
    assert_eq!(s, StatusCode::CONFLICT, "{b}");

    h.ctx.scalping.store.upsert_sl(&leg("live")).unwrap();
    mon.sync().await;
    let (s, b) = post(&h, &who, ORDER, "BUY").await;
    assert_eq!(s, StatusCode::OK, "set for this entry: {b}");
    h.shutdown().await;
}

/// The broker refused the entry, so no position came of it: the next one
/// meets the old stop as the first did.
#[tokio::test(start_paused = true)]
async fn an_entry_after_a_refused_one_meets_the_old_stop() {
    let (h, who) = with_a_live_stop().await;
    holds(&h, None);
    quote(&h, 100.0);
    let refused = Err("No margin".to_string());
    h.mock.order_ids.lock().push_back(refused);
    let (s, b) = post(&h, &who, ORDER, "BUY").await;
    assert!(!s.is_success(), "{b}");
    quote(&h, 80.0);
    let (s, b) = post(&h, &who, ORDER, "BUY").await;
    assert_eq!(placed(&h).len(), 1, "only the refused one");
    assert_eq!(s, StatusCode::CONFLICT, "{b}");
    h.shutdown().await;
}

// ------------------------------------------- the other side, and an unread book

/// The Sell key while 65 are held and the stop is reached: it is how the
/// trader gets out, whatever the position book says. It is no entry either:
/// a buy right after it still meets the old stop.
#[tokio::test(start_paused = true)]
async fn an_order_on_the_other_side_of_the_stop_always_goes() {
    for unreadable in [true, false] {
        let (h, who) = with_a_live_stop().await;
        holds(&h, None);
        if unreadable {
            *h.mock.positions.lock() = Some(Err("Too many requests".into()));
        }
        quote(&h, 80.0);
        let (s, b) = post(&h, &who, ORDER, "SELL").await;
        assert_eq!(s, StatusCode::OK, "{unreadable}: {b}");
        assert_eq!(placed(&h), [("SELL".to_string(), 65)]);
        let (s, b) = post(&h, &who, ORDER, "BUY").await;
        assert_eq!(s, StatusCode::CONFLICT, "{unreadable}: {b}");
        h.shutdown().await;
    }
}

/// A position book that cannot be read shows nothing about the old
/// position: the trader reads that, and that a moment later may do.
#[tokio::test(start_paused = true)]
async fn an_entry_says_when_the_position_book_could_not_be_read() {
    let (h, who) = with_a_live_stop().await;
    *h.mock.positions.lock() = Some(Err("Too many requests".into()));
    quote(&h, 80.0);
    let (s, b) = post(&h, &who, ORDER, "BUY").await;
    assert_eq!(s, StatusCode::CONFLICT, "{b}");
    for w in ["Nothing was sent", "could not be read", "try again"] {
        assert!(why(&b).contains(w), "{b}");
    }
    assert!(!why(&b).contains("does not show"), "{b}");
    assert!(placed(&h).is_empty());
    h.shutdown().await;
}

// ------------------------------------------------ a removal and an entry

impl Page {
    /// 65 long with a Live stop at 95, sold by a Close whose fill the order
    /// book shows while the position book still shows the position.
    async fn with_a_filled_close() -> Self {
        let p = Page::open().await;
        p.holds(&[(OPT, 65)]);
        p.save_stop("live").await;
        let (s, b) = p.close(OPT, 65).await;
        assert_eq!(s, StatusCode::OK, "{b}");
        p.order_book(&[("MOCK-1", "SELL", 65, "complete")]);
        p.h.ctx.reconciler.pass().await;
        assert_eq!(p.h.ctx.scalping.monitor.leg_count(), 1);
        p
    }

    pub(super) async fn buy(&self) -> (StatusCode, Value) {
        let order = json!({"symbol": OPT, "exchange": "NFO", "product": "MIS",
            "action": "BUY", "quantity": 65});
        self.post(ORDER, order).await
    }
}

/// The trader is back in, with the entry at the broker, when the position book
/// shows the closed position at zero. The stop is what protects the new one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_is_not_removed_under_an_entry_on_its_way() {
    let p = Page::with_a_filled_close().await;
    let gate = p.hold_orders();
    let closed_meanwhile = async {
        p.first_order_waits(&gate).await;
        p.holds(&[(OPT, 0)]);
        p.h.ctx.reconciler.pass().await;
        gate.release.notify_one();
    };
    let ((s, b), ()) = tokio::join!(p.buy(), closed_meanwhile);
    assert_eq!(s, StatusCode::OK, "{b}");
    assert_eq!(stops(&p.h), 1, "removed under the entry");
    assert_eq!(p.h.ctx.scalping.monitor.leg_count(), 1);
}

/// The other way round: the removal has begun and waits for the database when
/// the trader buys again. The order goes once the stop is gone, never before,
/// so a stop on the page while an order is sent is one that stays.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_entry_waits_for_a_removal_that_has_begun() {
    let p = Page::with_a_filled_close().await;
    p.holds(&[(OPT, 0)]);
    let gate = p.hold_orders();
    let writer = hold_the_writes(&p.h.ctx.sqlite, 800);
    let reconciler = p.h.ctx.reconciler.clone();
    let removal = tokio::spawn(async move { reconciler.pass().await });
    tokio::time::sleep(Duration::from_millis(300)).await;
    let at_the_broker = async {
        p.first_order_waits(&gate).await;
        let left = stops(&p.h);
        gate.release.notify_one();
        left
    };
    let ((s, b), left) = tokio::join!(p.buy(), at_the_broker);
    assert_eq!(s, StatusCode::OK, "{b}");
    removal.await.unwrap();
    join(writer).await;
    assert_eq!(left, stops(&p.h), "removed under the entry");
}

/// A quick way back in, below the stop. That stop was saved a moment ago, but
/// the exit of its position has filled, so it is no stop for the new one: it
/// took it for its own and sold it at once.
#[tokio::test]
async fn an_entry_right_after_an_exit_does_not_meet_the_stop_of_that_position() {
    let p = Page::with_a_filled_close().await;
    p.price(94.0).await;
    let (s, b) = p.buy().await;
    assert_eq!(placed(&p.h).len(), 1, "only the Close: {b}");
    assert_eq!(s, StatusCode::CONFLICT, "the book is behind: {b}");
    assert!(why(&b).contains("has just filled"), "{b}");

    p.holds(&[(OPT, 0)]);
    let (s, b) = p.buy().await;
    assert_eq!(s, StatusCode::OK, "{b}");
    assert_eq!(stops(&p.h), 0);
    p.holds(&[(OPT, 65)]);
    p.h.clock.advance(chrono::Duration::seconds(60));
    p.price(93.0).await;
    let sent = [("SELL".to_string(), 65), ("BUY".to_string(), 65)];
    assert_eq!(placed(&p.h), sent);
}

/// Close All of an NRML position says nothing about MIS: a stop the trader set
/// there ahead of an entry stays, beside a zero row of an earlier trade.
#[tokio::test(start_paused = true)]
async fn close_all_leaves_a_stop_on_another_product_alone() {
    let (h, who) = with_a_live_stop().await;
    let nrml = |qty| vec![pos(OPT, "NFO", "NRML", qty), pos(OPT, "NFO", "MIS", 0)];
    *h.mock.positions.lock() = Some(Ok(nrml(65)));
    let store = &h.ctx.scalping.store;
    store.track(OPT, "NFO", "NRML", "live").unwrap();
    let (s, b) = post(&h, &who, "/scalping/api/close_all", "SELL").await;
    assert_eq!(b["message"], "Closed 1 scalping position(s)", "{s} {b}");
    super::closes::order_book(&h, &[("MOCK-1", "SELL", 65, "complete")]);
    *h.mock.positions.lock() = Some(Ok(nrml(0)));
    pass(&h, 60).await;
    assert_eq!(stops(&h), 1, "the MIS stop");
    h.shutdown().await;
}
