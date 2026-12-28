//! The same order approved twice goes out once, however long the reads before
//! its check, the database and the broker take, and an honest second order is
//! not held back longer than the window.

use super::*;

/// One chat's book, and the clock in seconds from the start of the test.
struct Desk {
    limits: RiskLimits,
    start: DateTime<Utc>,
    book: Book,
}

impl Desk {
    fn new(window: i64) -> Desk {
        let mut limits = RiskLimits::defaults(std::path::Path::new("/data"));
        limits.trading_enabled = true;
        limits.require_analyzer_mode = false;
        limits.duplicate_order_window_seconds = window;
        Desk {
            limits,
            start: Utc::now(),
            book: Book::default(),
        }
    }

    fn at(&self, seconds: f64) -> DateTime<Utc> {
        self.start + Duration::milliseconds((seconds * 1000.0).round() as i64)
    }

    fn check_in(&self, book: &mut Book, symbol: &str, approved: f64, checked: f64) -> Verdict {
        let order = json!({"symbol": symbol, "exchange": "NSE", "action": "BUY",
            "quantity": 1, "product": "MIS"});
        let live = Gate {
            kill_switch_file_present: false,
            analyzer_mode: Some(false),
        };
        let at = Moment {
            approved: self.at(approved),
            now: self.at(checked),
        };
        let token = format!("{} at {}", symbol, checked);
        check_order(&self.limits, &live, book, &obj(&order), at, Some(&token))
    }

    /// An order of this chat, allowed at `seconds` and not settled.
    fn send(&mut self, symbol: &str, seconds: f64) -> Verdict {
        let mut book = std::mem::take(&mut self.book);
        let v = self.check_in(&mut book, symbol, seconds, seconds);
        self.book = book;
        assert!(v.allowed, "{:?}", v);
        v
    }

    fn settle(&mut self, v: &Verdict, seconds: f64, answered: bool) {
        let now = self.at(seconds);
        assert!(settle(&mut self.book, v, now, answered));
    }

    /// The same order approved and checked at these seconds, from this chat
    /// and from another one: both are refused, or neither.
    fn again(&self, approved: f64, checked: f64) -> Option<String> {
        let mut own = self.book.clone();
        let mut other = Book {
            other_chats: vec![self.book.clone()],
            ..Book::default()
        };
        let own = self.check_in(&mut own, "SBIN", approved, checked);
        let other = self.check_in(&mut other, "SBIN", approved, checked);
        assert_eq!(own.allowed, other.allowed, "{:?} {:?}", own, other);
        if own.allowed {
            return None;
        }
        assert_eq!(own.code, RiskCode::DuplicateOrder);
        assert_eq!(other.code, RiskCode::DuplicateOrder);
        assert!(other.reason.contains(" in another chat"), "{:?}", other);
        assert_eq!(other.reason.replace(" in another chat", ""), own.reason);
        Some(own.reason)
    }

    fn table(&self, rows: &[(f64, f64, bool)]) {
        for (approved, checked, refused) in rows {
            let told = self.again(*approved, *checked);
            assert_eq!(told.is_some(), *refused, "{} {}", approved, checked);
        }
    }
}

/// The reads before the check do not use the window up: it is counted to the
/// approval, and an order that went out after the approval is always the same
/// one.
#[test]
fn the_window_ends_at_the_approval_not_at_the_check() {
    let mut desk = Desk::new(10);
    let v = desk.send("SBIN", 0.3);
    desk.settle(&v, 0.3, true);
    desk.table(&[
        (0.0, 0.4, true),
        (0.0, 30.0, true),
        (0.0, 900.0, true),
        (5.0, 35.0, true),
        (10.2, 40.0, true),
        (10.3, 40.0, false),
        (10.3, 10.3, false),
    ]);
    // The web's sentence while it is true, and a plain one after that.
    let told = desk.again(0.0, 9.0).unwrap();
    assert!(told.contains("inside the 10s duplicate window"), "{}", told);
    let told = desk.again(0.0, 30.0).unwrap();
    assert_eq!(
        told,
        "Nothing was sent for this one: the same order (BUY 1 SBIN on NSE) went out 29.7s ago, while this one was being checked or just before you approved it. Look in the Order Book. If you want it a second time, ask for it again."
    );
}

/// The window starts when the outcome came, an answer or none.
#[test]
fn the_window_starts_when_the_outcome_came() {
    for answered in [true, false] {
        let mut desk = Desk::new(10);
        let v = desk.send("SBIN", 0.0);
        desk.settle(&v, 30.0, answered);
        desk.table(&[(31.0, 31.0, true), (39.9, 45.0, true), (40.0, 40.0, false)]);
        let told = desk.again(31.0, 31.0).unwrap();
        assert_eq!(told.contains("no answer came"), !answered, "{}", told);
        assert_eq!(told.contains("Order Book"), !answered, "{}", told);
    }
}

/// An order with no outcome yet holds the same one back for as long as its
/// call may take. One that never settles counts as unanswered from then on:
/// the window more, not hours.
#[test]
fn an_order_on_its_way_holds_the_same_one_back() {
    let mut desk = Desk::new(10);
    desk.send("SBIN", 0.0);
    desk.table(&[
        (0.0, 0.1, true),
        (60.0, 60.0, true),
        (119.9, 119.9, true),
        (129.9, 129.9, true),
        (100.0, 145.0, true),
        (130.0, 130.0, false),
    ]);
    let told = desk.again(60.0, 60.0).unwrap();
    assert!(told.contains("has no answer yet"), "{}", told);
    let told = desk.again(125.0, 125.0).unwrap();
    assert!(told.contains("may have been placed"), "{}", told);
}

/// A window shorter than the wait for the database does not end during it.
#[test]
fn a_short_window_does_not_end_while_a_check_waits() {
    let mut desk = Desk::new(3);
    let v = desk.send("SBIN", 0.1);
    desk.settle(&v, 0.1, true);
    desk.table(&[(0.0, 3.9, true), (3.0, 3.9, true), (3.1, 3.9, false)]);
    // Turned off, nothing is a duplicate.
    let mut off = Desk::new(0);
    off.send("SBIN", 0.1);
    off.table(&[(0.0, 0.2, false)]);
}

/// A clock set back holds the same order back for twice the window at most,
/// or for the one order that was waiting when it happened.
#[test]
fn a_clock_set_back_does_not_hold_an_order_back_for_long() {
    let mut desk = Desk::new(10);
    let v = desk.send("SBIN", 0.0);
    desk.settle(&v, 0.0, true);
    desk.table(&[
        // Set back eight seconds before the approval.
        (-8.0, -8.0, true),
        (9.9, 9.9, true),
        (10.0, 10.0, false),
        // Set back an hour before the approval.
        (-3600.0, -3600.0, false),
        // Set back an hour after it, while the check waited.
        (-1.0, -3600.0, true),
        (-3590.0, -3590.0, false),
    ]);
}

/// The broker refused the first order, so the second goes, also when it was
/// approved before that; and a refusal takes no other order's stamp away.
#[test]
fn a_refused_order_leaves_the_same_one_free() {
    let mut desk = Desk::new(10);
    let v = desk.send("SBIN", 0.0);
    assert!(release(&mut desk.book, &v));
    desk.table(&[(0.0, 5.0, false), (6.0, 6.0, false)]);

    let mut desk = Desk::new(0);
    let first = desk.send("SBIN", 0.0);
    let second = desk.send("SBIN", 1.0);
    desk.settle(&second, 2.0, true);
    assert!(release(&mut desk.book, &first));
    desk.limits.duplicate_order_window_seconds = 10;
    desk.table(&[(3.0, 3.0, true)]);
}

/// Another order allowed meanwhile does not make the book forget one that a
/// waiting check may still repeat; half an hour later it does.
#[test]
fn an_order_is_kept_for_a_check_that_waits() {
    let mut desk = Desk::new(10);
    let v = desk.send("SBIN", 0.3);
    desk.settle(&v, 0.3, true);
    desk.send("RELIANCE", 20.0);
    desk.table(&[(0.0, 30.0, true)]);
    desk.send("RELIANCE", 1900.0);
    assert_eq!((desk.book.recent.len(), desk.book.claims.len()), (1, 1));
}
