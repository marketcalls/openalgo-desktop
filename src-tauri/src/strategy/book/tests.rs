//! What the strategy book counts.
//!
//! The web's own tests of it are replayed call by call in
//! `services/position_strategies_service/tests/replay.rs`. Here are the
//! histories a trader meets, with figures worked out by the web's
//! `database/strategy_book_db.py` (522b777f5), and what only the desktop has:
//! a close sent as several orders.

mod upgrade;

use super::*;
use crate::clock::ManualClock;
use crate::events::ClosingOrder;

/// A book of its own, with a clock to move.
pub(super) struct Kit {
    pub book: StrategyBook,
    pub clock: Arc<ManualClock>,
    pub db: Arc<SqliteDb>,
    _dir: tempfile::TempDir,
}

impl Kit {
    pub fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let db = Arc::new(SqliteDb::new(&dir.path().join("openalgo.db")).unwrap());
        // Monday 21 December 2026, 10:00 IST.
        let ten = DateTime::parse_from_rfc3339("2026-12-21T10:00:00+05:30").unwrap();
        let clock = ManualClock::new(ten.with_timezone(&Utc));
        let book = StrategyBook::new(db.clone(), clock.clone(), (3, 0));
        Self {
            book,
            clock,
            db,
            _dir: dir,
        }
    }

    pub fn tag(&self, mode: RunMode, orderid: &str, strategy: &str, product: &str) {
        let order = BookOrder {
            orderid,
            mode,
            user_id: "trader",
            strategy,
            symbol: "SBIN",
            exchange: "NSE",
            product,
        };
        assert!(self.book.record_order(&order).unwrap());
        self.clock.advance(Duration::seconds(1));
    }

    pub fn fill(&self, mode: RunMode, orderid: &str, quantity: f64, price: f64, completes: bool) {
        let fill = BookFill {
            orderid,
            mode,
            filled_quantity: quantity.abs(),
            average_price: price,
            action: if quantity < 0.0 { "SELL" } else { "BUY" },
            completes_order: completes,
        };
        self.book.apply_fill(&fill).unwrap();
        self.clock.advance(Duration::seconds(1));
    }

    /// An order that filled at once. A negative quantity sells.
    fn trade(&self, mode: RunMode, orderid: &str, strategy: &str, quantity: f64, price: f64) {
        self.tag(mode, orderid, strategy, "MIS");
        self.fill(mode, orderid, quantity, price, true);
    }

    fn close(&self, mode: RunMode, product: &str, orders: &[(&str, f64)]) {
        let orders: Vec<ClosingOrder> = orders
            .iter()
            .map(|(orderid, quantity)| ClosingOrder {
                orderid: orderid.to_string(),
                quantity: *quantity,
            })
            .collect();
        let close = BookClose {
            mode,
            placed_by: "UI Exit Position",
            symbol: "SBIN",
            exchange: "NSE",
            product,
            orders: &orders,
        };
        assert!(self.book.record_close(&close).unwrap());
        self.clock.advance(Duration::seconds(1));
    }

    /// Quantity, average price and realized P&L of a strategy's only leg.
    fn leg(&self, mode: RunMode, strategy: &str) -> (f64, f64, f64) {
        let (legs, _) = self.book.counted_legs(mode, Some(strategy)).unwrap();
        let [leg] = &legs[..] else {
            panic!("{strategy} has {} legs in {mode:?}", legs.len());
        };
        let to4 = |figure: f64| (figure * 1e4).round() / 1e4;
        (leg.quantity, to4(leg.average_price), to4(leg.realized_pnl))
    }

    fn left(&self, strategy: &str) -> (f64, f64) {
        let (quantity, _, realized) = self.leg(RunMode::Live, strategy);
        (quantity, realized)
    }
}

const LIVE: RunMode = RunMode::Live;
const SANDBOX: RunMode = RunMode::Sandbox;

#[test]
fn a_close_ends_a_long_and_a_short_of_two_strategies_at_its_price() {
    let kit = Kit::new();
    kit.trade(LIVE, "1", "A", 75.0, 200.0);
    kit.trade(LIVE, "2", "B", -25.0, 210.0);
    kit.close(LIVE, "MIS", &[("3", 50.0)]);
    for _ in 0..2 {
        // Reported twice, it ends them once.
        kit.fill(LIVE, "3", -50.0, 205.0, true);
        assert_eq!(kit.left("A"), (0.0, 375.0));
        assert_eq!(kit.left("B"), (0.0, 125.0));
    }
}

#[test]
fn a_close_that_fills_in_parts_ends_the_only_holder_part_by_part() {
    let kit = Kit::new();
    kit.trade(LIVE, "1", "A", 100.0, 500.0);
    kit.close(LIVE, "MIS", &[("2", 100.0)]);
    kit.fill(LIVE, "2", -40.0, 510.0, false);
    assert_eq!(kit.leg(LIVE, "A"), (60.0, 500.0, 400.0));
    kit.fill(LIVE, "2", -100.0, 508.0, true);
    assert_eq!(kit.left("A"), (0.0, 800.0));
}

#[test]
fn a_close_of_delivery_shares_ends_what_was_bought_today() {
    let kit = Kit::new();
    kit.tag(LIVE, "1", "A", "CNC");
    kit.fill(LIVE, "1", 10.0, 100.0, true);
    kit.clock.advance(Duration::days(1));
    kit.tag(LIVE, "2", "A", "CNC");
    kit.fill(LIVE, "2", 5.0, 110.0, true);
    kit.close(LIVE, "CNC", &[("3", 5.0)]);
    kit.fill(LIVE, "3", -5.0, 112.0, true);
    assert_eq!(kit.leg(LIVE, "A"), (10.0, 103.3333, 43.3333));
}

#[test]
fn an_intraday_leg_is_flat_on_the_next_day_and_a_new_one_starts_afresh() {
    let kit = Kit::new();
    kit.trade(LIVE, "1", "A", 100.0, 500.0);
    kit.clock.advance(Duration::days(1));
    assert_eq!(kit.leg(LIVE, "A").0, 0.0);
    kit.trade(LIVE, "2", "A", 30.0, 505.0);
    let (quantity, price, _) = kit.leg(LIVE, "A");
    assert_eq!((quantity, price), (30.0, 505.0));
}

/// A sandbox id has the form some brokers use.
#[test]
fn one_order_id_in_both_modes_is_two_orders() {
    let kit = Kit::new();
    kit.trade(SANDBOX, "26122100000001", "A", 7.0, 10.0);
    kit.trade(LIVE, "26122100000001", "A", -3.0, 12.0);
    assert_eq!(kit.leg(LIVE, "A"), (-3.0, 12.0, 0.0));
    assert_eq!(kit.leg(SANDBOX, "A"), (7.0, 10.0, 0.0));
}

#[test]
fn a_close_that_fills_less_than_was_held_ends_the_leg_and_books_what_it_sold() {
    let kit = Kit::new();
    kit.trade(LIVE, "1", "A", 100.0, 500.0);
    kit.close(LIVE, "MIS", &[("2", 60.0)]);
    kit.fill(LIVE, "2", -60.0, 510.0, true);
    assert_eq!(kit.left("A"), (0.0, 600.0));
}

#[test]
fn a_close_shared_by_two_waits_for_the_whole_and_spares_what_was_bought_since() {
    let kit = Kit::new();
    kit.trade(LIVE, "1", "A", 50.0, 100.0);
    kit.trade(LIVE, "2", "B", 50.0, 110.0);
    kit.close(LIVE, "MIS", &[("3", 100.0)]);
    kit.fill(LIVE, "3", -30.0, 120.0, false);
    assert_eq!(kit.left("A"), (50.0, 0.0));
    assert_eq!(kit.left("B"), (50.0, 0.0));
    kit.trade(LIVE, "4", "A", 20.0, 130.0);
    kit.fill(LIVE, "3", -100.0, 120.0, true);
    assert_eq!(kit.leg(LIVE, "A"), (20.0, 108.5714, 571.4286));
    assert_eq!(kit.left("B"), (0.0, 500.0));
}

/// The scalping terminal sends a large exit in parts.
#[test]
fn a_close_in_parts_ends_two_strategies_together_and_a_refused_part_leaves_its_share() {
    let kit = Kit::new();
    kit.trade(LIVE, "1", "A", 60.0, 100.0);
    kit.trade(LIVE, "2", "B", 40.0, 110.0);
    kit.close(LIVE, "MIS", &[("3", 50.0), ("4", 30.0), ("5", 20.0)]);
    // Out of turn, as a broker may report them.
    kit.fill(LIVE, "5", -20.0, 120.0, true);
    assert_eq!(kit.left("A"), (48.0, 240.0));
    assert_eq!(kit.left("B"), (32.0, 80.0));
    kit.fill(LIVE, "3", -50.0, 120.0, true);
    // The third was refused: 30 of the position are still open.
    assert_eq!(kit.left("A"), (18.0, 840.0));
    assert_eq!(kit.left("B"), (12.0, 280.0));
}

/// The terminal goes on with an exit whose first order is still working: it
/// sends the rest, and says with an order without an id what it does not end.
#[test]
fn an_exit_that_is_continued_ends_each_part_once() {
    for first_filled_before in [false, true] {
        let kit = Kit::new();
        kit.trade(LIVE, "1", "A", 60.0, 100.0);
        kit.trade(LIVE, "2", "B", 40.0, 110.0);
        kit.close(LIVE, "MIS", &[("3", 50.0), ("", 50.0)]);
        if first_filled_before {
            kit.fill(LIVE, "3", -50.0, 120.0, true);
            kit.close(LIVE, "MIS", &[("4", 50.0)]);
        } else {
            kit.close(LIVE, "MIS", &[("", 50.0), ("4", 50.0)]);
            kit.fill(LIVE, "3", -50.0, 120.0, true);
        }
        assert_eq!(kit.left("A"), (30.0, 600.0));
        assert_eq!(kit.left("B"), (20.0, 200.0));
        kit.fill(LIVE, "4", -50.0, 120.0, true);
        assert_eq!(kit.left("A"), (0.0, 1200.0));
        assert_eq!(kit.left("B"), (0.0, 400.0));
    }
}

#[test]
fn the_shares_of_a_close_in_parts_add_up_to_what_was_held() {
    let kit = Kit::new();
    kit.trade(LIVE, "1", "A", 100.0, 500.0);
    // Thirds, which no binary fraction holds.
    let parts = [("2", 1.0), ("3", 1.0), ("4", 1.0)];
    kit.close(LIVE, "MIS", &parts);
    for (orderid, _) in parts {
        kit.fill(LIVE, orderid, -100.0 / 3.0, 510.0, true);
    }
    assert_eq!(kit.left("A"), (0.0, 1000.0));
}

/// A sandbox MARKET order fills before anything says that it was a close.
#[test]
fn a_fill_that_comes_before_its_close_ends_the_leg_once_the_close_is_known() {
    let kit = Kit::new();
    kit.trade(SANDBOX, "1", "A", 100.0, 500.0);
    kit.fill(SANDBOX, "2", -100.0, 510.0, true);
    assert_eq!(kit.leg(SANDBOX, "A").0, 100.0);
    kit.close(SANDBOX, "MIS", &[("2", 100.0)]);
    assert_eq!(kit.leg(SANDBOX, "A"), (0.0, 0.0, 1000.0));
    // The order's own event names it too, and changes nothing.
    kit.tag(SANDBOX, "2", "UI Exit Position", "MIS");
    kit.fill(SANDBOX, "2", -100.0, 510.0, true);
    let (legs, _) = kit.book.counted_legs(SANDBOX, None).unwrap();
    assert_eq!(legs.len(), 1, "{legs:?}");
}

#[test]
fn a_close_of_a_contract_that_is_not_named_whole_is_refused() {
    let kit = Kit::new();
    kit.trade(LIVE, "1", "A", 100.0, 500.0);
    let orders = [ClosingOrder {
        orderid: "2".into(),
        quantity: 100.0,
    }];
    let close = BookClose {
        mode: LIVE,
        placed_by: "UI Exit Position",
        symbol: "SBIN",
        exchange: "NSE",
        product: "",
        orders: &orders,
    };
    assert!(!kit.book.record_close(&close).unwrap());
    kit.fill(LIVE, "2", -100.0, 510.0, true);
    assert_eq!(kit.left("A"), (100.0, 0.0));
}

/// A broker can have one word for all that is carried (Nubra shows CNC): a
/// leg bought as NRML is in that row. Shares that are owned, an intraday
/// position and the sandbox's products are positions of their own.
#[test]
fn a_carried_derivative_is_one_position_under_either_word() {
    let told = |exchange, product, mode| position_contract("X", exchange, product, mode).2;
    for exchange in ["NFO", "BFO", "MCX", "CDS"] {
        assert_eq!(told(exchange, "CNC", LIVE), "NRML");
        assert_eq!(told(exchange, "NRML", LIVE), "NRML");
        assert_eq!(told(exchange, "MIS", LIVE), "MIS");
        assert_eq!(told(exchange, "CNC", SANDBOX), "CNC");
    }
    assert_eq!(told("NSE", "CNC", LIVE), "CNC");
    assert_eq!(told("CRYPTO", "MIS", LIVE), "", "a crypto venue has none");
}
