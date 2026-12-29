//! Every sequence of up to three orders of the trader on one contract, played
//! through the functions that decide what is sent, what ends an order nobody
//! sees, and what the trader is told. The broker of the test knows what is
//! really held; its position book is up to 20 seconds behind. Five rules are
//! checked after every step:
//!
//! * **never more sent than held**: a stop or a Close sends at most what is
//!   held and not being sold already;
//! * **protected or told**: when a position is held and its stop has been hit
//!   for longer than the waits in docs/scalping.md, an exit was sent, or the
//!   row says which order the stop waits for and the trader was told;
//! * **the last word is true**: whatever the last message says of the position,
//!   long or short, and of what is sent for it, is what the position book shows
//!   and what the stop and a Close would send, not more and not less, for as long
//!   as an order it is about is open;
//! * **the row is true**: so is what the row says of an exit that has not got
//!   through;
//! * **what is named is set**: no message and no row speaks of the stop of a
//!   position that has a target alone, or of the target of one that has none, and
//!   the one that is said to be reached is the one the price has reached.
//!
//! What is played here is the monitor's state without its database, its tasks
//! and its reads: `Play` does in memory what `RiskMonitor` does around these
//! functions, and says which of its methods it stands for. The monitor itself,
//! with everything else that can go wrong, is played at random in
//! `tests/it/scalping/three_orders.rs`.

use super::blind::by_trades;
use super::closing::held;
use super::held_orders::unclear;
use super::placing::held_before;
use super::reconcile::{past_following, settled, Settled};
use super::record::LegExit;
use super::rest::Rest;
use super::telling::{waiting_part, Alert};
use super::writes::trail;
use super::*;
use crate::scalping::store::ExitLeg;
use crate::services::live_owner::LiveOwner;
use crate::services::order_reconciler::Corroboration;
use std::collections::{BTreeMap, HashSet};

mod left_by;
use left_by::{said, Said, Truth};

const OPT: &str = "NIFTY06OCT2622000CE";
/// Half past ten on a trading day.
const BEGIN: i64 = 1_798_434_000;
/// Every order of the trader, of two lots.
const ORDER: i64 = 130;
/// Seconds between two passes of the order reconciler.
const STEP: i64 = 10;
/// Seconds between two orders.
const GAP: i64 = 20;
/// How far the position book is behind the broker, at the most.
const BEHIND: i64 = 20;
/// How long a play goes on after its last order.
const TAIL: i64 = 130;
/// The longest a hit stop may send nothing without a word on the row: the half
/// minute the position book has to catch up with the last order, then the
/// longest pause between two tries, and the passes in between.
const SAID: i64 = 60;
/// The longest that the last word about a position, or its row, may be wrong:
/// the ten seconds it has to last before the trader is told, and the passes in
/// between.
const CORRECTED: i64 = 30;

/// What becomes of an order at the broker.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Fate {
    Fills,
    /// For as long as the play goes on.
    Rests,
    /// One lot fills, then the rest is cancelled.
    Half,
    /// Accepted, and rejected a moment later.
    Rejected,
    /// It fills, and its answer is lost on the way back.
    LostAnswer,
    /// It fills after two more orders. Like the next one, of an exit only.
    FillsLate,
    /// The broker says no at once.
    Refused,
}

const FATES: [Fate; 5] = [
    Fate::Fills,
    Fate::Rests,
    Fate::Half,
    Fate::Rejected,
    Fate::LostAnswer,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Event {
    Buy(Fate),
    Sell(Fate),
    Close(Fate),
    /// The price is beyond the stop, or the target, from here on.
    Beyond,
}

impl Event {
    /// The same press with the first of the fates; none when this is it.
    fn with_the_first_fate(self) -> Option<Self> {
        let first = match self {
            Self::Buy(_) => Self::Buy(FATES[0]),
            Self::Sell(_) => Self::Sell(FATES[0]),
            Self::Close(_) => Self::Close(FATES[0]),
            Self::Beyond => Self::Beyond,
        };
        (first != self).then_some(first)
    }
}

/// What the trader sets on every long.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sets {
    Nothing,
    /// A row, and neither a stop-loss nor a target on it.
    Neither,
    Stop,
    Target,
    Both,
}

/// Which books can be read.
#[derive(Debug, Clone, Copy)]
struct World {
    /// Seconds for which the order book cannot be read.
    dark_for: i64,
    trade_book: bool,
    /// The position book answers in time for the first order of the page:
    /// otherwise what was held before it is not known.
    known: bool,
    /// How many seconds it is behind the broker.
    behind: i64,
    /// What becomes of the first exit of the stop. The ones after it fill.
    first_exit: Fate,
    /// Beside every order without an answer the order book shows another one
    /// just like it, from the broker's app, which was rejected: nothing says
    /// which of the two it is, for as long as the play goes on.
    twin: bool,
    /// Seconds between two reads of the position book by the page.
    page_reads: i64,
    sets: Sets,
    /// The price beyond the stop at 95, or beyond the target at 105.
    beyond: f64,
    /// No prices come from the first of these seconds until the second.
    no_prices: (i64, i64),
}

/// How a rule was broken.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Wrong {
    Oversold,
    StopGone,
    RowSilent,
    NobodyTold,
    /// The last message says that more is sent for the position than would be.
    SaysTooMuch,
    SaysTooLittle,
    /// The row says something else than is sent for it.
    RowUntrue,
    /// The stop is named where a target is set or reached, or the other way
    /// round.
    NamesAnother,
}

/// What a message said of the position and of what is sent for it.
struct Word {
    /// When, in seconds.
    at: i64,
    says: Vec<Said>,
    /// The side the position book showed then (1 long, -1 short), or when it
    /// showed nothing the one the message is about, and whether an order that
    /// may take from it was open: the message is about that, else about one that
    /// adds to it.
    side: i64,
    beside_one_that_takes: bool,
}

/// An order at the broker.
struct AtBroker {
    buys: bool,
    quantity: i64,
    filled: i64,
    status: &'static str,
    fate: Fate,
    at: i64,
}

#[derive(Default)]
struct Broker {
    net: i64,
    orders: Vec<AtBroker>,
    /// Every position there was, and since when.
    was: Vec<(i64, i64)>,
    /// How many seconds its position book is behind.
    behind: i64,
}

impl Broker {
    /// The broker takes an order; its number is its place.
    fn takes(&mut self, secs: i64, buys: bool, quantity: i64, fate: Fate) -> usize {
        self.orders.push(AtBroker {
            buys,
            quantity,
            filled: 0,
            status: "open",
            fate,
            at: secs,
        });
        let i = self.orders.len() - 1;
        if matches!(fate, Fate::Fills | Fate::LostAnswer) {
            self.fills(secs, i, quantity);
        }
        i
    }

    /// An order like the last one, from the broker's app, that was rejected.
    fn rejects_a_twin(&mut self) {
        let Some(last) = self.orders.last() else {
            return;
        };
        let twin = AtBroker {
            filled: 0,
            status: "rejected",
            fate: Fate::Rejected,
            ..*last
        };
        self.orders.push(twin);
    }

    fn fills(&mut self, secs: i64, i: usize, quantity: i64) {
        let o = &mut self.orders[i];
        o.filled += quantity;
        if o.filled == o.quantity {
            o.status = "complete";
        }
        self.net += if o.buys { quantity } else { -quantity };
        self.was.push((secs, self.net));
    }

    fn moves_on(&mut self, secs: i64) {
        for i in 0..self.orders.len() {
            let o = &mut self.orders[i];
            let age = secs - o.at;
            if o.status != "open" || age == 0 {
                continue;
            }
            match o.fate {
                Fate::Half => {
                    o.status = "cancelled";
                    self.fills(secs, i, ORDER / 2);
                }
                Fate::Rejected => o.status = "rejected",
                Fate::FillsLate if age >= 2 * GAP => {
                    let quantity = o.quantity;
                    self.fills(secs, i, quantity);
                }
                _ => {}
            }
        }
    }

    /// The position as its book shows it.
    fn shows(&self, secs: i64) -> i64 {
        let known = self.was.iter().rfind(|(at, _)| *at <= secs - self.behind);
        known.map_or(0, |(_, net)| *net)
    }

    /// The position book shows what is held.
    fn caught_up(&self, secs: i64) -> bool {
        let last = self.was.last();
        last.is_some_and(|(at, _)| *at <= secs - self.behind)
    }

    /// What the sales that may still fill are for.
    fn selling(&self) -> i64 {
        let open = self.orders.iter().filter(|o| !o.buys && o.status == "open");
        open.map(|o| o.quantity - o.filled).sum()
    }

    fn trades(&self) -> Corroboration {
        let filled = self.orders.iter().enumerate().filter(|(_, o)| o.filled > 0);
        let row = |(i, o): (usize, &AtBroker)| {
            json!({"orderid": number(i), "tradeid": format!("T{i}"), "symbol": OPT,
                "exchange": "NFO", "action": action(o.buys), "quantity": o.quantity,
                "fill": o.filled})
        };
        let rows: Vec<Value> = filled.map(row).collect();
        Corroboration::from_books(&json!({ "data": rows }), &Value::Null)
    }
}

fn number(i: usize) -> String {
    format!("O{i}")
}

fn action(buys: bool) -> &'static str {
    if buys {
        "BUY"
    } else {
        "SELL"
    }
}

fn owner() -> LiveOwner {
    LiveOwner::new("zerodha", "AB1234")
}

/// What is set on a long, saved for the `n`th time: a target alone is kept with
/// a stop of zero, which no price reaches, and nothing at all is not saved.
fn stop(n: i64, sets: Sets) -> SlState {
    let has_stop = matches!(sets, Sets::Stop | Sets::Both);
    let price = if has_stop { 95.0 } else { 0.0 };
    let has_target = matches!(sets, Sets::Target | Sets::Both);
    SlState {
        symbol: OPT.into(),
        exchange: "NFO".into(),
        product: "MIS".into(),
        mode: MODE_LIVE.into(),
        side: "BUY".into(),
        entry_price: 100.0,
        quantity: ORDER,
        initial_sl: Some(price),
        trailing_enabled: false,
        trailing_step: None,
        highest_price: None,
        lowest_price: None,
        current_sl: Some(price),
        target: has_target.then_some(105.0),
        is_active: true,
        id: 1,
        version: n,
        exit_attempt: None,
        owner: owner(),
        saved_at: None,
    }
}

/// The stop `sl` has a stop-loss, and a target.
fn has(sl: &SlState) -> (bool, bool) {
    (sl.current_sl > Some(0.0), sl.target.is_some())
}

/// No price reaches anything on `sl`.
fn has_neither(sl: &SlState) -> bool {
    has(sl) == (false, false)
}

/// `text` speaks of the `level` of the position as one that is set.
fn names(text: &str, level: &str) -> bool {
    let before = ["the", "The", "this", "its", "Scalping"];
    before
        .iter()
        .any(|word| text.contains(&format!("{word} {level}")))
}

/// `text` says that the price has reached the `level`.
fn is_reached(text: &str, level: &str) -> bool {
    let words = [
        format!(": the {level} was reached"),
        format!(": the price is beyond the {level}"),
    ];
    words.iter().any(|words| text.contains(words))
}

/// The leg of the test in the monitor's state, and its broker.
struct Play {
    world: World,
    secs: i64,
    inner: Inner,
    leg: ExitLeg,
    key: String,
    broker: Broker,
    /// Whether the page has sent an order, how many exits the stop has, and
    /// how often a stop was saved.
    pressed: bool,
    exits: usize,
    stops: i64,
    /// Numbers of orders that were in the record.
    known_ids: Vec<usize>,
    /// When the position book was read last, and nothing was sent or ended
    /// since; the trades of the trade book, and how many fills are in them.
    read_at: Option<i64>,
    trades: (usize, Corroboration),
    /// The presses that sent nothing, by their place in the sequence.
    idle: Vec<usize>,
    /// Since when the price is beyond the stop, a long is held and a stop is
    /// there; when an exit was sent last, and when the row last said why none
    /// was; when the trader was told something.
    beyond: Option<i64>,
    held: Option<i64>,
    stop_there: Option<i64>,
    /// When there were no prices last.
    no_price: i64,
    sent: i64,
    row_said: i64,
    told: Vec<i64>,
    /// The last message that said something of what is sent; and since when
    /// that is not so, and what the row says is not.
    word: Option<Word>,
    untrue: Option<i64>,
    row_untrue: Option<i64>,
    wrong: Vec<(Wrong, i64)>,
    story: Option<Vec<String>>,
}

impl Play {
    /// `net` held with its stop, set a while ago.
    fn on(world: World, net: i64, tell: bool) -> Self {
        let leg = ExitLeg::of(&stop(0, world.sets));
        let mut p = Self {
            world,
            secs: 0,
            inner: Inner::default(),
            key: leg.key(),
            leg,
            broker: Broker {
                net,
                was: vec![(-600, net)],
                behind: world.behind,
                ..Broker::default()
            },
            pressed: false,
            exits: 0,
            stops: 0,
            known_ids: Vec::new(),
            read_at: None,
            trades: (0, Corroboration::from_books(&json!({}), &Value::Null)),
            idle: Vec::new(),
            beyond: None,
            held: None,
            stop_there: None,
            no_price: 0,
            sent: 0,
            row_said: 0,
            told: Vec::new(),
            word: None,
            untrue: None,
            row_untrue: None,
            wrong: Vec::new(),
            story: tell.then(Vec::new),
        };
        p.inner.subscribed.insert((OPT.into(), "NFO".into()));
        if net > 0 && world.sets != Sets::Nothing {
            p.saves_a_stop();
        }
        p
    }

    fn prices_come(&self) -> bool {
        let (from, until) = self.world.no_prices;
        self.secs < from || self.secs >= until
    }

    /// The feed, as the watcher sees it (`RiskMonitor::look`).
    fn looks_at_the_feed(&mut self) {
        let contract = (OPT.to_string(), "NFO".to_string());
        if self.prices_come() {
            self.inner.subscribed.insert(contract);
        } else {
            self.no_price = self.secs;
            self.inner.subscribed.remove(&contract);
        }
    }

    fn now(&self) -> DateTime<Utc> {
        DateTime::from_timestamp(BEGIN + self.secs, 0).unwrap()
    }

    fn note(&mut self, what: impl FnOnce() -> String) {
        let secs = self.secs;
        if let Some(story) = &mut self.story {
            story.push(format!("{secs} s: {}", what()));
        }
    }

    fn record(&self) -> Option<&ExitAttempt> {
        self.inner.attempts.get(&self.key).map(|e| &e.attempt)
    }

    fn stop(&self) -> Option<Gen> {
        self.inner.states.get(&self.key).map(|l| l.gen)
    }

    fn saves_a_stop(&mut self) {
        self.stops += 1;
        let sl = stop(self.stops, self.world.sets);
        let leg = Leg {
            gen: (sl.id, sl.version),
            saved: trail(&sl),
            since: self.now(),
            priced: None,
            sl,
        };
        self.inner.states.insert(self.key.clone(), leg);
    }

    /// `RiskMonitor::update_attempt`, without the row.
    fn change(&mut self, change: impl FnOnce(&mut Option<ExitAttempt>)) {
        self.read_at = None;
        let now = self.now();
        let before = self.record().cloned();
        let mut slot = before.clone();
        change(&mut slot);
        if let Some(mut attempt) = slot.filter(|a| !a.children.is_empty()) {
            if attempt.note_change(before.as_ref(), now) {
                self.inner.reads.traded(OPT, "NFO", now);
            }
            let leg = self.leg.clone();
            let exit = LegExit { leg, attempt };
            self.inner.attempts.insert(self.key.clone(), exit);
        } else {
            self.inner.attempts.remove(&self.key);
            self.inner.prune(now);
        }
    }

    /// `RiskMonitor::raise`.
    fn hears(&mut self, alerts: impl IntoIterator<Item = Alert>) {
        for alert in alerts {
            if !self.inner.notes(&alert) {
                continue;
            }
            self.told.push(self.secs);
            self.checks_the_names(&alert.text);
            let says = said(&alert.text);
            if !says.is_empty() {
                let side = match (self.broker.shows(self.secs).signum(), &alert.leaves) {
                    // The position book is behind: the side it was told for.
                    (0, Some((_, Rest::Open(open)))) if open.side != 0 => open.side,
                    (0, _) => 1,
                    (side, _) => side,
                };
                let takes = |a: &ExitAttempt| a.taking(side).next().is_some();
                self.word = Some(Word {
                    at: self.secs,
                    says,
                    side,
                    beside_one_that_takes: self.record().is_some_and(takes),
                });
            }
            self.note(|| format!("told: {}: {}", alert.reason, alert.text));
        }
    }

    /// The position book is read. A long it shows without a stop is given one
    /// by hand.
    fn reads(&mut self) -> LegPosition {
        let net = self.broker.shows(self.secs);
        if self.read_at != Some(self.secs) {
            let reading = self.inner.reads.begin(MODE_LIVE, owner(), self.now());
            let row = json!({"symbol": OPT, "exchange": "NFO", "product": "MIS", "quantity": net});
            self.inner.reads.end(reading, json!({ "data": [row] }));
            self.read_at = Some(self.secs);
        }
        if net > 0 && self.stop().is_none() && self.world.sets != Sets::Nothing {
            self.saves_a_stop();
            self.note(|| format!("a stop by hand, the book shows {net}"));
        }
        LegPosition::Net(net)
    }

    /// The order written last is at the broker, and is answered.
    fn arrives(&mut self, buys: bool, quantity: i64, fate: Fate) {
        let i = self.broker.takes(self.secs, buys, quantity, fate);
        if fate == Fate::LostAnswer {
            if self.world.twin {
                self.broker.rejects_a_twin();
            }
            return;
        }
        self.known_ids.push(i);
        self.change(|slot| {
            if let Some(c) = slot.as_mut().and_then(|a| a.children.last_mut()) {
                c.order_id = Some(number(i));
                c.state = ChildState::Working;
            }
        });
    }

    fn child(&self, buys: bool, quantity: i64, by: SentBy) -> ExitChild {
        ExitChild {
            order_id: None,
            client_tag: None,
            action: action(buys).into(),
            qty: quantity,
            filled: 0,
            state: ChildState::Unconfirmed,
            placed_at: self.now(),
            net_before: None,
            by,
            change_refused: false,
            closes: false,
            levels: None,
        }
    }

    /// Some order has no answer.
    fn lost(&self, counts: impl Fn(&ExitChild) -> bool) -> bool {
        let lost = |c: &ExitChild| c.state == ChildState::Unconfirmed && counts(c);
        self.record().is_some_and(|a| a.children.iter().any(lost))
    }

    /// The Buy or the Sell key (`RiskMonitor::begin_order`). Whether the
    /// order went out.
    fn presses(&mut self, buys: bool, fate: Fate) -> bool {
        if self.lost(|c| c.by != SentBy::Stop) {
            self.note(|| format!("{} refused, an answer is missing", action(buys)));
            return false;
        }
        let goes_on = self.record().is_some_and(ExitAttempt::counts);
        let stop = self.stop();
        let mut held = LegPosition::Unreadable;
        if !goes_on && (self.world.known || self.pressed) {
            self.reads();
            let seen = self.inner.reads.says(&self.leg, self.now());
            held = held_before(seen, stop.map(|gen| (gen, 1)), if buys { 1 } else { -1 });
        }
        self.pressed = true;
        let child = self.child(buys, ORDER, SentBy::Entry);
        self.change(|slot| {
            if !goes_on {
                *slot = Some(ExitAttempt::on(held, owner()));
            }
            if let Some(a) = slot {
                a.stop = stop.filter(|_| !buys).or(a.stop);
                a.children.push(child);
                a.pressed += 1;
            }
        });
        self.note(|| format!("{} {ORDER}, {fate:?}", action(buys)));
        self.arrives(buys, ORDER, fate);
        true
    }

    /// One exit order of a long (`RiskMonitor::send_exit`).
    fn sells(&mut self, by: SentBy, net: i64, (quantity, anew): (i64, bool), fate: Fate) {
        let free = self.broker.net.max(0) - self.broker.selling();
        if quantity > free {
            self.wrong.push((Wrong::Oversold, self.secs));
        }
        let stop = self.stop();
        let mut child = self.child(false, quantity, by);
        child.net_before = Some(net);
        self.change(|slot| {
            if anew || slot.is_none() {
                *slot = Some(ExitAttempt::new(net, owner()));
            }
            if let Some(a) = slot {
                a.stop = stop;
                a.children.push(child);
            }
        });
        self.sent = self.secs;
        self.note(|| format!("{by:?} sells {quantity}, {fate:?}: {free} may be sold"));
        if fate == Fate::Refused {
            return self.is_refused();
        }
        self.arrives(false, quantity, fate);
        if by == SentBy::Stop {
            self.inner.exit_sent(&self.key);
        }
    }

    /// The broker does not take the exit written last
    /// (`RiskMonitor::stop_outcome`).
    fn is_refused(&mut self) {
        self.change(|slot| {
            if let Some(a) = slot {
                a.children.pop();
            }
        });
        self.inner.exit_refused(&self.key);
        self.inner.note_problem(&self.key, "No margin");
        let what = "the broker refused its exit: No margin";
        let text = self.inner.not_closed(&self.key, SentBy::Stop, what, true);
        self.hears([Alert::new(&self.key, "refused no margin", text)]);
    }

    /// The Close of a long (`RiskMonitor::close`). Whether an order went out.
    fn closes(&mut self, fate: Fate) -> bool {
        let pos = self.reads();
        let (now, blind) = (self.now(), self.inner.is_blind(MODE_LIVE));
        let Ok(net) = held(&self.leg, self.record(), pos, (blind, now)) else {
            return false;
        };
        match due(self.record(), net, now) {
            Due::Send { quantity, anew } if net > 0 => {
                self.sells(SentBy::Close, net, (quantity, anew), fate);
                true
            }
            due => {
                self.note(|| format!("Close sends nothing: {due:?} at {net}"));
                false
            }
        }
    }

    /// A price beyond the stop, or the target (`RiskMonitor::process_tick`).
    fn price(&mut self) {
        let (now, comes) = (self.now(), self.prices_come());
        let leg = self.inner.states.get_mut(&self.key);
        let Some(leg) = leg.filter(|l| comes && !has_neither(&l.sl)) else {
            return;
        };
        leg.priced = Some((now, self.world.beyond));
        let (gen, sl) = (leg.gen, leg.sl.clone());
        if self.inner.tries_now(&self.key, &sl, now) {
            return self.decides(gen, &sl);
        }
        self.tells_reached(&sl);
        let rests = self.inner.exit_rests(&self.key, &sl, now);
        self.hears(rests);
    }

    /// `RiskMonitor::reached`, for the orders that are played here.
    fn tells_reached(&mut self, sl: &SlState) {
        let now = self.now();
        let alerts = [
            self.inner.close_unanswered(&self.key, sl, now),
            self.inner.page_order_unanswered(&self.key, now),
        ];
        self.hears(alerts.into_iter().flatten());
    }

    /// `RiskMonitor::decide_exit`.
    fn decides(&mut self, gen: Gen, sl: &SlState) {
        let (now, known) = (self.now(), self.record().cloned());
        let known = known.as_ref();
        let pos = self.reads();
        self.tells_reached(sl);
        let flat = flatness(pos, known);
        let own = known.is_some_and(|a| a.closed_for(gen));
        let zero = flat == Flatness::Flat && !own;
        if self.inner.zero_row(&self.key, Some(gen), zero, now) {
            return;
        }
        let net = match flat {
            Flatness::Open(n) => n,
            Flatness::Flat => 0,
            Flatness::Unknown => {
                if known.is_none_or(ExitAttempt::ended) {
                    self.hears([Alert::new(&self.key, "unknown_position", "")]);
                }
                return;
            }
        };
        if net < 0 {
            // The stop of a long says that it is for the other side.
            return;
        }
        let due = due(known, net, now);
        let waiting =
            known.and_then(|a| waiting_part((&self.key, sl), a, a.waiting(net, due), (pos, now)));
        self.hears(waiting);
        match due {
            Due::Send { quantity, anew } => {
                let fate = if self.exits == 0 {
                    self.world.first_exit
                } else {
                    Fate::Fills
                };
                self.exits += 1;
                self.sells(SentBy::Stop, net, (quantity, anew), fate);
            }
            Due::Covered => {
                let rests = self.inner.exit_rests(&self.key, sl, now);
                self.hears(rests);
            }
            Due::Flat => self.clears(gen),
        }
    }

    /// `RiskMonitor::clear`.
    fn clears(&mut self, gen: Gen) {
        let now = self.now();
        let Some(keep_orders) = self.inner.lets_go(&self.key, gen, now) else {
            return;
        };
        if self.broker.net > 0 {
            self.wrong.push((Wrong::StopGone, self.secs));
        }
        let held = self.broker.net;
        self.note(|| format!("the stop goes, {held} held, its orders stay: {keep_orders}"));
        self.inner.states.remove(&self.key);
        if !keep_orders {
            self.inner.attempts.remove(&self.key);
        }
        self.inner.prune(now);
    }

    /// A pass of the order reconciler.
    fn pass(&mut self) {
        self.tells_unanswered();
        if self.secs < self.world.dark_for {
            self.in_the_dark();
        } else {
            self.reads_orders();
        }
        self.tells_unanswered();
    }

    /// `RiskMonitor::tell_unanswered`.
    fn tells_unanswered(&mut self) {
        let late = self.inner.unanswered(self.now());
        self.hears(late);
        let changed = self.inner.rest_changed(self.now());
        self.hears(changed);
    }

    /// `RiskMonitor::reconcile_book`.
    fn reads_orders(&mut self) {
        self.inner.blind.remove(MODE_LIVE);
        let Some(mut a) = self.record().cloned() else {
            return;
        };
        for i in 0..a.children.len() {
            let c = &a.children[i];
            if c.terminal() {
                continue;
            }
            let place = match c.order_id.as_deref().and_then(|id| id.strip_prefix('O')) {
                Some(place) => place.parse().ok(),
                None => self.finds(&a, i),
            };
            let Some(place) = place else {
                continue;
            };
            let o = &self.broker.orders[place];
            let row = BookOrder {
                status: o.status.into(),
                filled_quantity: o.filled,
                ..BookOrder::default()
            };
            let c = &mut a.children[i];
            c.order_id = Some(number(place));
            fold_child(c, &row);
        }
        self.change(|slot| *slot = Some(a));
        if self.record().is_some_and(ExitAttempt::ended) {
            let pos = self.reads();
            self.settles(pos);
        }
    }

    /// The order at the broker that the unanswered one at `i` is, when the
    /// order book tells (`BookSnapshot::find`, `either_one`).
    fn finds(&mut self, a: &ExitAttempt, i: usize) -> Option<usize> {
        let one = &a.children[i];
        let alike = |c: &&ExitChild| {
            let same = (&c.action, c.qty) == (&one.action, one.qty);
            same && c.order_id.is_none() && c.state == ChildState::Unconfirmed
        };
        let since = (one.placed_at - self.now()).num_seconds() + self.secs;
        let orders = self.broker.orders.iter().enumerate();
        let mut rows = orders.filter(|(n, o)| {
            let same = action(o.buys) == one.action && o.quantity == one.qty;
            same && o.at >= since && !self.known_ids.contains(n)
        });
        let (first, more) = (rows.next()?.0, rows.count());
        if more > 0 && more + 1 != a.children.iter().filter(alike).count() {
            let what = unclear(&self.key, &self.leg, one, more + 1);
            let order = child_key(&self.key, &a.id, i);
            let of = (self.key.as_str(), format!("held {order}"));
            let alert = self.inner.held(of, one, &what, self.now());
            self.hears([alert]);
            return None;
        }
        self.known_ids.push(first);
        Some(first)
    }

    /// `RiskMonitor::order_book_unread`.
    fn in_the_dark(&mut self) {
        let now = self.now();
        self.inner.goes_blind(MODE_LIVE, now);
        let Some(a) = self.record().cloned() else {
            return;
        };
        let pos = self.reads();
        let net = match pos {
            LegPosition::Net(net) => Some(net),
            _ => None,
        };
        let both = [1, -1].iter().all(|side| a.taking(*side).next().is_some());
        let mut ended = if both && self.world.trade_book {
            let fills = self.broker.was.len();
            if self.trades.0 != fills {
                self.trades = (fills, self.broker.trades());
            }
            by_trades(&self.leg, &a, &self.trades.1)
        } else {
            Vec::new()
        };
        let by_the_book = self.inner.by_the_book((&self.key, &self.leg), &a, net, now);
        if ended.is_empty() {
            ended = by_the_book;
        }
        if !ended.is_empty() {
            self.note(|| format!("settled without an order book: {ended:?}"));
            self.change(|slot| {
                for (i, state) in ended {
                    let c = slot.as_mut().and_then(|a| a.children.get_mut(i));
                    if let Some(c) = c {
                        if state == ChildState::Filled {
                            c.filled = c.qty;
                        }
                        c.state = state;
                    }
                }
            });
        }
        self.settles(pos);
        let rests = self.inner.blind_rests(&self.key, now);
        self.hears(rests);
    }

    /// `RiskMonitor::settle`.
    fn settles(&mut self, pos: LegPosition) {
        let now = self.now();
        let Some(a) = self.record().filter(|a| a.ended()).cloned() else {
            return;
        };
        let stop = self.stop();
        let verdict = settled(&a, stop, Some(pos), past_following(&a, now));
        if let Some(gen) = stop {
            let zero = verdict == Settled::Zero(gen);
            if self.inner.zero_row(&self.key, stop, zero, now) {
                if a.expected() == Some(0) && !a.both_ways() {
                    self.change(|slot| slot.iter_mut().for_each(|a| a.agreed = true));
                }
                return;
            }
        }
        match verdict {
            Settled::Wait => {}
            Settled::Over => self.change(|slot| *slot = None),
            Settled::Closed(gen) | Settled::Zero(gen) => self.clears(gen),
        }
    }

    /// What the row of the stop says about an exit that is not sent.
    fn row_says(&self) -> Option<String> {
        self.inner.waits_for(&self.key, self.now())
    }

    /// What `says` gets wrong of the position in the position book, and of what
    /// the stop and a Close would send for it now.
    fn untrue(&self, says: &[Said]) -> Option<Wrong> {
        let (a, now, shown) = (self.record(), self.now(), self.broker.shows(self.secs));
        let side = shown.signum();
        // For half a minute after the last order has ended, what the position
        // book shows beyond the record waits (docs/scalping.md).
        let is_settled = |a: &ExitAttempt| a.taking(side).next().is_some() || a.had_time(now);
        if !a.is_none_or(is_settled) {
            return None;
        }
        let sends = match due(a, shown, now) {
            Due::Send { quantity, .. } => quantity,
            _ => 0,
        };
        // Every stop here is one of a long.
        let acts = side > 0 && self.prices_come();
        let sent = if acts { sends } else { 0 };
        let (stop, target) = self.has();
        let truth = Truth {
            side,
            held: self.broker.net.abs().min(shown.abs()),
            stop: stop.then_some(sent),
            target: target.then_some(sent),
            close: sends,
        };
        let mut wrong = says.iter().filter_map(|said| said.says_too_much(truth));
        wrong.next().map(|too_much| {
            if too_much {
                Wrong::SaysTooMuch
            } else {
                Wrong::SaysTooLittle
            }
        })
    }

    /// The position has a stop-loss, and a target.
    fn has(&self) -> (bool, bool) {
        let there = self.inner.states.get(&self.key);
        there.map_or((false, false), |l| has(&l.sl))
    }

    /// The fifth rule, of a message or a row that says `text`.
    fn checks_the_names(&mut self, text: &str) {
        let (stop, target) = self.has();
        let goes_up = self.world.beyond > 100.0;
        let is_wrong = (names(text, "stop") && !stop)
            || (names(text, "target") && !target)
            || is_reached(text, if goes_up { "stop" } else { "target" });
        if is_wrong {
            self.wrong.push((Wrong::NamesAnother, self.secs));
        }
    }

    /// An order that `word` is about is open still.
    fn stands(&self, word: &Word) -> bool {
        let began = self.now() - chrono::Duration::seconds(self.secs);
        let by_then = |c: &ExitChild| c.placed_at <= began + chrono::Duration::seconds(word.at);
        let is_one = |c: &ExitChild| !word.beside_one_that_takes || c.signed(word.side) < 0;
        let mut orders = self.record().into_iter().flat_map(|a| &a.children);
        orders.any(|c| !c.terminal() && by_then(c) && is_one(c))
    }

    /// The third and the fourth rule: what is held, and what the stop and a
    /// Close would send now, against the last message about it and against the
    /// row of the stop. Both are over with the position.
    fn checks_the_words(&mut self) {
        let is_open = self.broker.net * self.broker.shows(self.secs) > 0;
        let word = self.word.as_ref().filter(|w| is_open && self.stands(w));
        let untrue = word.and_then(|w| self.untrue(&w.says));
        self.untrue = untrue.map(|_| self.untrue.unwrap_or(self.secs));
        let row = self.inner.unfinished(&self.key, self.now());
        let row = row.filter(|_| is_open).map(|row| row.message);
        row.iter().for_each(|row| self.checks_the_names(row));
        let row = row.and_then(|row| self.untrue(&said(&row)));
        self.row_untrue = row.map(|_| self.row_untrue.unwrap_or(self.secs));
        let lasts = |since: Option<i64>| since.is_some_and(|at| self.secs - at >= CORRECTED);
        let word = untrue.filter(|_| lasts(self.untrue));
        let row = lasts(self.row_untrue).then_some(Wrong::RowUntrue);
        let wrong: Vec<Wrong> = word.into_iter().chain(row).collect();
        let at = self.secs;
        self.wrong
            .extend(wrong.into_iter().map(|wrong| (wrong, at)));
    }

    /// The second rule and the ones after it.
    fn check(&mut self) {
        self.checks_the_words();
        let secs = self.secs;
        let since = |was: Option<i64>, is: bool| is.then(|| was.unwrap_or(secs));
        self.held = since(self.held, self.broker.net > 0);
        self.stop_there = since(self.stop_there, self.has() != (false, false));
        if self.row_says().is_some() {
            self.row_said = secs;
        }
        let (Some(beyond), Some(held), Some(stop)) = (self.beyond, self.held, self.stop_there)
        else {
            return;
        };
        let ago = |at: DateTime<Utc>| secs - (self.now() - at).num_seconds();
        let a = self.record();
        let ended = a.and_then(|a| a.settled_at).map_or(0, ago);
        let quiet = beyond.max(held).max(stop).max(self.no_price);
        let quiet = quiet.max(self.sent).max(ended);
        let oldest = a.and_then(|a| a.taking(1).map(|c| ago(c.placed_at)).min());
        let from = held.min(beyond).min(oldest.unwrap_or(held));
        let nobody_told = secs - quiet >= SAID && !self.told.iter().any(|at| *at >= from);
        if secs - quiet.max(self.row_said) >= SAID {
            self.wrong.push((Wrong::RowSilent, secs));
        }
        if nobody_told {
            self.wrong.push((Wrong::NobodyTold, secs));
        }
    }

    /// Whether anything came of the event.
    fn happens(&mut self, event: Event) -> bool {
        match event {
            Event::Buy(fate) => self.presses(true, fate),
            Event::Sell(fate) => self.presses(false, fate),
            Event::Close(fate) => self.closes(fate),
            Event::Beyond => {
                let beyond = self.world.beyond;
                self.note(|| format!("the price is {beyond}"));
                self.beyond = Some(self.secs);
                true
            }
        }
    }

    /// Nothing is held, on its way or remembered, and the position book has
    /// caught up: nothing can happen any more without another order.
    fn is_over(&self) -> bool {
        let b = &self.broker;
        let no_order = b.orders.iter().all(|o| o.status != "open");
        let is_flat = b.net == 0 && b.caught_up(self.secs) && no_order;
        is_flat && self.record().is_none() && self.stop().is_none()
    }

    /// The events, one every `GAP` seconds, and what comes of them.
    fn plays(&mut self, events: &[Event]) {
        let mut next = events.iter().enumerate();
        let last = GAP * i64::try_from(events.len()).unwrap();
        for step in 0..=(last + TAIL) / STEP {
            self.secs = step * STEP;
            self.looks_at_the_feed();
            self.broker.moves_on(self.secs);
            if self.secs % GAP == 0 {
                if let Some((i, event)) = next.next() {
                    if !self.happens(*event) {
                        self.idle.push(i);
                    }
                }
            }
            if self.secs % self.world.page_reads == 0 {
                // The page reads its list.
                self.reads();
            }
            for before_the_pass in [true, false] {
                if self.beyond.is_some() {
                    self.price();
                }
                if before_the_pass {
                    self.pass();
                }
            }
            self.check();
            let a = self.record().map(|a| (a.expected(), a.children.len()));
            let (held, stop) = (self.broker.net, self.stop().is_some());
            self.note(|| format!("held {held}, stop {stop}, record {a:?}"));
            if self.secs >= last && self.is_over() {
                break;
            }
        }
    }
}

/// Every sequence of `n` orders, with the price beyond the stop, or the target,
/// from after the first of them, or from after the last.
fn sequences(n: usize) -> Vec<Vec<Event>> {
    let kinds = [Event::Buy, Event::Sell, Event::Close];
    let orders: Vec<Event> = kinds
        .iter()
        .flat_map(|kind| FATES.iter().map(move |fate| kind(*fate)))
        .collect();
    let mut each: Vec<Vec<Event>> = vec![Vec::new()];
    for _ in 0..n {
        let longer = |s: &Vec<Event>| {
            let s = s.clone();
            orders.iter().map(move |o| [s.clone(), vec![*o]].concat())
        };
        each = each.iter().flat_map(longer).collect();
    }
    let mut all = Vec::new();
    for orders in each {
        let mut beyond = vec![1, n];
        beyond.dedup();
        for at in beyond {
            let mut events = orders.clone();
            events.insert(at, Event::Beyond);
            all.push(events);
        }
    }
    all
}

/// Presses that sent nothing, each with what came before it and what was held:
/// what would have become of the order says nothing there.
type Idle = HashSet<(i64, Vec<Event>)>;

/// The sequence differs from one played before only in the fate of an order
/// that was never sent.
fn was_played(idle: &Idle, net: i64, events: &[Event]) -> bool {
    events.iter().enumerate().any(|(i, event)| {
        event.with_the_first_fate().is_some_and(|first| {
            let played = [&events[..i], &[first]].concat();
            idle.contains(&(net, played))
        })
    })
}

/// Plays every sequence of up to three orders, on nothing held and on one
/// order held, those of up to two on two orders held as well, and names the
/// shortest that broke each rule.
fn no_rule_is_broken(world: World) {
    let mut broken: BTreeMap<Wrong, (usize, i64, Vec<Event>)> = BTreeMap::new();
    let mut idle = Idle::new();
    let mut plays = 0;
    for events in (1..=3).flat_map(sequences) {
        for net in [0, ORDER, 2 * ORDER] {
            let sells_nothing = net == 0 && !matches!(events[0], Event::Buy(_));
            // Three orders and the price.
            let is_long = net == 2 * ORDER && events.len() > 3;
            if sells_nothing || is_long || was_played(&idle, net, &events) {
                continue;
            }
            plays += 1;
            let mut p = Play::on(world, net, false);
            p.plays(&events);
            idle.extend(p.idle.iter().map(|i| (net, events[..=*i].to_vec())));
            p.wrong.sort_unstable();
            p.wrong.dedup_by_key(|(wrong, _)| *wrong);
            for (wrong, _) in p.wrong {
                let first = || (0, net, events.clone());
                broken.entry(wrong).or_insert_with(first).0 += 1;
            }
        }
    }
    // About 5,000 of 16,835 are left without those played already.
    assert!(plays > 4_000, "{world:?}: only {plays} were played");
    let told = broken.iter().map(|(wrong, (n, net, events))| {
        let mut p = Play::on(world, *net, true);
        p.plays(events);
        let story = p.story.unwrap_or_default().join("\n    ");
        format!("{wrong:?} in {n} of {plays}, first: {net} held, then {events:?}\n    {story}")
    });
    let told: Vec<String> = told.collect();
    assert!(told.is_empty(), "{world:?}\n{}", told.join("\n"));
}

/// The rules notice what they are for: an exit sent beside a Sell that rests,
/// a stop that was hit and got no price since, and a message or a row that says
/// more, or less, of a position than is sent for it.
#[test]
fn each_rule_notices_what_it_is_for() {
    let on = || Play::on(world(0, true, true), ORDER, false);
    let mut p = on();
    p.presses(false, Fate::Rests);
    p.sells(SentBy::Stop, ORDER, (ORDER, false), Fate::Fills);
    assert_eq!(p.wrong, [(Wrong::Oversold, 0)]);
    let mut p = on();
    p.beyond = Some(0);
    for secs in [0, SAID - STEP, SAID] {
        p.secs = secs;
        p.check();
    }
    let silent = [(Wrong::RowSilent, SAID), (Wrong::NobodyTold, SAID)];
    assert_eq!(p.wrong, silent);
    // What is said of 130 or of 260 held, beside a Sell of 130 that rests.
    let (much, little) = (Wrong::SaysTooMuch, Wrong::SaysTooLittle);
    for (says, want) in [
        ("The stop still protects the other 130.", much),
        ("The stop still protects the position.", much),
        (
            "It is tried again while the price is beyond the stop.",
            much,
        ),
        ("Nothing more is sent for this position.", little),
        ("The stop still protects the other 65.", little),
        (
            "A stop on this contract sends nothing until it is settled.",
            little,
        ),
    ] {
        let sold = if want == much { ORDER } else { 0 };
        let mut p = Play::on(world(0, true, true), 2 * ORDER - sold, false);
        p.presses(false, Fate::Rests);
        p.hears([Alert::new(&p.key.clone(), "said", says)]);
        for secs in [0, CORRECTED - STEP, CORRECTED] {
            p.secs = secs;
            p.check();
        }
        assert_eq!(p.wrong, [(want, CORRECTED)], "{says}");
        assert_eq!(p.untrue(&said(says)), Some(want), "on the row: {says}");
    }
    // What is said once two sales of 130 have made 130 short of 130 long, with
    // the stop of the long still there, or while no prices come for it.
    let turned = || {
        let mut p = on();
        p.presses(false, Fate::Fills);
        p.presses(false, Fate::LostAnswer);
        p
    };
    let without_prices = || {
        let no_prices = (0, ALWAYS);
        let mut p = Play::on(
            World {
                no_prices,
                ..world(0, true, true)
            },
            2 * ORDER,
            false,
        );
        p.looks_at_the_feed();
        p.presses(false, Fate::Rests);
        p
    };
    for (is_turned, says, want) in [
        (
            true,
            "The position book shows no open position now.",
            little,
        ),
        (true, "The position book shows 130 long.", much),
        (
            true,
            "OpenAlgo does not know what you hold in this contract.",
            little,
        ),
        (true, "Nothing more is sent for this position.", little),
        (true, "The stop still protects the position.", much),
        (false, "The stop still protects the other 130.", much),
        (false, "The stop still protects the position.", much),
        (false, "Nothing more is sent for this position.", little),
    ] {
        let mut p = if is_turned {
            turned()
        } else {
            without_prices()
        };
        p.hears([Alert::new(&p.key.clone(), "said", says)]);
        for secs in [BEHIND, BEHIND + CORRECTED - STEP, BEHIND + CORRECTED] {
            p.secs = secs;
            p.reads();
            p.check();
        }
        assert_eq!(p.wrong, [(want, BEHIND + CORRECTED)], "{says}");
    }
    let is_so = |p: &Play, says| assert_eq!(p.untrue(&said(says)), None, "{says}");
    let mut p = turned();
    p.secs = BEHIND;
    is_so(
        &p,
        "The position book shows 130 short. No stop here protects it.",
    );
    is_so(&p, "A Close still closes all that is open.");
    let p = without_prices();
    is_so(
        &p,
        "so the stop sends nothing until they do. A Close still sends the other 130.",
    );
}

/// They notice a stop that is promised, or named, where only a target is set or
/// nothing at all, the other way round, and the wrong one of the two when one is
/// reached.
#[test]
fn each_rule_notices_a_stop_that_is_not_set() {
    const STOP: &str = "The stop still protects the position.";
    const TARGET: &str = "Only a target is set for this position, no stop-loss. The target still closes the position when it is reached.";
    let on = |sets, beyond| {
        let world = World {
            sets,
            beyond,
            ..world(0, true, true)
        };
        Play::on(world, ORDER, false)
    };
    let hears = |p: &mut Play, says: &str| {
        p.hears([Alert::new(&p.key.clone(), "said", says)]);
        p.wrong.clone()
    };
    let wrong = [(Wrong::NamesAnother, 0)];
    for (sets, says, is_wrong) in [
        (Sets::Stop, STOP, false),
        (Sets::Both, STOP, false),
        (Sets::Target, STOP, true),
        (Sets::Nothing, STOP, true),
        (Sets::Neither, STOP, true),
        (Sets::Target, TARGET, false),
        (Sets::Stop, TARGET, true),
        (Sets::Nothing, TARGET, true),
        (Sets::Neither, TARGET, true),
    ] {
        let mut p = on(sets, 94.0);
        let named = hears(&mut p, says);
        let promised = p.untrue(&said(says));
        let (much, name) = (Some(Wrong::SaysTooMuch), wrong.as_slice());
        let want = if is_wrong {
            (much, name)
        } else {
            (None, &[][..])
        };
        assert_eq!((promised, named.as_slice()), want, "{sets:?}: {says}");
    }
    for (beyond, reached, is_wrong) in [
        (94.0, "stop", false),
        (106.0, "stop", true),
        (94.0, "target", true),
        (106.0, "target", false),
    ] {
        for says in [
            format!("X: the {reached} was reached, but the broker"),
            format!("X: the price is beyond the {reached} and its exit"),
        ] {
            let named = hears(&mut on(Sets::Both, beyond), &says);
            assert_eq!(!named.is_empty(), is_wrong, "at {beyond}: {says}");
        }
    }
}

const ALWAYS: i64 = i64::MAX;

fn world(dark_for: i64, trade_book: bool, known: bool) -> World {
    World {
        dark_for,
        trade_book,
        known,
        behind: BEHIND,
        first_exit: Fate::FillsLate,
        twin: false,
        page_reads: GAP,
        sets: Sets::Stop,
        beyond: 94.0,
        no_prices: (ALWAYS, ALWAYS),
    }
}

#[test]
fn every_sequence_with_an_order_book() {
    no_rule_is_broken(world(0, true, true));
}

#[test]
fn every_sequence_on_a_position_not_known() {
    no_rule_is_broken(world(0, true, false));
}

#[test]
fn every_sequence_without_an_order_book() {
    no_rule_is_broken(world(ALWAYS, true, true));
}

#[test]
fn every_sequence_without_an_order_book_or_a_trade_book() {
    no_rule_is_broken(world(ALWAYS, false, true));
}

#[test]
fn every_sequence_on_a_position_not_known_without_an_order_book() {
    no_rule_is_broken(world(ALWAYS, true, false));
}

#[test]
fn every_sequence_on_a_position_not_known_without_either_book() {
    no_rule_is_broken(world(ALWAYS, false, false));
}

#[test]
fn every_sequence_while_the_order_book_is_gone_for_a_minute() {
    no_rule_is_broken(world(60, false, false));
}

/// The position book is up to date, and nothing else is.
#[test]
fn every_sequence_beside_a_position_book_that_is_not_behind() {
    no_rule_is_broken(World {
        behind: 0,
        ..world(ALWAYS, true, true)
    });
}

#[test]
fn every_sequence_with_a_first_exit_that_rests() {
    no_rule_is_broken(World {
        behind: BEHIND / 2,
        first_exit: Fate::Rests,
        ..world(ALWAYS, false, true)
    });
}

#[test]
fn every_sequence_with_a_first_exit_that_is_refused() {
    no_rule_is_broken(World {
        behind: BEHIND / 2,
        first_exit: Fate::Refused,
        ..world(60, false, false)
    });
}

#[test]
fn every_sequence_with_a_first_exit_without_an_answer() {
    no_rule_is_broken(World {
        first_exit: Fate::LostAnswer,
        ..world(ALWAYS, true, true)
    });
}

/// The order book shows two orders that every order without an answer could be:
/// one that adds to the position, one that takes a part of it and one that takes
/// all of it. It is not settled in the play, so the page reads its list more
/// often, as nothing else reads the position book.
#[test]
fn every_sequence_with_two_orders_that_one_without_an_answer_could_be() {
    no_rule_is_broken(World {
        twin: true,
        page_reads: STEP,
        ..world(0, true, true)
    });
}

/// No price reaches the stop for a minute, while the trader's orders are under
/// way.
#[test]
fn every_sequence_while_no_prices_come_for_a_minute() {
    for (twin, dark_for) in [(false, ALWAYS), (true, 0)] {
        no_rule_is_broken(World {
            twin,
            page_reads: STEP,
            no_prices: (30, 90),
            ..world(dark_for, true, true)
        });
    }
}

/// The trader has no stop: what is said is what a Close sends.
#[test]
fn every_sequence_without_a_stop() {
    for (twin, dark_for, known) in [(false, ALWAYS, false), (true, 0, true), (false, 60, true)] {
        no_rule_is_broken(World {
            twin,
            page_reads: STEP,
            sets: Sets::Nothing,
            ..world(dark_for, true, known)
        });
    }
}

/// A row on which neither a stop-loss nor a target is set, as an earlier version
/// could leave one: it is a position without a stop.
#[test]
fn every_sequence_with_neither_level_on_the_row() {
    for (twin, dark_for, no_prices) in [
        (false, ALWAYS, (ALWAYS, ALWAYS)),
        (true, 0, (ALWAYS, ALWAYS)),
        (false, 60, (30, 90)),
    ] {
        no_rule_is_broken(World {
            twin,
            page_reads: STEP,
            sets: Sets::Neither,
            no_prices,
            ..world(dark_for, true, true)
        });
    }
}

/// A target alone: it closes the position when the price goes up to it, and
/// nothing does when the price falls. The first exit is refused, or no price
/// comes for a minute.
#[test]
fn every_sequence_with_only_a_target() {
    for (twin, dark_for, first_exit, no_prices) in [
        (false, ALWAYS, Fate::Refused, (ALWAYS, ALWAYS)),
        (true, 0, Fate::FillsLate, (30, 90)),
    ] {
        no_rule_is_broken(World {
            twin,
            page_reads: STEP,
            sets: Sets::Target,
            beyond: 106.0,
            first_exit,
            no_prices,
            ..world(dark_for, true, true)
        });
    }
}

/// A stop-loss and a target: the price reaches the one, or the other.
#[test]
fn every_sequence_with_a_stop_and_a_target() {
    for (beyond, first_exit) in [(94.0, Fate::FillsLate), (106.0, Fate::Refused)] {
        no_rule_is_broken(World {
            page_reads: STEP,
            sets: Sets::Both,
            beyond,
            first_exit,
            ..world(ALWAYS, true, true)
        });
    }
}
