//! Stops that outlived their position: one closed by hand, one on a
//! contract that has expired, and one whose removal the database refused.

use super::closes::order_book;
use super::*;
use openalgo_desktop_lib::brokers::types::Quote;
use openalgo_desktop_lib::services::obligations::open_live_obligations;

pub(super) fn holds(h: &H, qty: Option<i32>) {
    let rows = qty.map(|q| pos(OPT, "NFO", "MIS", q)).into_iter().collect();
    *h.mock.positions.lock() = Some(Ok(rows));
}

/// `secs` seconds pass on every clock.
pub(super) async fn pass(h: &H, secs: u32) {
    for _ in 0..secs {
        h.clock.advance(chrono::Duration::seconds(1));
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

/// The running app with a Live stop at 95 on 65 long, set a while ago.
pub(super) async fn with_a_live_stop() -> (H, (String, String)) {
    let h = H::new().await;
    let who = session(&h);
    holds(&h, Some(65));
    wait_for(|| h.ctx.scalping.monitor.is_running()).await;
    h.ctx.scalping.store.upsert_sl(&leg("live")).unwrap();
    h.ctx.scalping.monitor.request_sync();
    wait_for(|| h.ctx.scalping.monitor.leg_count() == 1).await;
    pass(&h, 60).await;
    (h, who)
}

pub(super) async fn post(
    h: &H,
    who: &(String, String),
    path: &str,
    action: &str,
) -> (StatusCode, Value) {
    let body = json!({"symbol": OPT, "exchange": "NFO", "action": action, "product": "MIS",
        "quantity": 65});
    let r = req(Method::POST, path, Some(body), Some(&who.0), Some(&who.1));
    call(h, r).await
}

pub(super) fn stops(h: &H) -> usize {
    h.ctx.scalping.store.active_sl(None).unwrap().len()
}

/// The first order sent in a test, the Close of 65, in the order book.
const CLOSED: (&str, &str, i64, &str) = ("MOCK-1", "SELL", 65, "complete");

/// C-X1: the trader closes the position with Close. Nothing removed its
/// stop, so it waited for the next position in the contract. It goes once
/// the Close has filled and the position book shows the leg flat, with no
/// price through it.
#[tokio::test(start_paused = true)]
async fn a_stop_goes_once_its_position_was_closed_from_the_page() {
    let (h, who) = with_a_live_stop().await;
    let (s, b) = post(&h, &who, "/scalping/api/close_leg", "SELL").await;
    assert_eq!(s, StatusCode::OK, "{}", b);
    // Filled; the position book still shows the position, then none.
    order_book(&h, &[CLOSED]);
    pass(&h, 12).await;
    assert_eq!(stops(&h), 1, "still open in the book");
    holds(&h, Some(0));
    pass(&h, 12).await;
    assert_eq!(stops(&h), 0, "flat: the stop is gone");
    assert_eq!(h.ctx.scalping.monitor.leg_count(), 0);
    assert_eq!(placed(&h), vec![("SELL".to_string(), 65)], "only the Close");
    h.shutdown().await;
}

/// The same after Close All (and F6).
#[tokio::test(start_paused = true)]
async fn a_stop_goes_once_close_all_made_its_position_flat() {
    let (h, who) = with_a_live_stop().await;
    let store = &h.ctx.scalping.store;
    store.track(OPT, "NFO", "MIS", "live").unwrap();
    let (s, b) = post(&h, &who, "/scalping/api/close_all", "SELL").await;
    assert_eq!(s, StatusCode::OK, "{}", b);
    order_book(&h, &[CLOSED]);
    holds(&h, Some(0));
    pass(&h, 12).await;
    assert_eq!(stops(&h), 0, "flat: the stop is gone");
    h.shutdown().await;
}

/// A position the book does not list is not proven closed: the stop stays
/// until the order book shows that the Close filled all of it.
#[tokio::test(start_paused = true)]
async fn a_closed_position_the_book_no_longer_lists_keeps_its_stop_until_the_close_filled() {
    let (h, who) = with_a_live_stop().await;
    post(&h, &who, "/scalping/api/close_leg", "SELL").await;
    holds(&h, None);
    order_book(&h, &[("MOCK-1", "SELL", 65, "open")]);
    pass(&h, 60).await;
    assert_eq!(stops(&h), 1);
    order_book(&h, &[CLOSED]);
    pass(&h, 12).await;
    assert_eq!(stops(&h), 0);
    h.shutdown().await;
}

/// Quitting while a Close is followed does not wait for the broker's books.
#[tokio::test(start_paused = true)]
async fn a_quit_does_not_wait_for_a_close_that_is_followed() {
    let (h, who) = with_a_live_stop().await;
    post(&h, &who, "/scalping/api/close_leg", "SELL").await;
    pass(&h, 2).await;
    let start = tokio::time::Instant::now();
    let deadline = start + Duration::from_secs(60);
    h.ctx.scalping.monitor.finish(deadline).await;
    assert!(start.elapsed().as_secs() < 1, "{:?}", start.elapsed());
    assert_eq!(stops(&h), 1, "kept for the next start");
    h.shutdown().await;
}

/// A new entry in the same contract while the position book is behind the
/// Close keeps the stop: it protects the new position.
#[tokio::test(start_paused = true)]
async fn an_entry_after_a_close_keeps_the_stop() {
    let (h, who) = with_a_live_stop().await;
    quote(&h, 100.0);
    post(&h, &who, "/scalping/api/close_leg", "SELL").await;
    order_book(&h, &[CLOSED]);
    pass(&h, 7).await;
    let (s, b) = post(&h, &who, "/scalping/api/order", "BUY").await;
    assert_eq!(s, StatusCode::OK, "{}", b);
    order_book(&h, &[CLOSED, ("MOCK-2", "BUY", 65, "complete")]);
    holds(&h, Some(0));
    pass(&h, 7).await;
    holds(&h, Some(65));
    pass(&h, 60).await;
    assert_eq!(stops(&h), 1);
    h.shutdown().await;
}

pub(super) fn quote(h: &H, ltp: f64) {
    h.mock.set_quote(Quote {
        symbol: OPT.into(),
        exchange: "NFO".into(),
        ltp,
        close: ltp,
        ..Default::default()
    });
}

/// C-X1: next day the book has no row for the contract, its price is 80
/// and yesterday's stop at 95 is still active. The entry's first price sold
/// the new position at once. Nothing proves the old position closed, so
/// the entry is refused with what to do, and nothing is sent at all.
#[tokio::test(start_paused = true)]
async fn an_entry_an_old_stop_would_exit_at_once_is_refused() {
    let (h, who) = with_a_live_stop().await;
    holds(&h, None);
    quote(&h, 80.0);
    let (s, b) = post(&h, &who, "/scalping/api/order", "BUY").await;
    holds(&h, Some(65));
    let mon = &h.ctx.scalping.monitor;
    mon.process_tick(OPT, "NFO", 80.0).await;
    mon.wait_idle().await;
    let sent = placed(&h);
    assert!(
        !(s.is_success() && sent.contains(&("SELL".to_string(), 65))),
        "the old stop sold the new position: {:?}",
        sent
    );
    assert_eq!(s, StatusCode::CONFLICT, "{}", b);
    let why = b["message"].as_str().unwrap_or_default();
    assert!(
        why.contains("stop-loss") && why.contains("Nothing was sent"),
        "{}",
        why
    );
    h.shutdown().await;
}

/// C-X1: the book shows the old position closed: its stop is removed first
/// and the entry goes; the next price exits nothing.
#[tokio::test(start_paused = true)]
async fn an_entry_on_a_flat_leg_removes_the_old_stop_it_would_hit() {
    let (h, who) = with_a_live_stop().await;
    holds(&h, Some(0));
    quote(&h, 80.0);
    let (s, b) = post(&h, &who, "/scalping/api/order", "BUY").await;
    assert_eq!(s, StatusCode::OK, "{}", b);
    holds(&h, Some(65));
    let mon = &h.ctx.scalping.monitor;
    mon.process_tick(OPT, "NFO", 80.0).await;
    mon.wait_idle().await;
    assert_eq!(placed(&h), vec![("BUY".to_string(), 65)], "only the entry");
    assert_eq!(stops(&h), 0);
    h.shutdown().await;
}

/// The old stop cannot be removed: the entry is refused, nothing is sent.
#[tokio::test(start_paused = true)]
async fn an_entry_is_refused_while_the_old_stop_cannot_be_removed() {
    let (h, who) = with_a_live_stop().await;
    refuse_removals(&h.ctx.sqlite);
    holds(&h, Some(0));
    quote(&h, 80.0);
    let (s, b) = post(&h, &who, "/scalping/api/order", "BUY").await;
    assert!(placed(&h).is_empty(), "{:?}", placed(&h));
    assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE, "{}", b);
    assert_eq!(stops(&h), 1);
    h.shutdown().await;
}

/// What stays as it was: an entry that adds to an open position, and one
/// the stop would not hit, keep the stop and go out at once.
#[tokio::test(start_paused = true)]
async fn an_entry_beside_a_stop_that_still_protects_goes_as_before() {
    let (h, who) = with_a_live_stop().await;
    quote(&h, 80.0);
    let (s, b) = post(&h, &who, "/scalping/api/order", "BUY").await;
    assert_eq!(s, StatusCode::OK, "adds to 65 held: {}", b);
    // A stop set before its entry, not reached by the price.
    pass(&h, 1).await;
    h.clock.advance(chrono::Duration::seconds(60));
    holds(&h, None);
    quote(&h, 100.0);
    let (s, b) = post(&h, &who, "/scalping/api/order", "BUY").await;
    assert_eq!(s, StatusCode::OK, "{}", b);
    assert_eq!(placed(&h).len(), 2);
    assert_eq!(stops(&h), 1);
    h.shutdown().await;
}

/// The database refuses every removal of a stop.
pub(super) fn refuse_removals(db: &SqliteDb) {
    db.conn()
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER keep_stops BEFORE DELETE ON scalping_sl_state
             BEGIN SELECT RAISE(ABORT, 'disk full'); END;",
        )
        .unwrap();
}

/// The position is closed and its stop cannot be removed: it is still in
/// the database, so it still protects, the page is not told that it went, and
/// the trader is told once why. It was forgotten in memory and listed as
/// watched, while a new position in the contract had no stop.
#[tokio::test]
async fn a_stop_that_cannot_be_removed_goes_on_protecting_and_says_so() {
    let m = monitor();
    m.save_stop().await;
    m.price_after(0, 94.0).await;
    *m.gw.net.lock() = 0;
    refuse_removals(&m.db);
    let sold = || vec![order_row("X1", "SELL", 65, "complete")];
    for _ in 0..3 {
        m.order_book(sold()).await;
        m.clock.advance(chrono::Duration::seconds(5));
    }
    assert_eq!(m.mon.leg_count(), 1, "enforced as long as it is saved");
    assert!(!cleared(&m), "the page is not told that it went");
    let told = m.alerts.lock().clone();
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("could not be removed"), "{told:?}");
    // The trader enters again: this stop is what protects the position.
    *m.gw.net.lock() = 65;
    m.price_after(0, 93.0).await;
    assert_eq!(m.sent(), [-65, -65]);
}

/// The removal is tried again until it is written, and its alert then ends.
#[tokio::test]
async fn a_stop_that_could_not_be_removed_goes_once_the_database_takes_it() {
    let m = monitor();
    m.save_stop().await;
    m.price_after(0, 94.0).await;
    *m.gw.net.lock() = 0;
    refuse_removals(&m.db);
    let sold = || vec![order_row("X1", "SELL", 65, "complete")];
    m.order_book(sold()).await;
    assert_eq!(m.mon.leg_count(), 1);
    let db = m.db.conn().unwrap();
    db.execute_batch("DROP TRIGGER keep_stops").unwrap();
    drop(db);
    m.clock.advance(chrono::Duration::seconds(5));
    m.order_book(sold()).await;
    assert_eq!(m.mon.leg_count(), 0);
    assert!(m.store.active_sl(None).unwrap().is_empty());
    assert!(cleared(&m));
    assert_eq!((m.alerts.lock().len(), m.over.lock().len()), (1, 1));
}

/// C8: a removal the database refused was answered as a success, and the
/// page dropped a stop that is still enforced.
#[tokio::test(start_paused = true)]
async fn a_removal_the_database_refused_is_an_error_and_the_stop_stays() {
    let (h, who) = with_a_live_stop().await;
    refuse_removals(&h.ctx.sqlite);
    let body = json!({"symbol": OPT, "exchange": "NFO", "product": "MIS"});
    let r = req(
        Method::DELETE,
        "/scalping/api/sl",
        Some(body),
        Some(&who.0),
        Some(&who.1),
    );
    let (s, b) = call(&h, r).await;
    assert_eq!(s, StatusCode::INTERNAL_SERVER_ERROR, "{}", b);
    assert_eq!(b["status"], "error");
    let why = b["message"].as_str().unwrap_or_default();
    assert!(why.contains("still active"), "{}", why);
    assert_eq!(stops(&h), 1);
    assert_eq!(h.ctx.scalping.monitor.leg_count(), 1);
    h.shutdown().await;
}

/// C7: a stop on a contract that expired (29 September) stayed active for
/// ever. The monitor removes it at its start; one that expires today stays.
#[tokio::test]
async fn a_stop_on_an_expired_contract_is_removed_at_the_start() {
    let h = H::new().await;
    let mon = h.ctx.scalping.monitor.clone();
    wait_for(|| mon.is_running()).await;
    mon.stop().await;
    let on = |symbol: &str| SlUpsert {
        symbol: symbol.into(),
        ..leg("live")
    };
    // The app's day is 3 October 2026.
    let (expired, today) = ("NIFTY29SEP2622000CE", "NIFTY03OCT2622000CE");
    h.ctx.scalping.store.upsert_sl(&on(expired)).unwrap();
    h.ctx.scalping.store.upsert_sl(&on(today)).unwrap();
    let open = || {
        open_live_obligations(&h.ctx, "zerodha")
            .unwrap()
            .scalping_stops
    };
    assert_eq!(open(), 1, "the expired one holds nothing back");
    mon.start();
    wait_for(|| mon.leg_count() == 1 && stops(&h) == 1).await;
    let left = h.ctx.scalping.store.active_sl(None).unwrap();
    assert_eq!(
        left.iter().map(|s| s.symbol.as_str()).collect::<Vec<_>>(),
        [today]
    );
    assert_eq!(mon.leg_count(), 1);
    h.shutdown().await;
}
