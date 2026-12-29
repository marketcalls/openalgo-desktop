//! A position that turned twice, from short to long and to short again, or the
//! other way round. A stop-loss or a target set for the first short was still
//! there after the first turn, as a row for the other side, and counted for the
//! second short: its old target bought that back at once. The last review of 29
//! December, its second finding: hold 65 short with both, buy 130 with nothing
//! ticked, then sell 130 with (A) only SL ticked, (B) only Target, (C) neither.
//!
//! No level from before two turns is on the new position, whatever is ticked,
//! and a position book that is late or lost takes no stop away that is right.

use super::closes::Page;
use super::leftover::{quote, refuse_removals};
use super::old_stops::why;
use super::server_stop::{short, Stop};
use super::three_orders::Dice;
use super::*;
use openalgo_desktop_lib::scalping::monitor::{
    Answer, Distance, Levels, NewOrder, NotSent, Placing,
};

/// What the stop of a short with a target alone is kept as.
const NO_STOP_ABOVE: f64 = 9_007_199_254_740_991.0;
/// Where the trader set the stop-loss and the target of the first position, in
/// points from 100.
const OLD: Ticks = ticked(Some(12.0), Some(14.0));
const NOTHING: Ticks = ticked(None, None);
const ONLY_SL: Ticks = ticked(Some(5.0), None);
const ONLY_TARGET: Ticks = ticked(None, Some(10.0));
const BOTH: Ticks = ticked(Some(5.0), Some(10.0));

/// The predefined levels that are ticked beside an order, in points.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Ticks {
    sl: Option<f64>,
    target: Option<f64>,
}

const fn ticked(sl: Option<f64>, target: Option<f64>) -> Ticks {
    Ticks { sl, target }
}

impl Ticks {
    fn in_the_request(self) -> Value {
        let level = |points: Option<f64>| points.map(|p| json!({"value": p, "unit": "PTS"}));
        json!({"sl": level(self.sl), "target": level(self.target), "price": 100})
    }

    fn levels(self) -> Option<Levels> {
        let points = |value| Distance {
            value,
            percent: false,
        };
        (self != NOTHING)
            .then(|| Levels::new(self.sl.map(points), self.target.map(points), Some(100.0)))
    }
}

fn action(side: i64) -> &'static str {
    if side > 0 {
        "BUY"
    } else {
        "SELL"
    }
}

/// The price `points` to the good of a position on `side` that began at 100.
fn better(side: i64, points: f64) -> f64 {
    100.0 + side as f64 * points
}

/// The row of a position on `side` with these levels and no others.
fn row(side: i64, ticks: Ticks) -> Option<Stop> {
    let none = if side > 0 { 0.0 } else { NO_STOP_ABOVE };
    (ticks != NOTHING).then(|| {
        (
            action(side).to_string(),
            ticks.sl.map_or(none, |p| better(side, -p)),
            ticks.target.map_or(0.0, |p| better(side, p)),
        )
    })
}

/// The levels as the trader sets them on the row of a position on `side`.
fn by_hand(side: i64, ticks: Ticks) -> SlUpsert {
    let (word, stop, target) = row(side, ticks).unwrap();
    SlUpsert {
        side: Some(word),
        initial_sl: Some(stop),
        target: Some(target),
        ..leg("live")
    }
}

impl Page {
    /// 65 held on `side`, with a stop-loss and a target set on its row.
    async fn holds_with_levels(&self, side: i64) {
        quote(&self.h, 100.0);
        self.holds(&[(OPT, side * 65)]);
        let scalping = &self.h.ctx.scalping;
        scalping.store.upsert_sl(&by_hand(side, OLD)).unwrap();
        scalping.monitor.sync().await;
    }

    /// 65 held on `side` with its levels, turned by an order with nothing
    /// ticked: the row is for the other side now.
    async fn turned_once(&self, side: i64, secs: i64) {
        self.holds_with_levels(side).await;
        let (s, b) = self.sends(action(-side), 130, Value::Null).await;
        assert_eq!(s, StatusCode::OK, "{b}");
        self.holds(&[(OPT, -side * 65)]);
        self.pass(secs, &[("MOCK-1", action(-side), 130, "complete")])
            .await;
        assert_eq!(self.stop(), row(side, OLD), "nobody has removed it");
    }

    /// The second turn has filled, and the books show it.
    async fn turned_back(&self, side: i64, secs: i64) {
        self.holds(&[(OPT, side * 65)]);
        let filled = [
            ("MOCK-1", action(-side), 130, "complete"),
            ("MOCK-2", action(side), 130, "complete"),
        ];
        self.pass(secs, &filled).await;
    }
}

/// A, B and C of the finding, for a short and for a long, turned back within
/// seconds and after a minute: what is on the row is what the last order
/// brought, and nothing of the first position closes the new one.
#[tokio::test]
async fn no_level_from_before_two_turns_is_on_the_new_position() {
    for side in [-1, 1] {
        for secs in [2, 60] {
            for ticks in [ONLY_SL, ONLY_TARGET, NOTHING, BOTH] {
                let case = format!("side {side}, {secs} s, {ticks:?}");
                let p = Page::open().await;
                p.turned_once(side, secs).await;
                let (s, b) = p.sends(action(side), 130, ticks.in_the_request()).await;
                assert_eq!(s, StatusCode::OK, "{case}: {b}");
                p.turned_back(side, secs).await;
                assert_eq!(p.stop(), row(side, ticks), "{case}");
                // The old levels, where the order has brought none of its own.
                let gone = [(ticks.target.is_none(), 14.0), (ticks.sl.is_none(), -12.0)];
                for (_, points) in gone.into_iter().filter(|(none, _)| *none) {
                    p.price_after(1, better(side, points)).await;
                    assert_eq!(p.sold(OPT), 0, "{case}: closed at {points}");
                }
            }
        }
    }
}

/// C with the price already beyond one of the old levels: the order went out and
/// the next price closed what it had opened.
#[tokio::test]
async fn an_old_level_the_price_is_beyond_goes_before_the_second_turn() {
    for side in [-1, 1] {
        for secs in [2, 60] {
            for points in [-13.0, 15.0] {
                let case = format!("side {side}, {secs} s, at {points}");
                let p = Page::open().await;
                p.turned_once(side, secs).await;
                p.price_after(1, better(side, points)).await;
                assert_eq!(p.sold(OPT), side * 130, "{case}: for the other side");
                let (s, b) = p.sends(action(side), 130, Value::Null).await;
                assert_eq!(s, StatusCode::OK, "{case}: {b}");
                assert_eq!(p.stop(), None, "{case}: before the order fills");
                p.turned_back(side, 2).await;
                p.price_after(1, better(side, points)).await;
                assert_eq!(p.sold(OPT), 0, "{case}: closed at once");
            }
        }
    }
}

/// The database refuses to delete a stop, and to leave its row for the orders.
fn refuse_every_removal(db: &SqliteDb) {
    refuse_removals(db);
    let keep = "CREATE TRIGGER keep_rows BEFORE UPDATE ON scalping_sl_state WHEN NEW.is_active = 0
         BEGIN SELECT RAISE(ABORT, 'disk full'); END;";
    db.conn().unwrap().execute_batch(keep).unwrap();
}

/// The database keeps the old stop: the order that would open a position it
/// counts for is not sent, and why is said. The one that only closes what is
/// held is the way out, and goes.
#[tokio::test]
async fn an_old_stop_that_cannot_be_removed_holds_no_way_out_back() {
    for (side, word) in [(-1, "short"), (1, "long")] {
        let p = Page::open().await;
        p.turned_once(side, 60).await;
        refuse_every_removal(&p.h.ctx.sqlite);
        let (s, b) = p.sends(action(side), 130, Value::Null).await;
        assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE, "{b}");
        let set_for = format!("set for a {word} position");
        for words in ["Nothing was sent", OPT, &set_for, "could not be removed"] {
            assert!(why(&b).contains(words), "{words}: {b}");
        }
        assert_eq!(p.sold(OPT), side * 130, "only the first turn");
        let (s, b) = p.sends(action(side), 65, Value::Null).await;
        assert_eq!(s, StatusCode::OK, "{b}");
        assert_eq!(p.sold(OPT), side * 65);
    }
}

// ----------------------------------------------- what is written, and what stays

impl M {
    /// `held` with the old levels on a row for `side`, set a minute ago.
    async fn with_old_levels(held: i64, side: i64) -> Self {
        let m = monitor();
        *m.gw.net.lock() = held;
        m.store.upsert_sl(&by_hand(side, OLD)).unwrap();
        m.mon.sync().await;
        m.clock.advance(chrono::Duration::seconds(60));
        m
    }

    /// An order of the page for `quantity` (sells negative), up to the broker.
    async fn begins(&self, quantity: i64, ticks: Ticks) -> Result<Placing, NotSent> {
        let leg = self.mon.exit_leg("live", OPT, "NFO", "MIS");
        let order = NewOrder {
            action: action(quantity).into(),
            quantity: quantity.abs(),
            levels: ticks.levels(),
        };
        self.mon.begin_order(&leg, order).await
    }

    /// The same, accepted as `id`.
    async fn orders(&self, id: &str, quantity: i64, ticks: Ticks) {
        let placing = self.begins(quantity, ticks).await.unwrap();
        placing.answered(Answer::Accepted(Some(id))).await;
        self.mon.sync().await;
    }

    /// `secs` of passes with these orders in the order book. A stop that a pass
    /// has set is held then, as in the app, which reads the stops after it.
    async fn passes_and_syncs(&self, secs: i64, rows: &[Value]) {
        self.passes_with(secs, rows).await;
        self.mon.sync().await;
    }

    fn stop_there(&self) -> Option<Stop> {
        let there = self.store.active_sl(None).unwrap().into_iter().next()?;
        let stop = there.current_sl.or(there.initial_sl).unwrap_or_default();
        Some((there.side, stop, there.target.unwrap_or_default()))
    }
}

fn filled(id: &str, quantity: i64) -> Value {
    order_row(id, action(quantity), quantity.abs(), "complete")
}

/// The stop goes with a word of its own: the position is not closed.
#[tokio::test]
async fn the_trader_is_told_that_the_old_stop_was_removed() {
    for (side, was, now) in [(-1, "short", "65 long"), (1, "long", "65 short")] {
        let m = M::with_old_levels(side * 65, side).await;
        m.orders("E1", -side * 130, NOTHING).await;
        *m.gw.net.lock() = -side * 65;
        m.passes_and_syncs(5, &[filled("E1", -side * 130)]).await;
        assert_eq!(m.stop_there(), row(side, OLD));
        let told = m.alerts.lock().len();
        m.orders("E2", side * 130, NOTHING).await;
        assert_eq!(m.stop_there(), None);
        let over = m.over.lock().clone();
        let set_for = format!("it was set for a {was} position");
        for words in [OPT, &set_for, now, "removed"] {
            assert!(over.iter().any(|t| t.contains(words)), "{words}: {over:?}");
        }
        assert!(!over.join("\n").contains("is closed"), "{over:?}");
        assert_eq!(m.alerts.lock().len(), told, "{:?}", m.alerts.lock());
    }
}

/// Turned, with the stop of the new side set, and the position book still shows
/// the old side, or cannot be read: another order on the new side takes no stop
/// away.
#[tokio::test]
async fn a_late_or_lost_position_book_removes_no_stop_that_is_right() {
    for side in [-1, 1] {
        for lost in [false, true] {
            let case = format!("side {side}, lost {lost}");
            let m = monitor();
            *m.gw.net.lock() = -side * 65;
            m.orders("E1", side * 130, BOTH).await;
            let rows = [filled("E1", side * 130)];
            m.passes_and_syncs(5, &rows).await;
            assert_eq!(m.stop_there(), row(side, BOTH), "{case}: by its fill");
            *m.gw.unread.lock() = lost.then_some("Too many requests");
            m.orders("E2", side * 65, NOTHING).await;
            let rows = [filled("E1", side * 130), filled("E2", side * 65)];
            m.passes_and_syncs(15, &rows).await;
            assert_eq!(m.stop_there(), row(side, BOTH), "{case}");
            *m.gw.unread.lock() = None;
            *m.gw.net.lock() = side * 130;
            m.passes_and_syncs(45, &rows).await;
            assert_eq!(m.stop_there(), row(side, BOTH), "{case}: at the end");
            assert!(m.sent().is_empty(), "{case}");
        }
    }
}

/// The same with a stop that was set by hand while the book was not read since,
/// and with a book that has no row for the position: neither shows a turn.
#[tokio::test]
async fn a_book_that_does_not_say_removes_no_stop() {
    for side in [-1, 1] {
        for unread in [None, Some("Too many requests")] {
            let m = M::with_old_levels(side * 65, side).await;
            *m.gw.unread.lock() = unread;
            *m.gw.empty.lock() = unread.is_none();
            m.orders("E1", side * 65, ONLY_TARGET).await;
            *m.gw.unread.lock() = None;
            *m.gw.empty.lock() = false;
            *m.gw.net.lock() = side * 130;
            m.passes_and_syncs(45, &[filled("E1", side * 65)]).await;
            let (word, stop, _) = row(side, OLD).unwrap();
            let want = Some((word, stop, better(side, 10.0)));
            assert_eq!(m.stop_there(), want, "side {side}, {unread:?}");
        }
    }
}

/// The position book is behind the first turn, or cannot be read, when the second
/// order is pressed. The first one is known to have filled, so what was set for
/// the position it turned goes all the same.
#[tokio::test]
async fn a_late_or_lost_position_book_keeps_no_old_level() {
    for side in [-1, 1] {
        for lost in [false, true] {
            for ticks in [NOTHING, ONLY_SL, ONLY_TARGET, BOTH] {
                let case = format!("side {side}, lost {lost}, {ticks:?}");
                let m = M::with_old_levels(side * 65, side).await;
                m.orders("E1", -side * 130, NOTHING).await;
                m.passes_and_syncs(5, &[filled("E1", -side * 130)]).await;
                assert_eq!(m.stop_there(), row(side, OLD), "{case}");
                *m.gw.unread.lock() = lost.then_some("Too many requests");
                m.orders("E2", side * 130, ticks).await;
                assert_eq!(m.stop_there(), None, "{case}: before the order fills");
                *m.gw.unread.lock() = None;
                let rows = [filled("E1", -side * 130), filled("E2", side * 130)];
                m.passes_and_syncs(10, &rows).await;
                assert_eq!(m.stop_there(), row(side, ticks), "{case}");
            }
        }
    }
}

/// The new side was closed again and the position book still shows the one before
/// the first turn, while the price is beyond the stop: that stop would close the
/// next position at once. It is no proof of a turn, so nothing is sent until the
/// position book has caught up, as before.
#[tokio::test]
async fn an_order_waits_while_the_book_shows_the_side_before_the_last_two_orders() {
    for side in [-1, 1] {
        let m = monitor();
        *m.gw.net.lock() = -side * 65;
        m.orders("E1", side * 130, ONLY_SL).await;
        let first = filled("E1", side * 130);
        m.passes_and_syncs(5, std::slice::from_ref(&first)).await;
        assert_eq!(m.stop_there(), row(side, ONLY_SL), "side {side}");
        m.price_after(1, better(side, -6.0)).await;
        m.orders("E2", -side * 65, NOTHING).await;
        let both = [first, filled("E2", -side * 65)];
        // One pass: the price is still a fresh one.
        m.passes_and_syncs(5, &both).await;
        assert_eq!(m.stop_there(), row(side, ONLY_SL), "side {side}: its exit");
        let answer = m.begins(side * 65, NOTHING).await.err();
        let (status, why) = answer.map(|no| (no.status, no.why)).unwrap_or_default();
        let waits = status == 409 && why.contains("has just filled");
        assert!(waits, "side {side}: {status} {why}");
        *m.gw.net.lock() = 0;
        m.passes_and_syncs(45, &both).await;
        m.orders("E3", side * 65, NOTHING).await;
        assert_eq!(m.stop_there(), None, "side {side}: caught up");
        assert!(m.sent().is_empty(), "side {side}: {:?}", m.sent());
    }
}

/// Samco states a position in two sizes, of which the smaller one is certain. One
/// on the other side than the stop is for proves the turn: the stop goes before
/// the order, wherever the price is, and also when the position book is read only
/// then, because an order placed elsewhere has just ended.
#[tokio::test]
async fn a_part_that_is_certain_on_the_other_side_takes_the_old_stop_away() {
    let mut wrong = Vec::new();
    for (side, now) in [(-1, "at least 65 long"), (1, "at least 65 short")] {
        for (beyond, read_anew) in [(false, false), (true, false), (true, true)] {
            let m = M::with_old_levels(-side * 65, side).await;
            *m.gw.at_least.lock() = true;
            if beyond {
                m.price_after(1, better(side, -13.0)).await;
            }
            if read_anew {
                m.mon.contract_traded(OPT, "NFO");
            }
            m.orders("E1", side * 130, NOTHING).await;
            let (there, over) = (m.stop_there(), m.over.lock().clone());
            let told = over.iter().any(|t| t.contains(now));
            if there.is_some() || !told || !m.sent().is_empty() {
                wrong.push(format!(
                    "{now}, beyond {beyond}, read anew {read_anew}: {there:?}, told {over:?}"
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// On the stop's own side such a part keeps the stop, though the orders have turned
/// the position: nobody can say which of them the position book has.
#[tokio::test]
async fn a_part_that_is_certain_on_its_own_side_keeps_the_stop() {
    for side in [-1, 1] {
        let m = M::with_old_levels(side * 65, side).await;
        m.orders("E1", -side * 130, NOTHING).await;
        *m.gw.at_least.lock() = true;
        m.passes_and_syncs(5, &[filled("E1", -side * 130)]).await;
        m.orders("E2", side * 130, NOTHING).await;
        assert_eq!(m.stop_there(), row(side, OLD), "side {side}");
    }
}

/// The first turn is not known to have filled, by the order book or by the
/// position book, when the second order is pressed: the old levels stay, as they
/// may be right. Once both have filled the row is written new for what the second
/// one brought.
#[tokio::test]
async fn an_order_from_the_other_side_writes_the_whole_row() {
    for side in [-1, 1] {
        for ticks in [ONLY_SL, ONLY_TARGET, BOTH] {
            let case = format!("side {side}, {ticks:?}");
            let m = M::with_old_levels(side * 65, side).await;
            m.orders("E1", -side * 130, NOTHING).await;
            m.orders("E2", side * 130, ticks).await;
            assert_eq!(m.stop_there(), row(side, OLD), "{case}");
            let rows = [filled("E1", -side * 130), filled("E2", side * 130)];
            m.passes_and_syncs(10, &rows).await;
            assert_eq!(m.stop_there(), row(side, ticks), "{case}");
        }
    }
}

/// From flat too: a row that is left over there is not the new position's.
#[tokio::test]
async fn an_order_from_flat_writes_the_whole_row() {
    for side in [-1, 1] {
        for ticks in [ONLY_SL, ONLY_TARGET, BOTH] {
            let m = M::with_old_levels(0, side).await;
            m.orders("E1", side * 65, ticks).await;
            assert_eq!(m.stop_there(), row(side, ticks), "side {side}, {ticks:?}");
            *m.gw.net.lock() = side * 65;
            m.passes_and_syncs(10, &[filled("E1", side * 65)]).await;
            assert_eq!(m.stop_there(), row(side, ticks), "side {side}, {ticks:?}");
        }
    }
}

/// Two orders from flat, the second with one level only, and it fills first: it
/// adds to what the first one opens, and leaves that order's other level.
#[tokio::test]
async fn the_levels_of_an_order_that_is_filling_stay_beside_the_next_one() {
    for side in [-1, 1] {
        for (ticks, want) in [
            (ticked(None, Some(20.0)), ticked(Some(5.0), Some(20.0))),
            (ticked(Some(7.0), None), ticked(Some(7.0), Some(10.0))),
        ] {
            let m = monitor();
            *m.gw.net.lock() = 0;
            m.orders("E1", side * 65, BOTH).await;
            m.orders("E2", side * 65, ticks).await;
            *m.gw.net.lock() = side * 65;
            let open = order_row("E1", action(side), 65, "open");
            m.passes_and_syncs(5, &[open, filled("E2", side * 65)])
                .await;
            *m.gw.net.lock() = side * 130;
            let rows = [filled("E1", side * 65), filled("E2", side * 65)];
            m.passes_and_syncs(10, &rows).await;
            assert_eq!(m.stop_there(), row(side, want), "side {side}, {ticks:?}");
        }
    }
}

/// A target that is no price, on a Sell at 8: beside it nothing of an earlier
/// short stays, neither after two turns nor from flat. The stop-loss it came
/// with is set, and the trader is told what is not.
#[tokio::test]
async fn beside_a_target_that_is_no_price_no_older_level_stays() {
    let old = SlUpsert {
        entry_price: Some(8.0),
        initial_sl: Some(12.0),
        target: Some(4.0),
        side: Some("SELL".into()),
        ..leg("live")
    };
    for from_flat in [true, false] {
        for (sl, want, says) in [
            (None, None, "set it on its row yourself."),
            (
                Some(5.0),
                short(13.0),
                "If you want a target, set it on the row of the position yourself.",
            ),
        ] {
            let case = format!("from flat {from_flat}, stop-loss {sl:?}");
            let p = Page::open().await;
            quote(&p.h, 8.0);
            p.holds(&[(OPT, if from_flat { 0 } else { -65 })]);
            let scalping = &p.h.ctx.scalping;
            scalping.store.upsert_sl(&old).unwrap();
            scalping.monitor.sync().await;
            let mut rows = Vec::new();
            if !from_flat {
                p.sends("BUY", 130, Value::Null).await;
                p.holds(&[(OPT, 65)]);
                rows.push(("MOCK-1", "BUY", 130, "complete"));
            }
            p.pass(60, &rows).await;
            let quantity = if from_flat { 65 } else { 130 };
            let sl = sl.map(|points| json!({"value": points, "unit": "PTS"}));
            let levels = json!({"sl": sl, "target": {"value": 10, "unit": "PTS"}, "price": 8});
            let (s, b) = p.sends("SELL", quantity, levels).await;
            assert_eq!(s, StatusCode::OK, "{case}: {b}");
            p.holds(&[(OPT, -65)]);
            let id = if from_flat { "MOCK-1" } else { "MOCK-2" };
            rows.push((id, "SELL", quantity, "complete"));
            p.pass(1, &rows).await;
            assert_eq!(p.stop(), want, "{case}");
            let words = [OPT, "its predefined target is not set, because", says];
            assert!(p.hears(&words).await, "{case}: {:?}", p.alerts());
        }
    }
}

// ----------------------------------------------------- generated sequences

/// Plays of one kind.
const PLAYS: std::ops::RangeInclusive<u64> = 1..=60;
/// The orders of one play.
const ORDERS: usize = 6;
/// Seconds of passes after each order.
const PASSES: i64 = 10;

/// One contract whose position is turned again and again, with something else
/// ticked beside each order and every level at another price, so that each says
/// which order brought it.
struct Turns {
    m: M,
    dice: Dice,
    /// What is really held.
    held: i64,
    /// The row as it has to be, while the position book is never late.
    want: Option<Stop>,
    /// Levels of positions that have been turned since.
    dead: Vec<f64>,
    rows: Vec<Value>,
    story: Vec<String>,
}

fn levels_of(there: &Option<Stop>) -> Vec<f64> {
    let levels = there.iter().flat_map(|(_, stop, target)| [*stop, *target]);
    levels.filter(|p| *p > 0.0 && *p < NO_STOP_ABOVE).collect()
}

impl Turns {
    async fn begin(seed: u64) -> Self {
        let mut dice = Dice::seeded(seed);
        let side = dice.pick(&[-1, 1]);
        let held = side * dice.pick(&[65, 130]);
        let m = M::with_old_levels(held, side).await;
        Self {
            m,
            dice,
            held,
            want: row(side, OLD),
            dead: Vec::new(),
            rows: Vec::new(),
            story: vec![format!("held {held}")],
        }
    }

    /// The row after an order for `q` with `ticks` that moved the position from
    /// `before`: an order that adds changes what it brought, one that opens a
    /// position or turns one begins anew, and one that takes leaves it.
    fn expects(&mut self, before: i64, q: i64, ticks: Ticks, fills: bool) {
        let side = q.signum();
        let is_own = |r: &Stop| r.0 == action(side);
        let own = self.want.clone().filter(is_own);
        if before * side < 0 && own.is_some() {
            self.want = None;
        }
        let held = before + if fills { q } else { 0 };
        if held == 0 {
            self.want = None;
        } else if fills && held * side > 0 && ticks != NOTHING {
            let new = row(side, ticks);
            self.want = match (own.filter(|_| before * side > 0), new) {
                (Some((word, stop, target)), Some((_, sl, tp))) => Some((
                    word,
                    if ticks.sl.is_some() { sl } else { stop },
                    if ticks.target.is_some() { tp } else { target },
                )),
                (_, new) => new,
            };
        }
    }

    /// One order, and the books after it: in time, or late.
    async fn order(&mut self, n: usize, may_be_late: bool) -> Result<(), String> {
        let side = self.dice.pick(&[-1, 1]);
        let q = side * self.dice.pick(&[65, 130, 195]);
        let step = n as f64 / 8.0;
        let sl = self.dice.pick(&[None, None, Some(4.0 + step)]);
        let target = self.dice.pick(&[None, None, Some(8.0 + step)]);
        let ticks = ticked(sl, target);
        let fills = self.dice.of(6) > 0;
        let before = self.held;
        let shows = *self.m.gw.net.lock() == before;
        let turns = before * side < 0;
        let there = self.m.stop_there().filter(|r| r.0 == action(side));
        if turns {
            self.dead.extend(levels_of(&there));
        }
        if self.dice.of(3) == 0 && there.is_some() && turns {
            let beyond = better(side, self.dice.pick(&[-13.0, 15.0]));
            self.story
                .push(format!("price {beyond}, the book shows it {shows}"));
            self.m.price_after(0, beyond).await;
        }
        let id = format!("E{}", n + 1);
        self.m.orders(&id, q, ticks).await;
        self.m.price_after(0, 100.0).await;
        self.expects(before, q, ticks, fills);
        let status = if fills { "complete" } else { "rejected" };
        self.held += if fills { q } else { 0 };
        self.rows.push(order_row(&id, action(q), q.abs(), status));
        let late = may_be_late && self.dice.of(2) == 0;
        // Late: it is one order behind.
        *self.m.gw.net.lock() = if late { before } else { self.held };
        // A zero is only believed after half a minute.
        let secs = if self.held == 0 && !late { 45 } else { PASSES };
        self.m.passes_and_syncs(secs, &self.rows).await;
        let now = self.m.stop_there();
        self.story.push(format!(
            "{id} {q} with {ticks:?}, {status}, late {late}: holds {}, row {now:?}",
            self.held
        ));
        self.judge(&now, may_be_late)
    }

    fn judge(&self, now: &Option<Stop>, may_be_late: bool) -> Result<(), String> {
        if !may_be_late && *now != self.want {
            return Err(format!("not {:?}", self.want));
        }
        let own = now.clone().filter(|r| r.0 == action(self.held));
        let back = levels_of(&own.filter(|_| self.held != 0));
        match back.iter().find(|p| self.dead.contains(p)) {
            Some(p) => Err(format!("{p} is from before a turn")),
            None if !self.m.sent().is_empty() => Err(format!("sent {:?}", self.m.sent())),
            None => Ok(()),
        }
    }
}

async fn plays(may_be_late: bool) {
    let mut wrong = Vec::new();
    for seed in PLAYS {
        let mut t = Turns::begin(seed).await;
        for n in 0..ORDERS {
            if let Err(what) = t.order(n, may_be_late).await {
                wrong.push(format!("{seed}: {what} after {:#?}", t.story));
                break;
            }
        }
    }
    let first: Vec<_> = wrong.iter().take(3).collect();
    assert!(wrong.is_empty(), "{} wrong, {first:#?}", wrong.len());
}

/// Six orders each: after every one the row is what the orders since the last
/// turn have brought, and no price closes a position by a level of another one.
#[tokio::test]
async fn turned_again_and_again_the_row_is_what_the_last_orders_brought() {
    plays(false).await;
}

/// The same with a position book that is late for some of the orders: no level
/// comes back that was there before the position turned.
#[tokio::test]
async fn turned_beside_a_late_position_book_no_older_level_comes_back() {
    plays(true).await;
}
