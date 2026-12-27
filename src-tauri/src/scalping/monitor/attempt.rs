//! What proves a leg flat (the position book and the leg's own exit
//! orders, read fail-closed), and the exit attempt: every order sent to
//! flatten a leg, since the first, by its stop or by the trader's Close.
//!
//! The attempt is a ledger of the leg: the position its first order was sent
//! for, less what its orders filled and may still fill, plus what the page
//! bought or sold in between. The position book can lag all of these, so a
//! sender takes the smaller of the two ([`due`]) until the book had time to
//! catch up.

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
/// * a row at quantity 0 is flat, unless every exit order of the leg ended
///   with nothing filled (then the zero is not the exit's doing: a lagging
///   or stale row is never taken for it);
/// * a missing row is flat only when the leg's own exit orders filled the
///   whole position they were sent for;
/// * an unreadable row is never flat.
pub fn flatness(pos: LegPosition, attempt: Option<&ExitAttempt>) -> Flatness {
    let none_filled =
        attempt.is_some_and(|a| a.exits().next().is_some() && !a.working() && a.filled() == 0);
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
    /// Not an exit: an entry the page placed while the exits were under way.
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
    /// When every child had ended.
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

    /// The exit orders, without the page's entries.
    fn exits(&self) -> impl Iterator<Item = &ExitChild> {
        self.children.iter().filter(|c| c.by != SentBy::Entry)
    }

    /// Some exit order may still fill.
    pub fn working(&self) -> bool {
        self.exits().any(|c| !c.terminal())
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

    /// What the working exit orders may still fill, sells negative.
    fn open(&self) -> i64 {
        self.exits().map(|c| c.signed(c.open_qty())).sum()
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
        ((net + self.open()) * net.signum()).max(0) - sent
    }

    /// The part of the position no exit order was sent for: what may still
    /// be sent.
    pub fn left(&self) -> i64 {
        self.expected() + self.open()
    }

    /// Exit orders still working cover all of a long (`short`: a short), so
    /// there is nothing to decide until they end.
    pub(super) fn covers(&self, short: bool) -> bool {
        let left = self.left();
        self.working() && if short { left >= 0 } else { left <= 0 }
    }

    /// The exit orders ended having filled the whole position.
    pub fn flattened(&self) -> bool {
        !self.working() && self.filled() > 0 && self.expected() == 0
    }

    /// The exit orders closed the position the stop `stop` (row and
    /// version) protects. An attempt saved before the stop was recorded
    /// belonged to the stop on its row.
    pub(super) fn closed_for(&self, stop: (i64, i64)) -> bool {
        self.flattened() && (self.stop == Some(stop) || self.owner.is_none())
    }

    /// An entry of the page may still fill.
    pub(super) fn entering(&self) -> bool {
        self.children
            .iter()
            .any(|c| c.by == SentBy::Entry && !c.terminal())
    }

    /// Whether the orders say anything about the position: something of them
    /// filled or may still. An attempt whose orders were all refused does
    /// not, and must not limit a later exit.
    pub(super) fn counts(&self) -> bool {
        self.working() || self.filled() > 0
    }

    /// Some order of `by` (of anyone: `None`) without a definite answer.
    pub(super) fn unconfirmed(&self, by: Option<SentBy>) -> Option<(usize, &ExitChild)> {
        let open = |c: &ExitChild| c.state == ChildState::Unconfirmed && c.by != SentBy::Entry;
        let mut each = self.children.iter().enumerate();
        each.find(|(_, c)| open(c) && by.is_none_or(|by| c.by == by))
    }

    /// Notes when the last exit order ended, the first time none works.
    pub(super) fn settle_if_ended(&mut self, at: DateTime<Utc>) {
        if self.settled_at.is_none() && !self.working() {
            self.settled_at = Some(at);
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
/// book shows less what is still working, so that a book behind the orders
/// (or orders behind the book) never sells a lot twice. The book is taken as
/// it stands once it has shown what the orders left, or BOOK_LAG_GRACE_MS
/// after the last of them ended.
pub fn due(attempt: Option<&ExitAttempt>, net: i64, read_at: DateTime<Utc>) -> Due {
    let caught_up = |a: &ExitAttempt| {
        let ended = a.settled_at.map(|t| (read_at - t).num_milliseconds());
        !a.working() && (a.agreed || ended.is_some_and(|ms| ms >= BOOK_LAG_GRACE_MS))
    };
    let known = attempt.filter(|a| a.counts());
    match known {
        Some(a) if net == 0 && a.working() => Due::Covered,
        _ if net == 0 => Due::Flat,
        Some(a) if !caught_up(a) => {
            // Each on the side the book shows; nothing on the other side.
            let on_side = |q: i64| (q * net.signum()).max(0);
            let quantity = on_side(a.left()).min(on_side(net + a.open()));
            if quantity == 0 {
                return Due::Covered;
            }
            Due::Send {
                quantity,
                anew: false,
            }
        }
        _ => Due::Send {
            quantity: net.abs(),
            anew: true,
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
    /// The stop was edited or replaced while this exit was being decided:
    /// nothing was sent, the next tick decides on the new stop.
    Stale,
}
