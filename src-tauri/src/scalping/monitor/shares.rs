//! What the strategy book is told of this monitor's orders.
//!
//! An order that closes all of a position is no trade of the terminal's own:
//! it ends what every strategy holds there, as Close on the Positions page
//! does (`Event::PositionClosing`). Such orders carry the name
//! `SCALPING_EXIT`, which the book takes for no trade: a large exit goes out
//! in parts, and which orders they are is known after the last one only. A
//! part that was refused, or has no number yet, keeps its share open. Every
//! other order is booked under `SCALPING_STRATEGY`, as it is placed.
//!
//! An order without an answer was never announced. Once the order reconciler
//! finds it in the order book it is told here, with what it filled.

use super::sending::{Sending, Sent};
use super::{
    ChildState, ExitAttempt, ExitChild, LegPosition, RiskMonitor, SCALPING_EXIT, SCALPING_STRATEGY,
};
use crate::events::{ClosingOrder, Event, Mode};
use crate::scalping::store::ExitLeg;
use crate::services::order_reconciler::BookSnapshot;
use crate::strategy::dispatch::RunMode;
use std::sync::Arc;

/// An order of the terminal as it stands in the order book.
#[derive(Debug, Clone, PartialEq)]
pub struct ReadOrder {
    pub mode: RunMode,
    pub symbol: String,
    pub exchange: String,
    pub product: String,
    pub order_id: String,
    /// `BUY` / `SELL`.
    pub action: String,
    pub quantity: i64,
    pub filled: i64,
    /// Nothing of it is open any more, and all of it filled.
    pub complete: bool,
    pub average_price: f64,
    /// It closes all of the position, and this much of that was left to other
    /// orders; none for a trade of the terminal's own.
    pub closes_beside: Option<i64>,
}

/// What the strategy book is told.
#[derive(Debug, Clone)]
pub enum ToBook {
    /// The orders of a close, for the bus: after their own `order.placed`.
    Closing(Box<Event>),
    /// An order that was read, for the book itself. It writes its database.
    Read(ReadOrder),
}

pub type ToBookSink = Arc<dyn Fn(ToBook) + Send + Sync>;

fn event_mode(leg: &ExitLeg) -> Mode {
    match super::run_mode(&leg.mode) {
        RunMode::Live => Mode::Live,
        RunMode::Sandbox => Mode::Analyze,
    }
}

fn closing(leg: &ExitLeg, orders: Vec<ClosingOrder>) -> ToBook {
    ToBook::Closing(Box::new(Event::PositionClosing {
        mode: event_mode(leg),
        placed_by: SCALPING_EXIT.to_string(),
        symbol: leg.symbol.clone(),
        exchange: leg.exchange.clone(),
        product: leg.product.clone(),
        orders,
    }))
}

fn order(orderid: String, quantity: i64) -> ClosingOrder {
    ClosingOrder {
        orderid,
        quantity: quantity as f64,
    }
}

impl Sending<'_> {
    /// The name the orders of this exit carry.
    pub(super) fn strategy(&self) -> &'static str {
        if self.whole {
            SCALPING_EXIT
        } else {
            SCALPING_STRATEGY
        }
    }

    /// What of the position is left to orders sent earlier that may still
    /// fill.
    fn left_to_others(&self, wanted: i64) -> i64 {
        let net = self.held.shown().unwrap_or_default();
        let known = self.known.as_ref().filter(|_| !self.anew);
        let open = known.map_or(0, |a| a.taking(net.signum()).map(ExitChild::open_qty).sum());
        open.min((net.abs() - wanted).max(0))
    }

    /// The orders of this exit, `planned` in these parts, of which `sent`
    /// went out; none when it is a trade or no order has a number.
    fn closing_orders(&self, planned: &[i64], sent: &Sent) -> Option<Vec<ClosingOrder>> {
        let earlier = Some(self.left_to_others(sent.wanted)).filter(|q| *q > 0);
        let mut orders: Vec<ClosingOrder> = earlier
            .map(|q| order(String::new(), q))
            .into_iter()
            .collect();
        orders.extend(planned.iter().enumerate().map(|(i, quantity)| {
            let number = sent.parts.get(i).and_then(|part| part.order_id.clone());
            order(number.unwrap_or_default(), *quantity)
        }));
        let named = orders.iter().any(|o| !o.orderid.is_empty());
        (self.whole && named).then_some(orders)
    }
}

impl RiskMonitor {
    /// Tell the strategy book here (set once, by the app).
    pub fn set_book_sink(&self, sink: ToBookSink) {
        let _ = self.book_sink.set(sink);
    }

    /// The orders of an exit were sent.
    pub(super) fn tell_closing(&self, s: &Sending<'_>, planned: &[i64], sent: &Sent) {
        if let Some(orders) = s.closing_orders(planned, sent) {
            self.tell_book(closing(s.leg, orders));
        }
    }

    /// An order of the page closes all of the position.
    pub(super) fn tell_closed_by(&self, leg: &ExitLeg, order_id: &str, quantity: i64) {
        self.tell_book(closing(leg, vec![order(order_id.to_string(), quantity)]));
    }

    fn tell_book(&self, what: ToBook) {
        if let Some(tell) = self.book_sink.get() {
            tell(what);
        }
    }

    /// The order at `i` of `a` was read in the order book: whose it is and
    /// what it filled, in case nothing else says it. What the strategy book
    /// has heard already adds nothing there.
    pub(super) async fn tell_read(
        &self,
        (leg, mode): (&ExitLeg, RunMode),
        a: &ExitAttempt,
        i: usize,
        book: &BookSnapshot,
    ) {
        let Some(c) = a.children.get(i) else {
            return;
        };
        let id = c.order_id.as_deref();
        let (Some(row), Some(tell)) = (id.and_then(|id| book.by_id(id)), self.book_sink.get())
        else {
            return;
        };
        let read = ReadOrder {
            mode,
            symbol: leg.symbol.clone(),
            exchange: leg.exchange.clone(),
            product: leg.product.clone(),
            order_id: row.order_id.clone(),
            action: c.action.clone(),
            quantity: c.qty,
            filled: c.filled,
            complete: c.state == ChildState::Filled,
            average_price: row.average_price,
            closes_beside: c.closes.then(|| a.beside(i)),
        };
        let tell = tell.clone();
        let told = tokio::task::spawn_blocking(move || tell(ToBook::Read(read))).await;
        if let Err(e) = told {
            tracing::error!("Strategy book: a scalping order could not be told: {}", e);
        }
    }

    /// Whether an exit of `quantity`, decided on the position `held` beside
    /// the orders `sent_before`, ends all of it, and with it what the
    /// strategies hold. Not when more may be held than the position book says
    /// (Samco's two lists, or a Buy of the page it does not show yet), nor when
    /// it holds a part back that no order is sure to close.
    pub(super) fn closes_all(
        &self,
        (leg, held): (&ExitLeg, LegPosition),
        sent_before: Option<&ExitAttempt>,
        quantity: i64,
    ) -> bool {
        let now = self.clock.now();
        let read = self.inner.lock().reads.says(leg, now);
        let uncertain =
            |at: LegPosition| matches!(at, LegPosition::Unreadable | LegPosition::AtLeast(_));
        let net = held.shown().unwrap_or_default();
        let left = sent_before.map_or(0, |a| {
            let added = a.unshown(net, now, |_| false).abs();
            added + a.may_stay_open(net, quantity + added, net.abs() - quantity)
        });
        left == 0 && !uncertain(held) && !read.is_some_and(uncertain)
    }
}

#[cfg(test)]
mod tests {
    use super::super::SentBy;
    use super::*;
    use crate::services::live_owner::LiveOwner;
    use chrono::{DateTime, Utc};

    fn sale(quantity: i64, filled: i64, state: ChildState) -> ExitChild {
        ExitChild {
            order_id: Some("1".into()),
            client_tag: None,
            action: "SELL".into(),
            qty: quantity,
            filled,
            state,
            placed_at: DateTime::<Utc>::UNIX_EPOCH,
            net_before: None,
            by: SentBy::Stop,
            change_refused: false,
            closes: true,
            levels: None,
        }
    }

    fn record(net0: i64, children: Vec<ExitChild>) -> ExitAttempt {
        ExitAttempt {
            children,
            ..ExitAttempt::new(net0, LiveOwner::default())
        }
    }

    /// Only an order for exactly what is left, with nothing else under way,
    /// closes all of a position.
    #[test]
    fn an_order_closes_all_when_nothing_is_left_beside_it() {
        let filled = sale(65, 65, ChildState::Filled);
        let working = sale(65, 0, ChildState::Working);
        let next = sale(65, 0, ChildState::Unconfirmed);
        assert!(record(65, Vec::new()).closed_by(&next));
        assert!(record(130, vec![filled.clone()]).closed_by(&next));
        for (net0, before) in [
            (130, Vec::new()),
            (0, Vec::new()),
            (-65, Vec::new()),
            (65, vec![filled]),
            (130, vec![working]),
        ] {
            assert!(
                !record(net0, before.clone()).closed_by(&next),
                "{net0} {before:?}"
            );
        }
        let unknown = ExitAttempt::on(LegPosition::Unreadable, LiveOwner::default());
        assert!(!unknown.closed_by(&next));
    }

    /// What an order leaves to others is told with it, so that it ends its own
    /// part of a share and no more.
    #[test]
    fn an_order_leaves_the_others_their_part() {
        let working = || sale(65, 0, ChildState::Working);
        let filled = || sale(65, 65, ChildState::Filled);
        assert_eq!(record(65, vec![filled()]).beside(0), 0);
        assert_eq!(record(130, vec![working(), filled()]).beside(1), 65);
        assert_eq!(record(130, vec![filled(), filled()]).beside(1), 0);
        let mut unknown = record(0, vec![working(), filled()]);
        unknown.net0_unknown = true;
        assert_eq!(unknown.beside(1), 65);
    }
}
