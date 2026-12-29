//! Generated sequences of three orders on one contract (monitor level): the
//! page's Buy and Sell keys, the trader's Close and stops that fire, at a
//! broker that fills late, in parts and out of order, rejects and refuses,
//! and whose position book is behind. That book goes through every position
//! there was, fill by fill, and at any of them a price, a Close or a read may
//! come. However they fall: no stop and no Close sells more than is held and
//! not already being sold, a Close that is a success leaves nothing of its row
//! open, which may be from before the position book moved on, the stop is on the
//! side that is held at the end, and it closes exactly that.
//!
//! The same with trouble on top: answers that are lost, spells without an
//! order book or without a position book, restarts, and stops saved by hand on
//! a row that may be behind.
//!
//! And orders that rest at the broker for minutes, on both sides, while the
//! order book cannot be read: beside a trade book that shows what they filled,
//! late or twice or under other numbers, whose rows name the order's quantity
//! or all it has filled so far, or that cannot be read either.
//!
//! And all of that at once while the price stays beyond the stop, on a
//! position book that was too slow for the first order: then the second and
//! the third rule are checked after every pass, too (`protected_or_told`).

use super::protected_or_told::Watch;
use super::*;
use openalgo_desktop_lib::scalping::monitor::{Answer, Ask, Distance, Levels, NewOrder, Sent};
use openalgo_desktop_lib::scalping::store::SlState;
use openalgo_desktop_lib::services::order_reconciler::FirstSeen;
use std::collections::VecDeque;

/// Sequences of one kind, and in one run of the monitor. For a longer search
/// by hand, `SCALPING_SEQUENCES=1601-4000` plays those instead.
const SEQUENCES: std::ops::RangeInclusive<u64> = 401..=800;
const IN_ONE_RUN: u64 = 40;
/// The longest the position book is behind while the order book cannot be
/// read: five seconds a pass, and it has 30 to catch up.
const BEHIND_IN_THE_DARK: u64 = 4;
/// Passes until the last order must be settled, once nothing more happens.
const PASSES_AT_MOST: usize = 40;
/// Passes of 16 seconds after the last order has ended: the position book has
/// 30 to show what it did, and a zero in it must last for 30 more.
const QUIET_PASSES: usize = 6;
/// Seconds between two passes of the order reconciler.
const PASS_SECS: i64 = 2;
/// Passes after the last order in which the price stays beyond the stop.
const PASSES_BEYOND: usize = 30;
/// One lot: what the broker fills at a time.
const LOT: i64 = 65;
/// How often in one sequence something happens at a position the book shows
/// on its way.
const LOOKS: u32 = 8;

/// Marsaglia's xorshift: the same table in every run.
pub(super) struct Dice(u64);

impl Dice {
    pub(super) fn seeded(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    pub(super) fn of(&mut self, sides: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) % sides
    }

    pub(super) fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[usize::try_from(self.of(from.len() as u64)).unwrap()]
    }
}

/// An order at the broker.
struct Working {
    id: String,
    buys: bool,
    quantity: i64,
    filled: i64,
    status: &'static str,
    /// Passes until something becomes of it, and what it fills then.
    wait: u64,
    fills: i64,
    /// When the broker took it.
    at: chrono::DateTime<chrono::Utc>,
}

impl Working {
    fn signed(&self, quantity: i64) -> i64 {
        if self.buys {
            quantity
        } else {
            -quantity
        }
    }

    fn open(&self) -> i64 {
        if self.status == "open" {
            self.quantity - self.filled
        } else {
            0
        }
    }
}

/// What the trade book tells while the order book cannot be read.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
enum Trades {
    #[default]
    Shown,
    Unreadable,
    /// `BEHIND_IN_THE_DARK` passes and more after the fill.
    Late,
    /// Each row a second time.
    Twice,
    /// Under the exchange's numbers, which are not the orders'.
    OtherNumbers,
    /// The quantity of each row is the whole order's, with the fill beside it
    /// and without.
    WholeOrder,
    WholeOrderAlone,
    /// Each row says what the order has filled so far.
    SoFar,
}

/// What kind of trouble there is on top.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Calm,
    NoOrderBook,
    NoPositionBook,
    LostAnswers,
    Unrest,
    All,
    /// Orders that rest for long, and no order book.
    Resting,
    /// Any of it, with a price that stays beyond the stop, and often a
    /// position nobody knew before the first order.
    PriceStays,
}

/// What else goes wrong in a sequence.
#[derive(Debug, Default)]
struct Trouble {
    /// Passes for which the order book, and the position book, cannot be read.
    dark: std::ops::Range<u64>,
    unread: std::ops::Range<u64>,
    /// Answers are lost on their way.
    lost: bool,
    /// OpenAlgo is started again now and then, and the trader saves stops.
    unrest: bool,
    /// Orders rest at the broker, some of them for minutes.
    rest: bool,
    trades: Trades,
    /// The position book was too slow for the first order of the page.
    slow_at_first: bool,
    /// The pass from which on the price stays beyond the stop.
    beyond: Option<u64>,
}

impl Trouble {
    /// Everything at once, or orders that rest in the dark.
    fn price_stays(dice: &mut Dice) -> Self {
        let trouble = if dice.of(2) == 0 {
            Self::resting(dice)
        } else {
            Self::thrown(dice, Kind::All)
        };
        Self {
            slow_at_first: dice.of(2) == 0,
            beyond: Some(dice.of(16)),
            ..trouble
        }
    }

    /// The order book goes early and stays away for long.
    fn resting(dice: &mut Dice) -> Self {
        let from = dice.of(3);
        let gone = dice.of(10);
        let gone = gone..gone + dice.pick(&[0, 0, 0, 6]);
        Self {
            dark: from..from + 8 + dice.of(40),
            unread: gone,
            rest: true,
            trades: dice.pick(&[
                Trades::Shown,
                Trades::Shown,
                Trades::Unreadable,
                Trades::Late,
                Trades::Twice,
                Trades::OtherNumbers,
                Trades::WholeOrder,
                Trades::WholeOrder,
                Trades::WholeOrderAlone,
                Trades::SoFar,
            ]),
            ..Self::default()
        }
    }

    fn thrown(dice: &mut Dice, kind: Kind) -> Self {
        let has = |one| kind == one || kind == Kind::All;
        let mut spell = |long: u64, has: bool| {
            let from = dice.of(6);
            from..from + if has { dice.of(long) } else { 0 }
        };
        Self {
            dark: spell(40, has(Kind::NoOrderBook)),
            unread: spell(8, has(Kind::NoPositionBook)),
            lost: has(Kind::LostAnswers),
            unrest: has(Kind::Unrest),
            ..Self::default()
        }
    }
}

/// The broker, with one contract in it.
struct Broker {
    m: M,
    dice: Dice,
    /// What is really held, and the positions the book has still to show, each
    /// with the pass it is shown from.
    net: i64,
    shown: VecDeque<(u64, i64)>,
    /// What the book showed before what it shows now: a page that has not read
    /// it again since still does.
    before: i64,
    /// How many passes that book is behind.
    behind: u64,
    passes: u64,
    looks: u32,
    orders: Vec<Working>,
    /// Every lot that filled: in which pass, and its row in the trade book.
    traded: Vec<(u64, Value)>,
    /// Which exits are refused at once, by their number.
    refused: Vec<bool>,
    trouble: Trouble,
    /// Since when each order is in the order book, as the reconciler notes it.
    first_seen: FirstSeen,
    exits: usize,
    story: Vec<String>,
    wrong: Vec<String>,
    watch: Watch,
}

fn action(buys: bool) -> &'static str {
    if buys {
        "BUY"
    } else {
        "SELL"
    }
}

/// Whether the answer to a Close is that all of it was sent
/// (`service/closes.rs`).
fn is_whole(sent: &Sent) -> bool {
    let is_sent = sent.halt.is_none() && sent.accepted() == sent.parts.len();
    is_sent && sent.unshown == 0 && sent.in_doubt.is_none()
}

impl Broker {
    /// `held` with its stop 5 points away, set a while ago.
    async fn with(m: M, seed: u64, kind: Kind) -> Self {
        let mut dice = Dice::seeded(seed);
        let held = dice.pick(&[0, 0, 65, 65, 130, -65]);
        *m.gw.net.lock() = held;
        m.gw.placed.lock().clear();
        if held != 0 {
            let stop = SlUpsert {
                side: Some(action(held > 0).into()),
                initial_sl: Some(if held > 0 { 95.0 } else { 105.0 }),
                quantity: Some(held.abs()),
                ..leg("live")
            };
            m.store.upsert_sl(&stop).unwrap();
        }
        m.mon.sync().await;
        m.clock.advance(chrono::Duration::seconds(60));
        m.alerts.lock().clear();
        m.over.lock().clear();
        // The numbers begin anew in each sequence.
        let old_numbers = "DELETE FROM scalping_unconfirmed";
        m.db.conn().unwrap().execute(old_numbers, []).unwrap();
        let thrown: Vec<u64> = (0..8).map(|_| dice.of(6)).collect();
        let refused = thrown.iter().map(|d| *d == 0).collect();
        let mut behind = dice.pick(&[0, 1, 3, 8]);
        let trouble = match kind {
            Kind::Calm => Trouble::default(),
            Kind::Resting => Trouble::resting(&mut dice),
            Kind::PriceStays => Trouble::price_stays(&mut dice),
            kind => Trouble::thrown(&mut dice, kind),
        };
        if !trouble.dark.is_empty() {
            behind = behind.min(BEHIND_IN_THE_DARK);
        }
        let answers = thrown.iter().map(|d| match d {
            0 => Some("No margin"),
            1 if trouble.lost => Some(UNCERTAIN),
            _ => None,
        });
        *m.gw.script.lock() = answers.collect();
        *m.gw.unread.lock() = trouble.slow_at_first.then_some("Too slow");
        Self {
            m,
            dice,
            net: held,
            shown: VecDeque::new(),
            before: held,
            behind,
            passes: 0,
            looks: LOOKS,
            orders: Vec::new(),
            traded: Vec::new(),
            refused,
            exits: 0,
            story: vec![format!("held {held}, book {behind} behind, {trouble:?}")],
            trouble,
            first_seen: FirstSeen::default(),
            wrong: Vec::new(),
            watch: Watch::default(),
        }
    }

    /// The broker has taken an order; what becomes of it is thrown now.
    fn takes(&mut self, id: String, buys: bool, quantity: i64) {
        let fills = match self.dice.of(6) {
            0 => 0,
            1 => quantity / (2 * LOT) * LOT,
            _ => quantity,
        };
        let wait = if self.trouble.rest {
            self.dice.pick(&[0, 1, 3, 8, 15, 40])
        } else {
            self.dice.of(4)
        };
        self.story.push(format!(
            "{id} {} {quantity}, {fills} fill in {wait}",
            action(buys)
        ));
        self.orders.push(Working {
            id,
            buys,
            quantity,
            filled: 0,
            status: "open",
            wait,
            fills,
            at: self.m.clock.now(),
        });
    }

    /// The exits sent since: each at most what is held and what no order at
    /// the broker is already closing.
    fn take_exits(&mut self) {
        let placed = self.m.gw.placed.lock().clone();
        while self.exits < placed.len() {
            let (_, o) = &placed[self.exits];
            self.exits += 1;
            let id = format!("X{}", self.exits);
            if self.refused.get(self.exits - 1) == Some(&true) {
                self.story.push(format!("{id} {} refused", o.action));
                continue;
            }
            let buys = o.action == "BUY";
            let side = if buys { -1 } else { 1 };
            let closing = self.orders.iter().filter(|w| w.buys == buys);
            let closing: i64 = closing.map(Working::open).sum();
            let free = (self.net * side).max(0) - closing;
            let quantity = o.quantity;
            self.takes(id.clone(), buys, quantity);
            if quantity > free {
                self.wrong
                    .push(format!("{id} closes {quantity}, but only {free} is left"));
            }
        }
    }

    /// The trader presses Buy or Sell on the page.
    async fn page_order(&mut self, buys: bool, quantity: i64) {
        let leg = self.m.mon.exit_leg("live", OPT, "NFO", "MIS");
        let sl = Distance {
            value: 5.0,
            percent: false,
        };
        let order = NewOrder {
            action: action(buys).into(),
            quantity,
            levels: Some(Levels::new(Some(sl), None, Some(100.0))),
        };
        let what = format!("{} {quantity}", action(buys));
        match self.m.mon.begin_order(&leg, order).await {
            Err(not) => self.story.push(format!("{what} not sent: {}", not.why)),
            Ok(placing) if self.dice.of(8) == 0 => {
                self.story.push(format!("{what} refused"));
                placing.answered(Answer::Refused).await;
            }
            Ok(placing) => {
                let lost = self.trouble.lost && self.dice.of(4) == 0;
                if lost && self.dice.of(2) == 0 {
                    self.story.push(format!("{what} lost on its way"));
                    return placing.answered(Answer::Unconfirmed(None)).await;
                }
                let id = format!("E{}", self.orders.len() + 1);
                self.takes(id.clone(), buys, quantity);
                let answer = if lost {
                    self.story.push(format!("{id}: the answer is lost"));
                    Answer::Unconfirmed(None)
                } else {
                    Answer::Accepted(Some(&id))
                };
                placing.answered(answer).await;
            }
        }
        self.m.mon.sync().await;
    }

    /// The row of a page that shows a position where the book is at `net`: the
    /// one from before, when that was larger. Where nobody knows what was held
    /// before the orders, nobody knows either what that row says of them.
    fn row(&self, net: i64) -> i64 {
        let record = self.m.mon.exit_attempt("live", OPT, "NFO", "MIS");
        let is_known = record.is_none_or(|a| !a.net0_unknown);
        let is_larger = self.before * net.signum() > net.abs();
        if is_known && is_larger {
            self.before
        } else {
            net
        }
    }

    /// The trader presses Close on the row as the page shows it.
    async fn close(&mut self) {
        let net = *self.m.gw.net.lock();
        if net == 0 {
            return;
        }
        let row = self.row(net);
        let leg = self.m.mon.exit_leg("live", OPT, "NFO", "MIS");
        let ask = Ask {
            action: action(row < 0).into(),
            quantity: row.abs(),
        };
        let closed = self.m.mon.close(&leg, Some(&ask), None).await;
        let is_whole = closed.as_ref().is_ok_and(is_whole);
        let sent = closed.map_or(0, |s| s.quantity());
        let how = if is_whole { ", closed" } else { "" };
        self.story
            .push(format!("Close on {row}, book {net}: {sent}{how}"));
        self.take_exits();
        if is_whole {
            self.check_closed(row);
        }
    }

    /// The trader was told that a position of `row` is closed: once the orders
    /// at the broker have filled, no more of it is left than the row was short
    /// of what is held, or than an order without an answer added, which the
    /// trader knows of. That an order has ended with less counts from when
    /// OpenAlgo has seen it.
    fn check_closed(&mut self, row: i64) {
        let held = (self.net * row.signum()).max(0);
        let record = self.m.mon.exit_attempt("live", OPT, "NFO", "MIS");
        let unseen = |o: &Working| {
            let orders = record.iter().flat_map(|a| &a.children);
            let mut open = orders.filter(|c| c.state == ChildState::Working);
            open.any(|c| c.order_id.as_deref() == Some(&o.id))
        };
        let closing = self.orders.iter().filter(|o| o.buys == (row < 0));
        let closing = closing.filter(|o| o.status == "open" || unseen(o));
        let left = held - closing.map(|o| o.quantity - o.filled).sum::<i64>();
        let orders = record.iter().flat_map(|a| &a.children);
        let unanswered = orders.filter(|c| c.state == ChildState::Unconfirmed);
        let adds = unanswered.filter(|c| c.action == action(row > 0));
        let known_of = adds.map(|c| c.qty).sum::<i64>();
        if left > (held - row.abs()).max(known_of) {
            self.wrong
                .push(format!("said to be closed on {row}, and {left} stay open"));
        }
    }

    fn stop(&self) -> Option<SlState> {
        self.m.store.active_sl(None).unwrap().into_iter().next()
    }

    /// A price beyond the stop that is there, and back again.
    async fn hit(&mut self, secs: i64) {
        let Some(stop) = self.stop() else {
            return;
        };
        let beyond = if stop.side == "BUY" { 94.0 } else { 106.0 };
        self.story.push(format!("price {beyond}"));
        self.m.price_after(secs, beyond).await;
        self.take_exits();
        if !self.price_stays() {
            self.m.price_after(0, 100.0).await;
        }
    }

    fn price_stays(&self) -> bool {
        self.trouble.beyond.is_some_and(|from| from <= self.passes)
    }

    /// OpenAlgo is started again, or the trader saves a stop on the row as the
    /// position book shows it.
    async fn unrest(&mut self) {
        if self.dice.of(12) == 0 {
            self.story.push("a restart".into());
            self.m.mon.stop().await;
            self.m.mon.sync().await;
            self.watch.starts_again(&self.m);
        }
        let row = *self.m.gw.net.lock();
        if self.dice.of(12) == 0 && row != 0 {
            let stop = SlUpsert {
                side: Some(action(row > 0).into()),
                initial_sl: Some(if row > 0 { 96.0 } else { 104.0 }),
                quantity: Some(row.abs()),
                ..leg("live")
            };
            // As the route does.
            let refused = self.m.mon.stop_for_old_side(&stop);
            self.story
                .push(format!("a stop by hand on {row}, {refused:?}"));
            if refused.is_none() {
                self.m.store.upsert_sl(&stop).unwrap();
                self.m.mon.sync().await;
            }
        }
    }

    /// The orders move on, and the order reconciler reads the books, before
    /// or after the position book has moved on too.
    async fn pass(&mut self, secs: i64) {
        self.passes += 1;
        // The reconciler itself reads every five seconds.
        let secs = if self.is_dark() { secs.max(5) } else { secs };
        self.m.clock.advance(chrono::Duration::seconds(secs));
        self.fill();
        let gone = self.trouble.unread.contains(&self.passes);
        *self.m.gw.unread.lock() = gone.then_some("Too many requests");
        if self.trouble.unrest {
            self.unrest().await;
        }
        let ahead = self.dice.of(2) == 0;
        if ahead {
            self.catch_up().await;
        }
        self.reconcile().await;
        if !ahead {
            self.catch_up().await;
        }
        if self.price_stays() {
            self.hit(0).await;
        }
        self.story.push(self.state());
        self.look_at_the_stop();
    }

    /// Whether the stop of what is held protects it, or somebody was told.
    fn look_at_the_stop(&mut self) {
        let side = |s: SlState| if s.side == "BUY" { 1 } else { -1 };
        let stop = self.stop().map(side);
        let hit = stop == Some(self.net.signum()) && self.price_stays();
        let shown = *self.m.gw.net.lock();
        let is_read = !self.trouble.unread.contains(&self.passes);
        let shown = Some(shown).filter(|net| is_read && net * self.net > 0);
        let wrong = self.watch.looks(&self.m, (stop, hit), self.exits, shown);
        self.wrong.extend(wrong);
    }

    /// Where it stands after a pass: what is held, the stop and the record.
    fn state(&self) -> String {
        let order = |c: &ExitChild| {
            let id = c.order_id.as_deref().unwrap_or("?");
            format!("{id} {} {}/{} {:?}", c.action, c.filled, c.qty, c.state)
        };
        let record = self.m.mon.exit_attempt("live", OPT, "NFO", "MIS");
        let record = record.map(|a| {
            let before = (!a.net0_unknown).then_some(a.net0);
            let orders: Vec<_> = a.children.iter().map(order).collect();
            format!("{before:?} then {}", orders.join(", "))
        });
        let stop = self.stop().map(|s| (s.side, s.current_sl));
        format!(
            "pass {}: holds {}, stop {stop:?}, record {record:?}",
            self.passes, self.net
        )
    }

    /// What fills in this pass, lot by lot and in any order.
    fn fill(&mut self) {
        let mut lots = Vec::new();
        for o in self.orders.iter_mut().filter(|o| o.status == "open") {
            if o.wait > 0 {
                o.wait -= 1;
            } else if o.filled < o.fills {
                while o.filled < o.fills {
                    lots.push(o.signed(LOT));
                    let n = self.traded.len();
                    let row = json!({"orderid": o.id, "tradeid": format!("T{n}"),
                        "symbol": OPT, "exchange": "NFO", "product": "MIS",
                        "action": action(o.buys), "quantity": LOT, "fill": LOT});
                    self.traded.push((self.passes, row));
                    o.filled += LOT;
                }
                if o.filled == o.quantity {
                    o.status = "complete";
                }
            } else {
                o.status = if o.fills == 0 {
                    "rejected"
                } else {
                    "cancelled"
                };
            }
        }
        while !lots.is_empty() {
            let next = self.dice.of(lots.len() as u64);
            self.net += lots.remove(usize::try_from(next).unwrap());
            self.shown.push_back((self.passes + self.behind, self.net));
        }
    }

    /// The position book shows each position that is due, one after another,
    /// and at some of them something happens.
    async fn catch_up(&mut self) {
        while self
            .shown
            .front()
            .is_some_and(|(due, _)| *due <= self.passes)
        {
            let (_, net) = self.shown.pop_front().unwrap();
            self.before = std::mem::replace(&mut *self.m.gw.net.lock(), net);
            self.story.push(format!("the book shows {net}"));
            let what = self.dice.of(6);
            if self.looks == 0 || what > 3 {
                continue;
            }
            self.looks -= 1;
            match what {
                0 => self.hit(1).await,
                1 => self.close().await,
                2 => self.reconcile().await,
                // The page reads its list.
                _ => drop(self.m.mon.positions("live").await),
            }
        }
    }

    /// The trade book as it is in this pass.
    fn show_trades(&self) {
        let trades = self.trouble.trades;
        let behind = match trades {
            Trades::Late => 2 * BEHIND_IN_THE_DARK,
            _ => 0,
        };
        let due = self.traded.iter();
        let due = due.filter(|(at, _)| at + behind <= self.passes);
        let mut rows: Vec<Value> = due.map(|(_, row)| row.clone()).collect();
        let order = |row: &Value| self.orders.iter().find(|o| row["orderid"] == o.id);
        match trades {
            Trades::Twice => rows.extend(rows.clone()),
            Trades::OtherNumbers => {
                for row in &mut rows {
                    row["orderid"] = json!(format!("NSE-{}", row["orderid"]));
                }
            }
            Trades::WholeOrder | Trades::WholeOrderAlone => {
                for row in &mut rows {
                    row["quantity"] = json!(order(row).map(|o| o.quantity));
                    if trades == Trades::WholeOrderAlone {
                        row["fill"] = Value::Null;
                    }
                }
            }
            Trades::SoFar => {
                for row in &mut rows {
                    let filled = json!(order(row).map(|o| o.filled));
                    row["fill"] = Value::Null;
                    row["quantity"] = filled.clone();
                    row["filled_so_far"] = filled;
                }
            }
            _ => {}
        }
        *self.m.gw.trades.lock() = rows;
        *self.m.gw.trades_unread.lock() = trades == Trades::Unreadable;
    }

    fn is_dark(&self) -> bool {
        self.trouble.dark.contains(&self.passes)
    }

    async fn reconcile(&mut self) {
        if self.is_dark() {
            self.story.push("no order book".into());
            self.show_trades();
            self.m.mon.order_book_unread(RunMode::Live).await;
            self.m.mon.sync().await;
            return;
        }
        let row = |o: &Working| {
            let mut row = order_row(&o.id, action(o.buys), o.quantity, o.status);
            row["filled_quantity"] = json!(o.filled);
            let ist = o.at + chrono::Duration::minutes(330);
            row["timestamp"] = json!(ist.format("%Y-%m-%d %H:%M:%S").to_string());
            row
        };
        let rows = self.orders.iter().map(row).collect();
        let read = book(rows, self.m.clock.now()).noted_in(&mut self.first_seen, RunMode::Live);
        // What the other owner of scalping orders answers from the database.
        self.ended_orders().iter().for_each(|id| read.claim(id));
        self.m.mon.reconcile_book(RunMode::Live, &read).await;
        self.m.mon.sync().await;
    }

    /// The numbers kept of orders whose record is over.
    fn ended_orders(&self) -> Vec<String> {
        let conn = self.m.db.conn().unwrap();
        let kept = "SELECT orderid FROM scalping_unconfirmed WHERE orderid IS NOT NULL";
        let mut st = conn.prepare(kept).unwrap();
        let ids = st.query_map([], |r| r.get(0)).unwrap();
        ids.collect::<Result<_, _>>().unwrap()
    }

    /// The trader looks for the orders they are asked about. None of them is
    /// at the broker, and they say so.
    async fn mark_the_missing(&mut self) {
        for held in self.m.mon.held_orders() {
            if held.message.contains("did not find it") {
                self.story.push("marked as not placed".into());
                self.m.mon.confirm_not_placed(&held.id).await.unwrap();
            }
        }
    }

    /// Until every order has ended, the position book shows what is held, and
    /// it has had its time.
    async fn settle(&mut self) {
        self.trouble = Trouble::default();
        let open = |b: &Self| b.orders.iter().any(|o| o.status == "open");
        while open(self) || !self.shown.is_empty() {
            self.pass(PASS_SECS).await;
        }
        // Longer when an order is missing: it is asked about first.
        let mut quiet = 0;
        for _ in 0..PASSES_AT_MOST {
            self.pass(16).await;
            let missing = self.is_missing_one();
            self.mark_the_missing().await;
            quiet = if missing { 0 } else { quiet + 1 };
            if quiet == QUIET_PASSES {
                return;
            }
        }
        let held = self.m.mon.held_orders();
        self.wrong.push(format!("an order stays open: {held:?}"));
    }

    /// Some order of the leg has no definite answer.
    fn is_missing_one(&self) -> bool {
        let sent = self.m.mon.exit_attempt("live", OPT, "NFO", "MIS");
        let mut orders = sent.into_iter().flat_map(|a| a.children);
        orders.any(|c| c.state == ChildState::Unconfirmed)
    }

    /// The stop is on the side of what is held, and there is none on nothing.
    fn check_side(&mut self) {
        let held = self.net.signum();
        let stop = self.stop();
        let side = stop.map_or(0, |s| if s.side == "BUY" { 1 } else { -1 });
        if side != held {
            let told = self.m.alerts.lock().clone();
            self.wrong
                .push(format!("holds {}, stop on {side}, told {told:?}", self.net));
        }
    }

    /// Three orders, then the stop that is there at the end.
    async fn plays(&mut self) {
        for _ in 0..3 {
            match self.dice.of(8) {
                0..=2 => {
                    let quantity = self.dice.pick(&[65, 130]);
                    self.page_order(true, quantity).await;
                }
                3..=5 => {
                    let quantity = self.dice.pick(&[65, 130]);
                    self.page_order(false, quantity).await;
                }
                6 => self.hit(1).await,
                _ => self.close().await,
            }
            let passes = if self.trouble.rest { 16 } else { 4 };
            for _ in 0..self.dice.of(passes) {
                self.pass(PASS_SECS).await;
                if self.dice.of(4) == 0 {
                    self.hit(1).await;
                }
            }
        }
        if self.trouble.beyond.is_some() {
            for _ in 0..PASSES_BEYOND {
                self.pass(PASS_SECS).await;
            }
            self.m.price_after(0, 100.0).await;
        }
        self.settle().await;
        self.check_side();
        // Nothing is refused any more: the stop closes what is held.
        self.m.gw.script.lock().clear();
        self.refused.clear();
        for _ in 0..4 {
            if self.net == 0 && self.stop().is_none() {
                return;
            }
            self.hit(20).await;
            for o in self.orders.iter_mut().filter(|o| o.status == "open") {
                (o.wait, o.fills) = (0, o.quantity);
            }
            self.settle().await;
        }
        if self.net != 0 || self.stop().is_some() {
            let told = self.m.alerts.lock().clone();
            self.wrong.push(format!(
                "the stop left {} and {:?}, told {told:?}",
                self.net,
                self.stop().map(|s| s.side)
            ));
        }
    }
}

fn sequences() -> std::ops::RangeInclusive<u64> {
    let Ok(asked) = std::env::var("SCALPING_SEQUENCES") else {
        return SEQUENCES;
    };
    let (from, to) = asked.split_once('-').unwrap();
    from.parse().unwrap()..=to.parse().unwrap()
}

/// Every sequence, and what was wrong in the first that were.
async fn play_all(kind: Kind) {
    let mut wrong = Vec::new();
    let mut m = monitor();
    for seed in sequences() {
        let mut b = Broker::with(m, seed, kind).await;
        b.plays().await;
        let failed = !b.wrong.is_empty();
        if failed {
            wrong.push(format!("{seed}: {:#?} after {:#?}", b.wrong, b.story));
        }
        m = if failed || seed % IN_ONE_RUN == 0 {
            monitor()
        } else {
            b.m
        };
    }
    let first: Vec<_> = wrong.iter().take(5).collect();
    assert!(wrong.is_empty(), "{} wrong, {first:#?}", wrong.len());
}

#[tokio::test]
async fn three_orders_in_any_order_end_with_the_right_stop() {
    play_all(Kind::Calm).await;
}

#[tokio::test]
async fn three_orders_without_an_order_book_end_with_the_right_stop() {
    play_all(Kind::NoOrderBook).await;
}

#[tokio::test]
async fn three_orders_without_a_position_book_end_with_the_right_stop() {
    play_all(Kind::NoPositionBook).await;
}

#[tokio::test]
async fn three_orders_with_lost_answers_end_with_the_right_stop() {
    play_all(Kind::LostAnswers).await;
}

#[tokio::test]
async fn three_orders_with_restarts_and_stops_by_hand_end_with_the_right_stop() {
    play_all(Kind::Unrest).await;
}

#[tokio::test]
async fn three_orders_with_all_trouble_at_once_end_with_the_right_stop() {
    play_all(Kind::All).await;
}

/// The third finding of the security review of 28 December: a Sell and a Buy
/// that both rest leave the position where it is, and that is no proof that
/// both have filled.
#[tokio::test]
async fn orders_that_rest_without_an_order_book_are_not_sold_beside() {
    play_all(Kind::Resting).await;
}

/// The second finding of the second reading: the stop sent nothing beside an
/// order that may still fill, and neither the row nor a message said so.
#[tokio::test]
async fn a_stop_that_is_hit_sells_or_says_what_it_waits_for() {
    play_all(Kind::PriceStays).await;
}

/// Bought more and sold as much again: the book, still from before both,
/// shows just what they left. It shows the Buy alone a moment later, when the
/// stop is hit: 65 are held, not 130.
#[tokio::test]
async fn a_book_that_is_right_by_chance_ends_no_record() {
    let m = monitor();
    m.save_stop().await;
    m.page_order("E1", "BUY", 65).await;
    m.page_order("E2", "SELL", 65).await;
    let rows = [("E1", "BUY"), ("E2", "SELL")];
    let rows = rows.map(|(id, action)| order_row(id, action, 65, "complete"));
    m.order_book(rows.to_vec()).await;
    *m.gw.net.lock() = 130;
    m.price_after(2, 94.0).await;
    assert_eq!(m.sent(), [-65]);
}

/// TEMPORARY: what the time of these tests goes to, on this machine.
#[tokio::test]
async fn zz_figures() {
    use std::fmt::Write as _;
    use std::sync::atomic::Ordering::SeqCst;
    use std::time::Instant;
    let mut out = String::new();
    let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;
    let t = Instant::now();
    for _ in 0..200 {
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    writeln!(out, "a sleep of 2 ms: {:.2} ms", ms(t) / 200.0).unwrap();
    let t = Instant::now();
    for _ in 0..200 {
        tokio::task::spawn_blocking(|| ()).await.unwrap();
    }
    writeln!(out, "a blocking task: {:.3} ms", ms(t) / 200.0).unwrap();
    let t = Instant::now();
    let m = monitor();
    writeln!(out, "a monitor: {:.1} ms", ms(t)).unwrap();
    {
        let c = m.db.conn().unwrap();
        for level in ["FULL", "NORMAL", "OFF"] {
            c.execute_batch(&format!("PRAGMA synchronous={level}"))
                .unwrap();
            let t = Instant::now();
            for i in 0..200 {
                c.execute("UPDATE settings SET analyze_mode = ?1", [i % 2])
                    .unwrap();
            }
            writeln!(out, "a commit, {level}: {:.3} ms", ms(t) / 200.0).unwrap();
        }
    }
    let t = Instant::now();
    unsynced(&m);
    writeln!(out, "eight connections: {:.1} ms", ms(t)).unwrap();
    let t = Instant::now();
    for _ in 0..200 {
        m.mon.sync().await;
    }
    writeln!(out, "a sync: {:.3} ms", ms(t) / 200.0).unwrap();
    for kind in [Kind::Calm, Kind::PriceStays] {
        for (off, spin) in [(false, false), (true, false), (false, true), (true, true)] {
            super::exit_record::SPIN.store(spin, SeqCst);
            let mut m = monitor();
            if off {
                unsynced(&m);
            }
            let t = Instant::now();
            for seed in 401..=420 {
                let mut b = Broker::with(m, seed, kind).await;
                b.plays().await;
                assert!(b.wrong.is_empty());
                m = b.m;
            }
            writeln!(
                out,
                "{kind:?}, 20 plays, without the disk {off}, without the sleeps {spin}: {:.0} ms",
                ms(t)
            )
            .unwrap();
        }
    }
    super::exit_record::SPIN.store(false, SeqCst);
    for _ in 0..3 {
        let t = Instant::now();
        let p = super::closes::Page::open().await;
        writeln!(out, "the app: {:.0} ms", ms(t)).unwrap();
        p.is_long(65).await;
        let t = Instant::now();
        for _ in 0..20 {
            p.pass(5, &[]).await;
        }
        writeln!(out, "a pass of the app: {:.1} ms", ms(t) / 20.0).unwrap();
        let t = Instant::now();
        for _ in 0..20 {
            p.price_after(5, 94.0).await;
        }
        writeln!(out, "a price in the app: {:.1} ms", ms(t) / 20.0).unwrap();
        let t = Instant::now();
        p.h.shutdown().await;
        writeln!(out, "its end: {:.0} ms", ms(t)).unwrap();
    }
    panic!("FIGURES\n{out}");
}

fn unsynced(m: &M) {
    let all: Vec<_> = (0..8).map(|_| m.db.conn().unwrap()).collect();
    for c in &all {
        c.execute_batch("PRAGMA synchronous=OFF").unwrap();
    }
}
