//! What proves a leg flat (the position book and the leg's own exit
//! orders, read fail-closed), and the exit attempt: every order sent for a
//! leg since the first, by its stop, by the trader's Close or by the page.
//!
//! The attempt is a ledger of the leg: the position before its first order,
//! and every order since, the page's own included. One rule counts them,
//! whoever sent them: an order that takes from the position counts from the
//! moment the broker accepted it, one that adds to it once it is filled. The
//! position book can lag all of them, so a sender takes the smaller of the
//! two ([`due`]) until the book had time to catch up.

use super::{Levels, BOOK_LAG_GRACE_MS};
use crate::brokers::common::mapping::same_product;
use crate::services::held_book::at_least;
use crate::services::live_owner::LiveOwner;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// What a position book says about one leg.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LegPosition {
    /// A row for the leg with this net quantity (0: positively flat).
    Net(i64),
    /// This much of it is held for certain, never 0, and more may be: the
    /// broker states the position in two sizes (`held_book`). An exit sends
    /// it. It proves nothing of what is left once it is sold.
    AtLeast(i64),
    /// No row for the leg: an empty or lagging book (right after an entry),
    /// or a broker that drops closed rows. Never read as flat on its own.
    Missing,
    /// A row whose quantity cannot be read, or no row on an exchange whose
    /// positions the broker did not return this time.
    Unreadable,
}

impl LegPosition {
    /// What the book shows of the leg, sells negative: 0 without a row, none
    /// when it does not say.
    pub(super) fn shown(self) -> Option<i64> {
        match self {
            Self::Net(n) | Self::AtLeast(n) => Some(n),
            Self::Missing => Some(0),
            Self::Unreadable => None,
        }
    }

    /// How much that is, for a message: "75", or "at least 75".
    pub(super) fn amount(self) -> String {
        let quantity = self.shown().unwrap_or_default().abs();
        match self {
            Self::AtLeast(_) => format!("at least {}", quantity),
            _ => quantity.to_string(),
        }
    }

    /// The quantity of a row that says how much is held, and not only a part.
    pub(super) fn exact(self) -> Option<i64> {
        match self {
            Self::Net(n) => Some(n),
            _ => None,
        }
    }
}

fn word<'a>(row: &'a Value, key: &str) -> &'a str {
    row.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// The net quantity of a position row.
fn net_of(row: &Value) -> LegPosition {
    let quantity = match row.get("quantity") {
        Some(Value::Number(n)) => n.as_f64(),
        Some(Value::String(s)) => s.trim().parse::<f64>().ok(),
        _ => None,
    };
    match quantity.filter(|q| q.is_finite()).map(|q| q as i64) {
        Some(0) if at_least(row) => LegPosition::Unreadable,
        Some(q) if at_least(row) => LegPosition::AtLeast(q),
        Some(q) => LegPosition::Net(q),
        None => LegPosition::Unreadable,
    }
}

/// One leg in a position book body.
pub fn leg_position(book: &Value, symbol: &str, exchange: &str, product: &str) -> LegPosition {
    let rows = book.get("data").and_then(Value::as_array);
    let mine = rows.into_iter().flatten().filter(|p| {
        word(p, "symbol") == symbol
            && word(p, "exchange").eq_ignore_ascii_case(exchange)
            && same_product(exchange, word(p, "product"), product)
    });
    let nets: Vec<LegPosition> = mine.map(net_of).collect();
    // Beside a flat row, one that is not flat is the position.
    let open = nets.iter().find(|net| **net != LegPosition::Net(0));
    if let Some(net) = open.or(nets.first()) {
        return *net;
    }
    let unread = book.get("unread").and_then(Value::as_array);
    let not_returned = |e: &Value| e.as_str().is_some_and(|e| e.eq_ignore_ascii_case(exchange));
    if unread.is_some_and(|u| u.iter().any(not_returned)) {
        LegPosition::Unreadable
    } else {
        LegPosition::Missing
    }
}

/// What the position book and a leg's exit orders together prove.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flatness {
    /// The leg is flat: it may be cleared.
    Flat,
    /// Open with this signed net quantity.
    Open(i64),
    /// Nothing proves it either way: it stays protected.
    Unknown,
}

/// Whether a leg is flat (the monitor's fail-closed rule):
///
/// * a row at quantity 0 is flat, unless the leg's orders ended without
///   taking anything from it and say that something is held (then the zero is
///   not their doing: a lagging or stale row is never taken for it);
/// * a missing row is flat only when the leg's own orders filled the whole
///   position they were sent for;
/// * an unreadable row is never flat.
pub fn flatness(pos: LegPosition, attempt: Option<&ExitAttempt>) -> Flatness {
    let none_filled = attempt.is_some_and(|a| a.ended() && !a.took() && a.expected() != Some(0));
    match pos {
        LegPosition::Net(0) if none_filled => Flatness::Unknown,
        LegPosition::Net(0) => Flatness::Flat,
        LegPosition::Net(n) | LegPosition::AtLeast(n) => Flatness::Open(n),
        LegPosition::Missing if attempt.is_some_and(ExitAttempt::flattened) => Flatness::Flat,
        LegPosition::Missing | LegPosition::Unreadable => Flatness::Unknown,
    }
}

/// Extra position-book reads before a leg the book does not show is left
/// protected and the trader alerted.
pub const POSITION_REREADS: u32 = 2;
/// Spacing of those reads.
pub const POSITION_REREAD_MS: u64 = 300;

/// Who sent an order of an attempt.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SentBy {
    /// The stop, target or trailing stop.
    #[default]
    Stop,
    /// The trader's Close, Close All or F6.
    Close,
    /// The page's order keys: it may open, add to, close or turn the position.
    Entry,
}

/// Where one exit order stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChildState {
    /// Acknowledged by the broker, not yet ended.
    Working,
    /// Sent with no definite answer: it may be at the broker (LOG-08).
    Unconfirmed,
    /// Completely filled.
    Filled,
    /// Rejected or cancelled (possibly after a partial fill), or confirmed
    /// never placed.
    Dead,
}

/// One exit order of an attempt.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExitChild {
    pub order_id: Option<String>,
    #[serde(default)]
    pub client_tag: Option<String>,
    /// `BUY` / `SELL`.
    pub action: String,
    pub qty: i64,
    #[serde(default)]
    pub filled: i64,
    pub state: ChildState,
    pub placed_at: DateTime<Utc>,
    /// The leg's signed net position just before this order was sent: a
    /// Live absence is released without the trader only while the broker
    /// still shows exactly this (review P1-2).
    #[serde(default)]
    pub net_before: Option<i64>,
    #[serde(default)]
    pub by: SentBy,
    /// The broker refused a cancel or a change of it and shows it as
    /// rejected since: it may work on, and no order book says when it ends.
    #[serde(default)]
    pub change_refused: bool,
    /// It was sent to close all of the position that was left, whoever holds
    /// what of it: no trade of the terminal's own (`shares`).
    #[serde(default)]
    pub closes: bool,
    /// The predefined levels an order of the page came with, until it is
    /// decided what becomes of them (`predefined`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub levels: Option<Levels>,
}

impl ExitChild {
    pub fn terminal(&self) -> bool {
        matches!(self.state, ChildState::Filled | ChildState::Dead)
    }

    /// Quantity that may still fill.
    pub fn open_qty(&self) -> i64 {
        if self.terminal() {
            0
        } else {
            (self.qty - self.filled).max(0)
        }
    }

    /// `quantity` of this order as it moves the position: sells negative.
    pub(super) fn signed(&self, quantity: i64) -> i64 {
        if self.action.eq_ignore_ascii_case("BUY") {
            quantity
        } else {
            -quantity
        }
    }
}

/// What the reconciler knows an exit order by: its leg's key, its attempt's
/// id and its place among the attempt's orders.
pub(super) fn child_key(leg: &str, attempt: &str, idx: usize) -> String {
    format!("{}#{}#{}", leg, attempt, idx)
}

/// The leg's key, the attempt's id and the order's place in a `child_key`.
pub(super) fn parse_child_key(id: &str) -> Option<(&str, &str, usize)> {
    let mut parts = id.rsplitn(3, '#');
    let place = parts.next()?.parse().ok()?;
    let attempt = parts.next()?;
    Some((parts.next()?, attempt, place))
}

/// The record of one leg: every order sent for it, since the first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExitAttempt {
    pub id: String,
    /// The signed net position before the first order.
    pub net0: i64,
    /// That position is not known: the book could not be read when the page's
    /// first order went out, or had to be taken for one that is behind. Or
    /// only a part of it was certain, which `net0` then is (else 0).
    #[serde(default)]
    pub net0_unknown: bool,
    /// The position book had no row for the leg then: `net0` is 0, and a
    /// position may have been held all the same (`LegPosition::Missing`).
    #[serde(default)]
    pub(super) net0_absent: bool,
    pub children: Vec<ExitChild>,
    /// When the last of its orders to end did.
    #[serde(default)]
    pub settled_at: Option<DateTime<Utc>>,
    /// The stop (row and version) the leg had when the last exit was
    /// decided: a stop saved since protects a position these orders say
    /// nothing about.
    #[serde(default)]
    pub stop: Option<(i64, i64)>,
    /// The last stop an order of the page brought with it (`predefined`).
    #[serde(default)]
    pub set: Option<(i64, i64)>,
    /// The order whose levels are in force, by its place.
    #[serde(default)]
    pub(super) set_by: Option<usize>,
    /// The position book has shown the position these orders left, so it
    /// is not behind them any more.
    #[serde(default)]
    pub agreed: bool,
    /// How many orders of the page were written into it, those refused and
    /// taken out again included: it only goes up.
    #[serde(default)]
    pub(super) pressed: u64,
    /// The broker session the orders went through; the leg's row says it for
    /// an attempt saved before this was recorded.
    #[serde(default)]
    pub owner: Option<LiveOwner>,
}

impl ExitAttempt {
    /// A new attempt on a position of `net0`.
    pub(super) fn new(net0: i64, owner: LiveOwner) -> Self {
        Self {
            id: crate::strategy::state::new_position_ref(),
            net0,
            net0_unknown: false,
            net0_absent: false,
            children: Vec::new(),
            settled_at: None,
            stop: None,
            set: None,
            set_by: None,
            agreed: false,
            pressed: 0,
            owner: Some(owner),
        }
    }

    /// A new attempt on the position `held`, as far as that is known.
    pub(super) fn on(held: LegPosition, owner: LiveOwner) -> Self {
        Self {
            net0_unknown: held.exact().is_none(),
            ..Self::new(held.shown().unwrap_or_default(), owner)
        }
    }

    /// The exit orders, without the page's own.
    pub(super) fn exits(&self) -> impl Iterator<Item = &ExitChild> {
        self.children.iter().filter(|c| c.by != SentBy::Entry)
    }

    /// Some exit order may still fill.
    pub fn working(&self) -> bool {
        self.exits().any(|c| !c.terminal())
    }

    /// No order of it, the page's included, can fill any more.
    pub(super) fn ended(&self) -> bool {
        self.children.iter().all(ExitChild::terminal)
    }

    /// Its orders took something from a position: from the one before them,
    /// or from what one of them opened.
    pub(super) fn took(&self) -> bool {
        let sold_of = |side: i64| self.filled_against(side) != 0;
        match self.net0.signum() {
            _ if self.net0_unknown => sold_of(1) || sold_of(-1),
            0 => sold_of(1) && sold_of(-1),
            side => sold_of(side),
        }
    }

    /// Exits of it were sent and none of its orders filled: it stays with its
    /// stop, and there is nothing to follow.
    pub(super) fn only_refused(&self) -> bool {
        !self.counts() && self.exits().next().is_some()
    }

    /// The side its orders left the position on, or were sent to close.
    pub(super) fn side(&self) -> i64 {
        let left = self.expected().unwrap_or_default();
        if left == 0 {
            self.net0.signum()
        } else {
            left.signum()
        }
    }

    /// Some order may still fill, and each of those takes from the position
    /// behind a refused cancel or change: only the position itself says that
    /// they are over. An order of the page takes nothing when the others left
    /// nothing: it opens a position, and none shown is no proof of its end.
    pub(super) fn only_position_tells(&self) -> bool {
        let side = self.side();
        let opens = self.expected() == Some(0);
        let closes = |c: &ExitChild| c.signed(side) < 0 && !(opens && c.by == SentBy::Entry);
        let hidden = |c: &ExitChild| c.change_refused && closes(c);
        let mut open = self.children.iter().filter(|c| !c.terminal()).peekable();
        open.peek().is_some() && open.all(hidden)
    }

    /// The orders that may still take from a position on `side` (1 long, -1
    /// short), whoever sent them.
    pub(super) fn taking(&self, side: i64) -> impl Iterator<Item = &ExitChild> {
        let takes = move |c: &&ExitChild| !c.terminal() && c.signed(side) < 0;
        self.children.iter().filter(takes)
    }

    /// Some order may still fill now: a day order from an earlier session
    /// cannot.
    pub fn may_fill(&self, now: DateTime<Utc>) -> bool {
        let since = super::session_start(now);
        self.children
            .iter()
            .any(|c| !c.terminal() && c.placed_at >= since)
    }

    /// What the exit orders filled.
    pub fn filled(&self) -> i64 {
        self.exits().map(|c| c.filled.max(0)).sum()
    }

    /// The position once every fill is in the position book; none when the
    /// one before the first order is not known.
    pub fn expected(&self) -> Option<i64> {
        self.before(self.children.len())
    }

    /// The position the orders before the one at `i` left, by their fills.
    pub(super) fn before(&self, i: usize) -> Option<i64> {
        (!self.net0_unknown).then_some(self.net0 + self.fills(i))
    }

    /// What the orders before the one at `i` filled, sells negative.
    fn fills(&self, i: usize) -> i64 {
        let orders = self.children.iter().take(i);
        orders.map(|c| c.signed(c.filled.max(0))).sum()
    }

    /// What the orders left of the position, or of the part of it that was
    /// certain; none when nothing of it was.
    fn certain(&self) -> Option<i64> {
        let known = !self.net0_unknown || self.net0 != 0;
        known.then(|| self.net0 + self.fills(self.children.len()))
    }

    /// Its orders have turned the position that the stop `stop`, for `side`,
    /// was set for, a moment before `now`: what they left on the other side. No
    /// order that adds to a position on `side` is under way.
    pub(super) fn turned(&self, stop: (i64, i64), side: i64, now: DateTime<Utc>) -> Option<i64> {
        let own = self.stop == Some(stop) && self.taking(-side).next().is_none();
        let says = own && !self.had_time(now);
        self.expected().filter(|n| says && n * side < 0)
    }

    /// A position book at `net` can be from before some of the orders.
    pub(super) fn passed(&self, net: i64) -> bool {
        (0..self.children.len()).any(|i| self.before(i) == Some(net))
    }

    /// The position book, at `net`, shows that the order at `i` opened a
    /// position on its side, while no fill of it is known: nothing before it,
    /// and no fill of the others, brings the book there, and the others have
    /// not closed it since. A book from before the order can show whatever
    /// was held then.
    pub(super) fn only_by(&self, i: usize, net: i64) -> bool {
        let Some(side) = self.children.get(i).map(|c| c.signed(1)) else {
            return false;
        };
        let others = self.children.iter().enumerate().filter(|(n, _)| *n != i);
        let fills = others.map(|(_, c)| c.signed(c.filled.max(0)) * side);
        let (mut with, mut against) = (0, 0);
        for q in fills {
            with += q.max(0);
            against += (-q).max(0);
        }
        !self.net0_unknown && self.net0 * side + with <= 0 && net * side > against
    }

    /// Whether `order`, the next one, closes all of the position: every order
    /// before it has ended, and they left what it is for.
    pub(super) fn closed_by(&self, order: &ExitChild) -> bool {
        let left = self.expected().filter(|net| *net != 0 && self.ended());
        left.is_some_and(|net| net + order.signed(order.qty) == 0)
    }

    /// What of the position the order at `i` leaves to others: to those that
    /// may still take from it, when the position before them is not known.
    pub(super) fn beside(&self, i: usize) -> i64 {
        let Some(c) = self.children.get(i) else {
            return 0;
        };
        let own = c.signed(c.filled.max(0));
        match self.expected() {
            Some(net) => ((net - own).abs() - c.qty).max(0),
            None => {
                let others = self.children.iter().enumerate().filter(|(n, _)| *n != i);
                let same = others.filter(|(_, o)| o.signed(1) == c.signed(1));
                same.map(|(_, o)| o.open_qty()).sum()
            }
        }
    }

    /// What may still be taken from a position on `side`, sells negative.
    fn open(&self, side: i64) -> i64 {
        self.taking(side).map(|c| c.signed(c.open_qty())).sum()
    }

    /// What was taken from a position on `side`, sells negative.
    fn filled_against(&self, side: i64) -> i64 {
        let taking = self.children.iter().filter(|c| c.signed(side) < 0);
        taking.map(|c| c.signed(c.filled.max(0))).sum()
    }

    /// Some order took from a position on `side`, or still may.
    pub(super) fn takes(&self, side: i64) -> bool {
        self.taking(side).next().is_some() || self.filled_against(side) != 0
    }

    /// What orders of the page that `count` added to the position, or still
    /// may, that a position book at `net` does not show yet: signed, 0 when it
    /// shows all of it, or when the position before them is not known. The book
    /// may show less because it has an exit already whose fill was not seen, so
    /// what an exit that counts may still take is not missing from it.
    pub(super) fn unshown(
        &self,
        net: i64,
        now: DateTime<Utc>,
        count: impl Fn(&ExitChild) -> bool,
    ) -> i64 {
        let had_time = self.had_time(now);
        let entry = |c: &&ExitChild| c.by == SentBy::Entry && (c.terminal() || count(c));
        let entries = || self.children.iter().filter(entry);
        let coming: i64 = entries().map(|c| c.signed(c.open_qty())).sum();
        let Some(comes_to) = self.expected().map(|n| n + coming) else {
            return 0;
        };
        let side = if net == 0 { comes_to } else { net }.signum();
        let added = entries().filter(|c| c.signed(side) > 0).map(|c| match c {
            // The book had its time to show it: whoever closed it since.
            c if c.terminal() && had_time => 0,
            c if c.terminal() => c.filled,
            c => c.qty,
        });
        let exits = self
            .taking(side)
            .filter(|c| c.by != SentBy::Entry && count(c));
        let taken: i64 = exits.map(ExitChild::open_qty).sum();
        let missing = (comes_to - net) * side - taken;
        missing.clamp(0, added.sum()) * side
    }

    /// One order of the page alone, and no other on its side, bought or sold
    /// `quantity` (sells negative), or still may.
    pub(super) fn is_one_order(&self, quantity: i64) -> bool {
        let entries = self.children.iter().filter(|c| c.by == SentBy::Entry);
        let same = entries.filter(|c| c.signed(quantity) > 0);
        let each = same.map(|c| if c.terminal() { c.filled } else { c.qty });
        each.filter(|q| *q != 0).eq([quantity.abs()])
    }

    /// The page's orders may have opened a position that a book which shows
    /// none does not have yet. What was held before them is not known: one that
    /// may still fill may have done so already, and those that filled count
    /// until the book had its time, unless they cancelled out.
    pub(super) fn may_have_opened(&self, now: DateTime<Utc>) -> bool {
        let entries = || self.children.iter().filter(|c| c.by == SentBy::Entry);
        let left = self.fills(self.children.len()) != 0;
        let filled = entries().any(|c| c.filled > 0) && left && !self.had_time(now);
        self.net0_unknown && (filled || entries().any(|c| !c.terminal()))
    }

    /// The most of a position on `side` (1 long, -1 short) the position book
    /// can show by what is known here: the one before the first order, and the
    /// page's entries since.
    pub(super) fn most(&self, side: i64) -> i64 {
        let entries = self.children.iter().filter(|c| c.by == SentBy::Entry);
        let added = entries.map(|c| {
            let quantity = if c.terminal() { c.filled } else { c.qty };
            (c.signed(quantity) * side).max(0)
        });
        (self.net0 * side).max(0) + added.sum::<i64>()
    }

    /// The part of a position of `net` that neither a working order nor what
    /// is due now closes: it waits until these orders have no more say.
    pub(super) fn waiting(&self, net: i64, due: Due) -> i64 {
        let sent = match due {
            Due::Send { anew: true, .. } | Due::Flat => return 0,
            Due::Send { quantity, .. } => quantity,
            Due::Covered => 0,
        };
        ((net + self.open(net.signum())) * net.signum()).max(0) - sent
    }

    /// What nobody has taken of a position on `side`, nor still may: what may
    /// be sent for it now. The smaller of what the record leaves and what a
    /// position book at `shown` does, less what is still being taken; none
    /// when neither is known. When the position before the orders is not
    /// known, the book is taken to be behind all that was sold, and of a
    /// position that was certain only up to a part the record leaves no more
    /// than of that part.
    ///
    /// The one answer for what an exit sends ([`due`]) and for what the trader
    /// is told about it (`covers`).
    pub(super) fn free(&self, side: i64, shown: Option<i64>) -> Option<i64> {
        let unseen = if self.net0_unknown {
            self.filled_against(side)
        } else {
            0
        };
        let by_book = shown.map(|net| net + unseen);
        let limits = [by_book, self.certain()].into_iter().flatten();
        let on_side = |q: i64| ((q + self.open(side)) * side).max(0);
        limits.map(on_side).min()
    }

    /// How much of a position the book shows at `net` stays open beside `closed`
    /// of it, once every order on its way has filled: at most `held_back`, the
    /// part nothing is sent for. An open order explains such a part only as far
    /// as the book cannot have its fill already, and that is known from the
    /// position before the orders: without it nothing explains the part. What
    /// the book shows beyond all known orders was bought by somebody else.
    pub(super) fn may_stay_open(&self, net: i64, closed: i64, held_back: i64) -> i64 {
        let side = net.signum();
        let coming: i64 = self.children.iter().map(|c| c.signed(c.open_qty())).sum();
        let others = (net.abs() - self.most(side)).max(0);
        self.expected().map_or(held_back, |left| {
            ((left + coming) * side + others - closed).clamp(0, held_back)
        })
    }

    /// The position before the orders is known, and with them it explains all
    /// that the book shows at `net`: only which of them have filled is open.
    pub(super) fn explains(&self, net: i64) -> bool {
        !self.net0_unknown && net.abs() <= self.most(net.signum())
    }

    /// Orders that may still fill leave nothing of a position on `side` to
    /// send an exit for, by a position book at `shown` (`free`). Nor do they
    /// when nobody knows what was held: a second exit may be one too many.
    pub(super) fn covers(&self, side: i64, shown: Option<i64>) -> bool {
        self.taking(side).next().is_some() && self.free(side, shown).is_none_or(|q| q == 0)
    }

    /// How many orders of the page have added to a position on `side`, or
    /// still may: one more may be a new position.
    pub(super) fn entries(&self, side: i64) -> usize {
        let adds = |c: &&ExitChild| c.by == SentBy::Entry && c.signed(side) > 0;
        let orders = self.children.iter().filter(adds);
        orders.filter(|c| c.filled > 0 || !c.terminal()).count()
    }

    /// The orders ended and left nothing of the position.
    pub(super) fn flattened(&self) -> bool {
        self.ended() && self.expected() == Some(0)
    }

    /// The position book, read as `pos`, shows what the orders left.
    pub(super) fn agrees_with(&self, pos: Option<LegPosition>) -> bool {
        match pos {
            // `AtLeast` is no proof: the part that is certain can be what the
            // orders left while a list of the broker is behind them.
            Some(LegPosition::Net(n)) => self.expected() == Some(n),
            Some(LegPosition::Missing) => self.flattened(),
            _ => false,
        }
    }

    /// Its orders filled on both sides: a book behind them can show what they
    /// left, and then another position on its way there.
    pub(super) fn both_ways(&self) -> bool {
        self.filled_against(1) != 0 && self.filled_against(-1) != 0
    }

    /// Orders that ended a moment before `now` left a position on `side` the
    /// book may not show yet: a zero in it is no proof.
    pub(super) fn unseen(&self, side: i64, now: DateTime<Utc>) -> bool {
        let added = self.filled_against(-side) != 0;
        let held = self.expected().map_or(added, |n| n * side > 0);
        held && added && !self.had_time(now)
    }

    /// The position book had its time to show the orders that ended: the last
    /// one did BOOK_LAG_GRACE_MS before `at`, or the book has shown what they
    /// left.
    pub(super) fn had_time(&self, at: DateTime<Utc>) -> bool {
        let since = |t: DateTime<Utc>| (at - t).num_milliseconds();
        self.agreed
            || self
                .settled_at
                .is_none_or(|t| since(t) >= BOOK_LAG_GRACE_MS)
    }

    /// The orders closed the position the stop `stop` (row and version)
    /// protects. An attempt saved before the stop was recorded belonged to
    /// the stop on its row.
    pub(super) fn closed_for(&self, stop: (i64, i64)) -> bool {
        self.flattened() && (self.stop == Some(stop) || self.owner.is_none())
    }

    /// Whether the orders say anything about what is left of the position:
    /// one filled, or may still. An attempt whose orders were all refused
    /// does not, and must not limit a later one.
    pub(super) fn counts(&self) -> bool {
        !self.ended() || self.children.iter().any(|c| c.filled > 0)
    }

    /// The position book had its time to show what the orders did to a
    /// position on `side`, and none that takes from it is open. An order that
    /// only adds does not hold it up.
    fn caught_up(&self, side: i64, read_at: DateTime<Utc>) -> bool {
        self.taking(side).next().is_none() && self.had_time(read_at)
    }

    /// The first Close without a definite answer.
    pub(super) fn close_in_doubt(&self) -> Option<&ExitChild> {
        let mut orders = self.children.iter();
        orders.find(|c| c.state == ChildState::Unconfirmed && c.by == SentBy::Close)
    }

    /// Notes at `now` what became of the orders since `before`: once one was
    /// added or ended, the position book may be behind again. Answers whether
    /// one ended.
    pub(super) fn note_change(&mut self, before: Option<&Self>, now: DateTime<Utc>) -> bool {
        let ended = |a: &Self| a.children.iter().filter(|c| c.terminal()).count();
        let before = before.filter(|b| b.id == self.id);
        let (orders, over) = before.map_or((0, 0), |b| (b.children.len(), ended(b)));
        if orders != self.children.len() || over != ended(self) {
            self.agreed = false;
        }
        if over < ended(self) {
            self.settled_at = Some(now);
        }
        over < ended(self)
    }

    /// Its orders went through another broker or account than `owner`.
    pub(super) fn of_another(&self, owner: &LiveOwner) -> bool {
        let own = self.owner.as_ref();
        own.is_some_and(|o| o.refusal(Some(owner)).is_some())
    }

    pub(super) fn to_json(&self) -> Option<String> {
        serde_json::to_string(self).ok()
    }

    /// Whether `text` is a readable attempt with orders that were sent.
    pub(crate) fn sent_orders(text: &str) -> bool {
        serde_json::from_str::<Self>(text).is_ok_and(|a| !a.children.is_empty())
    }
}

/// What an exit is to send now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Due {
    /// This much; `anew` when the earlier orders have no more say, so it
    /// begins a new attempt on the position the book shows.
    Send { quantity: i64, anew: bool },
    /// Orders already sent cover the position, or the position book has not
    /// caught up with their fills.
    Covered,
    /// Nothing is held.
    Flat,
}

/// How much to send to flatten a leg the position book, read at `read_at`,
/// shows at `net`: the smaller of what the attempt has left and what the
/// book shows less what is still being taken from it, so that a book behind
/// the orders (or orders behind the book) never sells a lot twice. The book
/// is taken as it stands once it has caught up with the orders
/// (`ExitAttempt::caught_up`).
pub fn due(attempt: Option<&ExitAttempt>, net: i64, read_at: DateTime<Utc>) -> Due {
    let (side, held) = (net.signum(), net.abs());
    let Some(a) = attempt.filter(|a| a.counts()) else {
        return match held {
            0 => Due::Flat,
            quantity => Due::Send {
                quantity,
                anew: true,
            },
        };
    };
    if held == 0 {
        return if a.ended() { Due::Flat } else { Due::Covered };
    }
    // Levels nobody has decided about yet stay with their order.
    let over = a.ended() && !a.has_undecided();
    if a.caught_up(side, read_at) {
        // An order still open stays followed with the new ones.
        return Due::Send {
            quantity: held,
            anew: over,
        };
    }
    if !a.takes(side) {
        // Nothing of it was sold, so the book shows no lot too many. The
        // orders have no more say, unless they know of more, or may.
        let all = a.expected().is_some_and(|left| left * side <= held);
        return Due::Send {
            quantity: held,
            anew: over && all,
        };
    }
    match a.free(side, Some(net)) {
        None | Some(0) => Due::Covered,
        Some(quantity) => Due::Send {
            quantity,
            anew: false,
        },
    }
}

/// What one exit attempt came to.
#[derive(Debug, Clone, PartialEq)]
pub enum ExitOutcome {
    /// The leg is flat and nothing of it is working: cleared.
    Flat,
    /// Exit orders went out; the leg stays protected until they end and the
    /// position is flat.
    Placed { orders: usize, unconfirmed: usize },
    /// Earlier exit orders still cover the position (or the position book
    /// has not caught up with their fills): nothing more is sent now.
    Waiting,
    /// Refused: the leg stays managed. Trader-facing reason.
    Refused(String),
    /// The stop was edited or replaced, or the trader pressed Close, while
    /// this exit was being decided: nothing was sent, and the next tick
    /// decides on what is there then.
    Stale,
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, TimeZone};
    use ChildState::{Dead, Filled, Working};

    fn at(secs: i64) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 28, 5, 0, 0).unwrap() + Duration::seconds(secs)
    }

    /// An order of `quantity` (sells negative), `filled` of it.
    fn order(by: SentBy, quantity: i64, filled: i64, state: ChildState) -> ExitChild {
        ExitChild {
            order_id: Some("X1".into()),
            client_tag: None,
            action: if quantity > 0 { "BUY" } else { "SELL" }.into(),
            qty: quantity.abs(),
            filled,
            state,
            placed_at: at(0),
            net_before: None,
            by,
            change_refused: false,
            closes: false,
            levels: None,
        }
    }

    /// A record on `net0`, whose last order to end did at `at(0)`.
    fn record(net0: i64, children: Vec<ExitChild>) -> ExitAttempt {
        ExitAttempt {
            children,
            settled_at: Some(at(0)),
            ..ExitAttempt::new(net0, LiveOwner::default())
        }
    }

    /// A leg is found under the broker's word for a carried position (Nubra
    /// takes NRML and shows CNC) and is flat only when neither word shows it
    /// open. The intraday position is another leg, and so are delivered
    /// shares under another product.
    #[test]
    fn a_leg_is_found_under_the_brokers_word_for_it() {
        use LegPosition::{Missing, Net, Unreadable};
        let row = |exchange: &str, product: &str, quantity: Value| {
            serde_json::json!({"symbol": "X", "exchange": exchange, "product": product,
                "quantity": quantity})
        };
        for (rows, exchange, product, want) in [
            (vec![row("NFO", "CNC", 65.into())], "NFO", "NRML", Net(65)),
            (vec![row("MCX", "CNC", (-1).into())], "MCX", "NRML", Net(-1)),
            (
                vec![row("BFO", "CNC", "x".into())],
                "BFO",
                "NRML",
                Unreadable,
            ),
            (vec![row("NFO", "CNC", 65.into())], "NFO", "MIS", Missing),
            (vec![row("NFO", "MIS", 65.into())], "NFO", "NRML", Missing),
            (vec![row("NSE", "CNC", 65.into())], "NSE", "NRML", Missing),
            (vec![row("BSE", "NRML", 65.into())], "BSE", "CNC", Missing),
            (
                vec![row("NFO", "NRML", 0.into()), row("NFO", "CNC", 65.into())],
                "NFO",
                "NRML",
                Net(65),
            ),
        ] {
            let book = serde_json::json!({ "data": rows });
            assert_eq!(leg_position(&book, "X", exchange, product), want, "{book}");
        }
        for (quantity, want) in [(75i64, LegPosition::AtLeast(75)), (0, Unreadable)] {
            let mut row = row("NFO", "NRML", quantity.into());
            row["at_least"] = true.into();
            let book = serde_json::json!({"data": [row]});
            assert_eq!(leg_position(&book, "X", "NFO", "NRML"), want, "{book}");
        }
    }

    /// 75 of a position are certain, and more may be held: the exit of the 75
    /// has filled, and says nothing about the rest. No list proves that the
    /// position is closed, and until the lists had their time nothing more is
    /// sent, whatever they show.
    #[test]
    fn an_exit_of_what_is_certain_proves_nothing_of_the_rest() {
        let sold = order(SentBy::Close, -75, 75, Filled);
        let mut a = ExitAttempt::on(LegPosition::AtLeast(75), LiveOwner::default());
        a.children = vec![sold];
        a.settled_at = Some(at(0));
        assert_eq!((a.expected(), a.flattened()), (None, false));
        for shown in [0, 75, 150, 300] {
            assert!(!a.agrees_with(Some(LegPosition::Net(shown))), "{shown}");
            assert_eq!(a.free(1, Some(shown)), Some(0), "{shown}");
        }
        assert_eq!(due(Some(&a), 150, at(24)), Due::Covered);
        let (quantity, anew) = (150, true);
        assert_eq!(due(Some(&a), 150, at(30)), Due::Send { quantity, anew });
    }

    /// 225 were held and 75 are sold: a row that says "at least 150" may be
    /// the smaller of two lists of which one is behind, and proves nothing.
    #[test]
    fn a_row_that_is_certain_up_to_a_part_agrees_with_nothing() {
        let a = record(225, vec![order(SentBy::Entry, -75, 75, Filled)]);
        assert!(a.agrees_with(Some(LegPosition::Net(150))));
        assert!(!a.agrees_with(Some(LegPosition::AtLeast(150))));
    }

    /// What a Close did not send of a position the book shows, and what then
    /// stays open.
    #[test]
    fn what_a_close_held_back_is_explained_by_known_orders_only() {
        let sold = |state, filled| vec![order(SentBy::Entry, -65, filled, state)];
        let left = |a: &ExitAttempt, net: i64| {
            let sent = a.free(1, Some(net)).unwrap();
            a.may_stay_open(net, sent, net - sent)
        };
        let filled = record(130, sold(Filled, 65));
        assert_eq!(left(&filled, 130), 0, "the book is behind the sale");
        assert_eq!(left(&filled, 65), 0, "it shows the sale");
        assert_eq!(left(&filled, 195), 65, "somebody else bought");
        let unknown = |mut a: ExitAttempt| {
            a.net0_unknown = true;
            a.net0 = 0;
            a
        };
        assert_eq!(left(&unknown(record(0, sold(Filled, 65))), 130), 65);
        // Not seen to fill yet: the book may show it, and then 65 stay open.
        assert_eq!(left(&unknown(record(0, sold(Working, 0))), 130), 65);
        let on_its_way = record(195, sold(Working, 0));
        assert_eq!(left(&on_its_way, 195), 0, "it sells the rest");
        assert_eq!(left(&on_its_way, 130), 65, "the book shows it already");
        // Sold and bought again: the book can be from before both or after.
        for state in [Working, Filled] {
            let filled = if state == Filled { 65 } else { 0 };
            let bought = order(SentBy::Entry, 65, 0, Working);
            let both = [sold(state, filled), vec![bought]].concat();
            assert_eq!(left(&record(130, both), 130), 65, "{state:?}");
        }
    }

    /// No position is shown, and what was held before the page's orders is not
    /// known: a Buy may have opened one. Not once it was sold again, nor when
    /// the book had its time, nor when the position before is known (`unshown`
    /// says how much then).
    #[test]
    fn an_order_may_have_opened_what_the_book_does_not_show() {
        let bought = || order(SentBy::Entry, 65, 65, Filled);
        let unknown = |children| {
            let mut a = record(0, children);
            a.net0_unknown = true;
            a.settled_at = Some(at(0));
            a
        };
        let a = unknown(vec![bought()]);
        assert!(a.may_have_opened(at(29)));
        assert!(!a.may_have_opened(at(30)));
        let sold = |by| order(by, -65, 65, Filled);
        assert!(!unknown(vec![bought(), sold(SentBy::Entry)]).may_have_opened(at(1)));
        assert!(!unknown(vec![sold(SentBy::Close)]).may_have_opened(at(1)));
        // One that may still fill counts for as long as it is open.
        let open = order(SentBy::Entry, 65, 0, Working);
        assert!(unknown(vec![open.clone()]).may_have_opened(at(300)));
        assert!(!record(0, vec![open]).may_have_opened(at(1)));
        assert!(!record(0, vec![bought()]).may_have_opened(at(1)));
    }

    /// What the page's orders added that the position book does not show: of
    /// one that filled for half a minute, of an open one until it ends, and
    /// never more than they were for.
    #[test]
    fn what_the_book_does_not_show_yet_is_known() {
        use SentBy::{Close, Entry};
        let bought = |filled, state| order(Entry, 65, filled, state);
        let unshown = |a: &ExitAttempt, net, secs| a.unshown(net, at(secs), |_| true);
        let flat = record(0, vec![bought(65, Filled)]);
        assert_eq!(unshown(&flat, 0, 10), 65);
        assert_eq!(unshown(&flat, 65, 10), 0, "it shows it");
        assert_eq!(unshown(&flat, 0, 30), 0, "closed by somebody else");
        let open = record(0, vec![bought(0, Working)]);
        assert_eq!(unshown(&open, 0, 300), 65, "it may still fill");
        assert_eq!(open.unshown(0, at(300), |_| false), 0, "not counted");
        assert_eq!(unshown(&record(0, vec![bought(0, Dead)]), 0, 1), 0);
        let added = record(65, vec![bought(65, Filled)]);
        assert_eq!(unshown(&added, 65, 10), 65);
        assert_eq!(unshown(&added, 130, 10), 0);
        let short = record(0, vec![order(Entry, -65, 65, Filled)]);
        assert_eq!(unshown(&short, 0, 10), -65);
        // The book is behind a Close, not behind an order of the page.
        let closed = record(65, vec![order(Close, -65, 65, Filled)]);
        assert_eq!(unshown(&closed, 65, 10), 0);
        let mut unknown = flat;
        unknown.net0_unknown = true;
        assert_eq!(unshown(&unknown, 0, 10), 0);
    }

    /// An exit that was not seen to fill may be in the book already: what it
    /// takes is no part the book lacks. One that is not counted says nothing.
    #[test]
    fn an_exit_under_way_may_be_why_the_book_shows_less() {
        use SentBy::{Close, Entry};
        let sold = order(Close, -65, 0, Working);
        let a = record(130, vec![sold, order(Entry, 65, 65, Filled)]);
        let unshown = |net, counted| a.unshown(net, at(1), |_| counted);
        assert_eq!(unshown(130, true), 0, "it has both, or neither");
        assert_eq!(unshown(65, true), 65, "it has the exit and not the Buy");
        assert_eq!(unshown(130, false), 65);
    }

    /// What is left of several orders is not called the size of one of them.
    #[test]
    fn only_a_single_order_is_named_by_its_size() {
        use SentBy::{Close, Entry};
        let bought = |qty, filled, state| order(Entry, qty, filled, state);
        let one = record(
            0,
            vec![bought(65, 65, Filled), order(Close, -65, 0, Working)],
        );
        assert!(one.is_one_order(65));
        assert!(!one.is_one_order(-65), "nothing was sold by key");
        let refused = record(0, vec![bought(65, 0, Dead), bought(65, 0, Working)]);
        assert!(refused.is_one_order(65), "the first bought nothing");
        let larger = record(0, vec![bought(130, 130, Filled)]);
        assert!(!larger.is_one_order(65));
        let two = record(0, vec![bought(65, 65, Filled), bought(65, 65, Filled)]);
        assert!(!two.is_one_order(130) && !two.is_one_order(65));
    }

    /// An order behind a refused cancel closes a position only when one was
    /// left. From flat it opens one, and no position shown is no proof of its
    /// end.
    #[test]
    fn an_order_that_opens_is_not_over_with_the_position() {
        let mut hidden = order(SentBy::Entry, -65, 0, Working);
        hidden.change_refused = true;
        assert!(record(65, vec![hidden.clone()]).only_position_tells());
        let sold = order(SentBy::Entry, -65, 65, Filled);
        assert!(!record(65, vec![sold, hidden]).only_position_tells());
    }
}
