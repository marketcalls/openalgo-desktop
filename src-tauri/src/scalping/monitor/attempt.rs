//! What proves a leg flat (the position book and the leg's own exit
//! orders, read fail-closed), and the exit attempt: every order sent to
//! flatten a leg, since the first, by its stop or by the trader's Close.
//!
//! The attempt is a ledger of the leg: the position its first order was sent
//! for, and every order since, the page's own included. One rule counts them,
//! whoever sent them: an order that takes from the position counts from the
//! moment the broker accepted it, one that adds to it once it is filled. The
//! position book can lag all of them, so a sender takes the smaller of the
//! two ([`due`]) until the book had time to catch up.

use super::BOOK_LAG_GRACE_MS;
use crate::services::live_owner::LiveOwner;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// What a position book says about one leg.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LegPosition {
    /// A row for the leg with this net quantity (0: positively flat).
    Net(i64),
    /// No row for the leg: an empty or lagging book (right after an entry),
    /// or a broker that drops closed rows. Never read as flat on its own.
    Missing,
    /// A row whose quantity cannot be read, or no row on an exchange whose
    /// positions the broker did not return this time.
    Unreadable,
}

/// One leg in a position book body.
pub fn leg_position(book: &Value, symbol: &str, exchange: &str, product: &str) -> LegPosition {
    let rows = book
        .get("data")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for p in rows {
        let field = |k: &str| {
            p.get(k)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_ascii_uppercase()
        };
        if p.get("symbol").and_then(Value::as_str) == Some(symbol)
            && field("exchange") == exchange.to_ascii_uppercase()
            && field("product") == product.to_ascii_uppercase()
        {
            let q = match p.get("quantity") {
                Some(Value::Number(n)) => n.as_f64(),
                Some(Value::String(s)) => s.trim().parse::<f64>().ok(),
                _ => None,
            };
            return match q.filter(|q| q.is_finite()) {
                Some(q) => LegPosition::Net(q as i64),
                None => LegPosition::Unreadable,
            };
        }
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
///   taking anything from it (then the zero is not their doing: a lagging or
///   stale row is never taken for it);
/// * a missing row is flat only when the leg's own orders filled the whole
///   position they were sent for;
/// * an unreadable row is never flat.
pub fn flatness(pos: LegPosition, attempt: Option<&ExitAttempt>) -> Flatness {
    let none_filled = attempt.is_some_and(|a| a.ended() && !a.took());
    match pos {
        LegPosition::Net(0) if none_filled => Flatness::Unknown,
        LegPosition::Net(0) => Flatness::Flat,
        LegPosition::Net(n) => Flatness::Open(n),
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
    /// Not an exit: an order the page placed while the exits were under way.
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
    fn signed(&self, quantity: i64) -> i64 {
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

/// The exit of one leg: every order sent to flatten it, since the first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExitAttempt {
    pub id: String,
    /// The signed net position when the first exit went out.
    pub net0: i64,
    pub children: Vec<ExitChild>,
    /// When the last of its orders to end did.
    #[serde(default)]
    pub settled_at: Option<DateTime<Utc>>,
    /// The stop (row and version) the leg had when the last exit was
    /// decided: a stop saved since protects a position these orders say
    /// nothing about.
    #[serde(default)]
    pub stop: Option<(i64, i64)>,
    /// The position book has shown the position these orders left, so it
    /// is not behind them any more.
    #[serde(default)]
    pub agreed: bool,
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
            children: Vec::new(),
            settled_at: None,
            stop: None,
            agreed: false,
            owner: Some(owner),
        }
    }

    /// The exit orders, without the page's own.
    fn exits(&self) -> impl Iterator<Item = &ExitChild> {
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

    /// Its orders took something from the position the first exit was sent
    /// for.
    pub(super) fn took(&self) -> bool {
        let took = |c: &ExitChild| c.filled > 0 && c.signed(self.net0) < 0;
        self.children.iter().any(took)
    }

    /// Some order may still fill, and each of those takes from the position
    /// the first exit was sent for behind a refused cancel or change: only
    /// the position itself says that they are over.
    pub(super) fn only_position_tells(&self) -> bool {
        let hidden = |c: &ExitChild| c.change_refused && c.signed(self.net0) < 0;
        let mut open = self.children.iter().filter(|c| !c.terminal()).peekable();
        open.peek().is_some() && open.all(hidden)
    }

    /// The orders that may still take from a position on `side` (1 long, -1
    /// short), whoever sent them.
    pub(super) fn taking(&self, side: i64) -> impl Iterator<Item = &ExitChild> {
        let takes = move |c: &&ExitChild| !c.terminal() && c.signed(side) < 0;
        self.children.iter().filter(takes)
    }

    /// Some exit order may still fill now: a day order from an earlier
    /// session cannot.
    pub fn may_fill(&self, now: DateTime<Utc>) -> bool {
        let since = super::session_start(now);
        self.exits().any(|c| !c.terminal() && c.placed_at >= since)
    }

    /// What the exit orders filled.
    pub fn filled(&self) -> i64 {
        self.exits().map(|c| c.filled.max(0)).sum()
    }

    /// The position once every fill is in the position book.
    pub fn expected(&self) -> i64 {
        let fills = self.children.iter().map(|c| c.signed(c.filled.max(0)));
        self.net0 + fills.sum::<i64>()
    }

    /// What may still be taken from a position on `side`, sells negative.
    fn open(&self, side: i64) -> i64 {
        self.taking(side).map(|c| c.signed(c.open_qty())).sum()
    }

    /// The most of a position on `side` (1 long, -1 short) the position book
    /// can show by what is known here: the one the first exit was sent for,
    /// and the page's entries since.
    pub(super) fn most(&self, side: i64) -> i64 {
        let entries = self.children.iter().filter(|c| c.by == SentBy::Entry);
        let added = entries.map(|c| (c.signed(c.qty) * side).max(0));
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

    /// The part of a position on `side` no order was sent for: what may
    /// still be sent.
    fn left(&self, side: i64) -> i64 {
        self.expected() + self.open(side)
    }

    /// Orders that may still fill cover all of a long (`short`: a short), so
    /// there is nothing to decide until they end.
    pub(super) fn covers(&self, short: bool) -> bool {
        let side = if short { -1 } else { 1 };
        self.taking(side).next().is_some() && self.left(side) * side <= 0
    }

    /// The orders ended having closed the whole position.
    pub(super) fn flattened(&self) -> bool {
        self.ended() && self.took() && self.expected() == 0
    }

    /// The orders closed the position the stop `stop` (row and version)
    /// protects. An attempt saved before the stop was recorded belonged to
    /// the stop on its row.
    pub(super) fn closed_for(&self, stop: (i64, i64)) -> bool {
        self.flattened() && (self.stop == Some(stop) || self.owner.is_none())
    }

    /// Whether the orders say anything about what is left of the position:
    /// they took from it, or may still fill. An attempt whose exits were all
    /// refused does not, and must not limit a later one.
    pub(super) fn counts(&self) -> bool {
        !self.ended() || self.took()
    }

    /// The position book had its time to show what the orders did to a
    /// position on `side`: none that takes from it is open, and the last to
    /// end did BOOK_LAG_GRACE_MS before `read_at`, or the book has shown what
    /// they left. An order that only adds does not hold it up.
    fn caught_up(&self, side: i64, read_at: DateTime<Utc>) -> bool {
        let since = |t: DateTime<Utc>| (read_at - t).num_milliseconds();
        let had_time = |t| since(t) >= BOOK_LAG_GRACE_MS;
        self.taking(side).next().is_none() && (self.agreed || self.settled_at.is_none_or(had_time))
    }

    /// Some order of `by` (of anyone: `None`) without a definite answer.
    pub(super) fn unconfirmed(&self, by: Option<SentBy>) -> Option<(usize, &ExitChild)> {
        let open = |c: &ExitChild| c.state == ChildState::Unconfirmed && c.by != SentBy::Entry;
        let mut each = self.children.iter().enumerate();
        each.find(|(_, c)| open(c) && by.is_none_or(|by| c.by == by))
    }

    /// Notes at `now` what became of the orders since `before`: once one was
    /// added or ended, the position book may be behind again.
    pub(super) fn note_change(&mut self, before: Option<&Self>, now: DateTime<Utc>) {
        let ended = |a: &Self| a.children.iter().filter(|c| c.terminal()).count();
        let before = before.filter(|b| b.id == self.id);
        let (orders, over) = before.map_or((0, 0), |b| (b.children.len(), ended(b)));
        if orders != self.children.len() || over != ended(self) {
            self.agreed = false;
        }
        if over < ended(self) {
            self.settled_at = Some(now);
        }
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
    if a.caught_up(side, read_at) {
        // An order still open stays followed with the new ones.
        return Due::Send {
            quantity: held,
            anew: a.ended(),
        };
    }
    // Each on the side the book shows; nothing on the other side.
    let on_side = |q: i64| (q * side).max(0);
    match on_side(a.left(side)).min(on_side(net + a.open(side))) {
        0 => Due::Covered,
        quantity => Due::Send {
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
