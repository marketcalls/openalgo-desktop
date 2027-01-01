//! web: subscribers/strategy_book_subscriber.py, test_strategy_book_prune_lock.py

use super::*;
use openalgo_desktop_lib::clock::ManualClock;
use openalgo_desktop_lib::db::sqlite::SqliteDb;
use openalgo_desktop_lib::events::{Event, Mode, OrderMeta, OrderUpdate};
use openalgo_desktop_lib::strategy::book::{
    BookFill, BookOrder, Booked, StrategyBook, StrategyLeg,
};
use openalgo_desktop_lib::strategy::RunMode;
use std::sync::Arc;

fn placed(orderid: &str, strategy: &str) -> Event {
    Event::OrderPlaced {
        meta: OrderMeta {
            mode: Mode::Live,
            api_type: "placeorder".into(),
            request_data: json!({}),
            response_data: json!({}),
        },
        strategy: strategy.into(),
        symbol: "SBIN".into(),
        exchange: "NSE".into(),
        action: "BUY".into(),
        quantity: 10.into(),
        pricetype: "MARKET".into(),
        product: "MIS".into(),
        orderid: orderid.into(),
    }
}

fn fill(orderid: &str, action: &str, qty: i64, price: f64, status: &str) -> Event {
    Event::OrderUpdate(OrderUpdate {
        mode: Mode::Live.as_str().into(),
        orderid: orderid.into(),
        action: action.into(),
        order_status: status.into(),
        filled_quantity: qty.into(),
        average_price: price,
        ..Default::default()
    })
}

/// The Live legs of MyAlgo.
fn legs(book: &StrategyBook) -> Vec<StrategyLeg> {
    book.counted_legs(RunMode::Live, Some("MyAlgo")).unwrap().0
}

/// Remember a Live order of MyAlgo.
fn tag(book: &StrategyBook, orderid: &str) -> openalgo_desktop_lib::error::Result<bool> {
    book.record_order(&BookOrder {
        orderid,
        mode: RunMode::Live,
        user_id: "",
        strategy: "MyAlgo",
        symbol: "SBIN",
        exchange: "NSE",
        product: "MIS",
    })
}

/// Book a Live fill.
fn book_fill(
    book: &StrategyBook,
    orderid: &str,
    quantity: f64,
    price: f64,
    action: &str,
) -> openalgo_desktop_lib::error::Result<Option<Booked>> {
    book.apply_fill(&BookFill {
        orderid,
        mode: RunMode::Live,
        filled_quantity: quantity,
        average_price: price,
        action,
        completes_order: true,
    })
}

#[tokio::test]
async fn tags_and_fills_book_a_position_per_strategy() {
    let a = app();
    a.ctx.bus.publish(placed("O1", "MyAlgo"));
    a.ctx.bus.publish(fill("O1", "BUY", 10, 500.0, "complete"));
    let book = a.ctx.strategy.book.clone();
    assert!(a.until(|| legs(&book).len() == 1).await);
    let l = &legs(&book)[0];
    assert_eq!((l.quantity, l.average_price), (10.0, 500.0));
    // A duplicate fill books nothing; the closing fill realizes.
    a.ctx.bus.publish(fill("O1", "BUY", 10, 500.0, "complete"));
    a.ctx.bus.publish(placed("O2", "MyAlgo"));
    a.ctx.bus.publish(fill("O2", "SELL", 10, 510.0, "complete"));
    assert!(a.until(|| legs(&book)[0].quantity == 0.0).await);
    let l = &legs(&book)[0];
    assert_eq!(l.realized_pnl, 100.0);
}

#[tokio::test]
async fn a_fill_that_beats_its_tag_is_buffered_and_drained() {
    let a = app();
    let book = &a.ctx.strategy.book;
    assert!(book_fill(book, "O9", 5.0, 100.0, "BUY").unwrap().is_none());
    assert_eq!(book.pending_fill_count().unwrap(), 1);
    tag(book, "O9").unwrap();
    assert_eq!(book.pending_fill_count().unwrap(), 0);
    let l = legs(book);
    assert_eq!(l[0].quantity, 5.0);
}

#[tokio::test]
async fn partials_are_priced_from_the_change_in_notional() {
    let a = app();
    let book = &a.ctx.strategy.book;
    tag(book, "P1").unwrap();
    book_fill(book, "P1", 4.0, 100.0, "BUY").unwrap();
    book_fill(book, "P1", 10.0, 103.0, "BUY").unwrap(); // last 6 at 105
    let l = legs(book);
    assert!((l[0].average_price - 103.0).abs() < 1e-9);
    assert_eq!(l[0].quantity, 10.0);
}

#[tokio::test]
async fn an_untagged_order_never_books() {
    let a = app();
    let book = &a.ctx.strategy.book;
    let untagged = BookOrder {
        orderid: "T1",
        mode: RunMode::Live,
        user_id: "",
        strategy: "",
        symbol: "SBIN",
        exchange: "NSE",
        product: "MIS",
    };
    assert!(!book.record_order(&untagged).unwrap());
    book_fill(book, "T1", 10.0, 100.0, "BUY").unwrap();
    assert!(book.counted_legs(RunMode::Live, None).unwrap().0.is_empty());
}

// ------------------------------------------------- crash atomicity (DB-02)

/// A book over its own database, so a test can install a fault trigger.
fn bare_book() -> (Arc<StrategyBook>, Arc<SqliteDb>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let db = Arc::new(SqliteDb::new(&dir.path().join("openalgo.db")).unwrap());
    let book = Arc::new(StrategyBook::new(
        db.clone(),
        ManualClock::new(ist(2026, 10, 7, 10, 0)),
        (3, 0),
    ));
    (book, db, dir)
}

/// Make the watermark write fail, as a crash right after the position
/// write would leave it.
fn fail_watermark(db: &SqliteDb, on: bool) {
    let sql = if on {
        "CREATE TRIGGER fail_watermark BEFORE UPDATE OF applied_quantity \
         ON strategy_order_tags BEGIN SELECT RAISE(ABORT, 'injected fault'); END;"
    } else {
        "DROP TRIGGER fail_watermark;"
    };
    db.conn().unwrap().execute_batch(sql).unwrap();
}

/// `(quantity, realized_pnl)` of the one MyAlgo leg, if any.
fn leg_of(book: &StrategyBook) -> Option<(f64, f64)> {
    legs(book).first().map(|l| (l.quantity, l.realized_pnl))
}

#[tokio::test]
async fn a_fill_replayed_after_a_failed_watermark_is_booked_once() {
    let (book, db, _dir) = bare_book();
    tag(&book, "F1").unwrap();
    fail_watermark(&db, true);
    assert!(book_fill(&book, "F1", 10.0, 100.0, "BUY").is_err());
    // The position write rolled back with the watermark.
    assert_eq!(leg_of(&book), None);
    fail_watermark(&db, false);
    // The same fill again (a replay after restart): booked exactly once.
    book_fill(&book, "F1", 10.0, 100.0, "BUY").unwrap();
    assert_eq!(leg_of(&book), Some((10.0, 0.0)));

    // A partial close under the same fault: P&L is realized once too.
    tag(&book, "F2").unwrap();
    fail_watermark(&db, true);
    assert!(book_fill(&book, "F2", 4.0, 110.0, "SELL").is_err());
    assert_eq!(leg_of(&book), Some((10.0, 0.0)));
    fail_watermark(&db, false);
    book_fill(&book, "F2", 4.0, 110.0, "SELL").unwrap();
    assert_eq!(leg_of(&book), Some((6.0, 40.0)));
}

#[tokio::test]
async fn a_buffered_fill_whose_drain_fails_is_booked_once_on_the_next_drain() {
    let (book, db, _dir) = bare_book();
    assert!(book_fill(&book, "D1", 10.0, 100.0, "BUY")
        .unwrap()
        .is_none());
    fail_watermark(&db, true);
    assert!(tag(&book, "D1").is_err());
    // Nothing booked, and the buffered fill is still there to drain.
    assert_eq!(leg_of(&book), None);
    assert_eq!(book.pending_fill_count().unwrap(), 1);
    fail_watermark(&db, false);
    tag(&book, "D1").unwrap();
    assert_eq!(book.pending_fill_count().unwrap(), 0);
    assert_eq!(leg_of(&book), Some((10.0, 0.0)));
}

#[tokio::test]
async fn a_failed_pending_row_delete_rolls_the_fill_back_with_it() {
    let (book, db, _dir) = bare_book();
    assert!(book_fill(&book, "D2", 5.0, 100.0, "BUY").unwrap().is_none());
    db.conn()
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER fail_drain BEFORE DELETE ON strategy_pending_fills \
             BEGIN SELECT RAISE(ABORT, 'injected fault'); END;",
        )
        .unwrap();
    assert!(tag(&book, "D2").is_err());
    // The position, the watermark and the buffered row moved together.
    assert_eq!(leg_of(&book), None);
    assert_eq!(book.pending_fill_count().unwrap(), 1);
    db.conn()
        .unwrap()
        .execute_batch("DROP TRIGGER fail_drain;")
        .unwrap();
    tag(&book, "D2").unwrap();
    assert_eq!(leg_of(&book), Some((5.0, 0.0)));
    assert_eq!(book.pending_fill_count().unwrap(), 0);
}

fn holds(c: &rusqlite::Connection, sql: &str) -> bool {
    c.query_row(sql, [], |r| r.get(0)).unwrap()
}

/// Web test/test_strategy_book_owner_and_migration.py::test_a_column_migration_that_fails_leaves_the_book_uninitialized
///
/// openalgo#2641. Desktop already holds this: the book's tables, with
/// `applied_notional` in its CREATE TABLE since the book was ported, are one
/// migration step that rolls back and stays unrecorded when it fails, and the
/// failure fails the database open, so the app never starts on a half-built
/// book. The next open runs the step again.
#[test]
fn a_book_migration_that_fails_fails_the_open_and_runs_again_on_the_next() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("openalgo.db");
    // A table in the book's way that its step cannot index.
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute_batch("CREATE TABLE strategy_positions (id INTEGER PRIMARY KEY);")
        .unwrap();
    assert!(SqliteDb::new(&path).is_err());
    {
        let c = rusqlite::Connection::open(&path).unwrap();
        assert!(!holds(
            &c,
            "SELECT EXISTS(SELECT 1 FROM migrations WHERE name = '073_strategy_book')"
        ));
        assert!(
            !holds(
                &c,
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name = 'strategy_order_tags')"
            ),
            "the failed step was not rolled back whole"
        );
        c.execute_batch("DROP TABLE strategy_positions;").unwrap();
    }
    let db = SqliteDb::new(&path).unwrap();
    let c = db.conn().unwrap();
    assert!(holds(
        &c,
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('strategy_order_tags') WHERE name = 'applied_notional')"
    ));
}
