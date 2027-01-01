//! Whose an order is, by the event that announces it (web
//! `test/test_strategy_book_modes.py`).

use super::super::tests::Kit;
use super::*;
use crate::events::{ClosingOrder, GttKind, TriggeredOrder};
use serde_json::json;

const MODES: [Mode; 2] = [Mode::Live, Mode::Analyze];

fn heard() -> (StrategyBookSubscriber, Kit) {
    let kit = Kit::new();
    let book = StrategyBook::new(kit.db.clone(), kit.clock.clone(), (3, 0));
    (StrategyBookSubscriber::new(Arc::new(book)), kit)
}

fn meta(mode: Mode, response_data: Value) -> OrderMeta {
    OrderMeta {
        mode,
        api_type: "placeorder".into(),
        request_data: json!({}),
        response_data,
    }
}

fn placed(mode: Mode, orderid: &str, strategy: &str) -> Event {
    Event::OrderPlaced {
        meta: meta(mode, json!({})),
        strategy: strategy.into(),
        symbol: "SBIN".into(),
        exchange: "NSE".into(),
        action: "BUY".into(),
        quantity: 10.into(),
        pricetype: "MARKET".into(),
        product: "CNC".into(),
        orderid: orderid.into(),
    }
}

fn filled(mode: Mode, orderid: &str, action: &str) -> Event {
    Event::OrderUpdate(OrderUpdate {
        mode: mode.as_str().into(),
        orderid: orderid.into(),
        action: action.into(),
        order_status: "complete".into(),
        quantity: 10.into(),
        filled_quantity: 10.into(),
        average_price: 100.0,
        ..Default::default()
    })
}

fn triggered(order: Option<TriggeredOrder>) -> Event {
    Event::Gtt {
        kind: GttKind::Triggered,
        meta: meta(Mode::Analyze, json!({})),
        symbol: "SBIN".into(),
        exchange: "NSE".into(),
        trigger_id: "GTT-1".into(),
        triggered: order,
    }
}

/// Strategy, product, quantity and price of each leg in a mode.
fn legs(kit: &Kit, mode: Mode) -> Vec<(String, String, f64, f64)> {
    let legs = kit.book.own_legs(book_mode(mode)).into_iter();
    legs.map(|l| (l.strategy, l.product, l.quantity, l.average_price))
        .collect()
}

/// Web `test_an_order_without_a_strategy_is_booked_as_openalgos`: it is not a
/// trade made elsewhere.
#[test]
fn an_order_without_a_strategy_is_booked_as_openalgos() {
    for mode in MODES {
        for nameless in ["", "  "] {
            let (subscriber, kit) = heard();
            subscriber
                .handle_sync(&placed(mode, "1", nameless))
                .unwrap();
            subscriber.handle_sync(&filled(mode, "1", "BUY")).unwrap();
            let own = (NO_STRATEGY.to_string(), "CNC".to_string(), 10.0, 100.0);
            assert_eq!(legs(&kit, mode), [own], "{mode:?} {nameless:?}");
        }
    }
}

/// Web `test_the_legs_of_a_multi_leg_order_without_a_strategy_are_openalgos`.
#[test]
fn the_legs_of_a_multi_leg_order_without_a_strategy_are_openalgos() {
    let (subscriber, kit) = heard();
    let results = json!({"results": [
        {"symbol": "SBIN", "exchange": "NSE", "product": "MIS", "orderid": "L1"},
    ]});
    let batch = Event::MultiOrderCompleted {
        meta: meta(Mode::Live, results),
        underlying: "SBIN".into(),
        strategy: None,
        exchange: "NSE".into(),
        total: 1,
        successful_legs: 1,
        failed_legs: 0,
    };
    subscriber.handle_sync(&batch).unwrap();
    subscriber
        .handle_sync(&filled(Mode::Live, "L1", "BUY"))
        .unwrap();
    let own = (NO_STRATEGY.to_string(), "MIS".to_string(), 10.0, 100.0);
    assert_eq!(legs(&kit, Mode::Live), [own]);
}

/// Web `test_the_order_a_sandbox_gtt_placed_belongs_to_who_placed_the_gtt`,
/// with the fill first, as the sandbox reports it for a marketable order.
#[test]
fn the_order_a_sandbox_gtt_placed_belongs_to_who_placed_the_gtt() {
    for strategy in ["Breakout", "GTT"] {
        for fills_first in [false, true] {
            let (subscriber, kit) = heard();
            let trigger = triggered(Some(TriggeredOrder {
                orderid: "G1".into(),
                strategy: strategy.into(),
                product: "MIS".into(),
            }));
            let mut events = [trigger, filled(Mode::Analyze, "G1", "SELL")];
            if fills_first {
                events.reverse();
            }
            for event in &events {
                subscriber.handle_sync(event).unwrap();
            }
            let sold = (strategy.to_string(), "MIS".to_string(), -10.0, 100.0);
            assert_eq!(legs(&kit, Mode::Analyze), [sold], "{fills_first}");
            assert!(legs(&kit, Mode::Live).is_empty());
        }
    }
}

/// Web `test_a_gtt_that_placed_no_order_books_nothing`.
#[test]
fn a_gtt_that_placed_no_order_books_nothing() {
    let (subscriber, kit) = heard();
    subscriber.handle_sync(&triggered(None)).unwrap();
    subscriber
        .handle_sync(&filled(Mode::Analyze, "", "SELL"))
        .unwrap();
    assert!(legs(&kit, Mode::Analyze).is_empty());
}

/// The terminal's exit under its own name is nobody's trade until
/// `position.closing` says what it closes: an exit nobody named leaves the
/// strategies as they were, and never a position the other way round.
#[test]
fn an_exit_of_the_terminal_is_no_trade_of_its_own() {
    for mode in MODES {
        let (subscriber, kit) = heard();
        let exit = [
            placed(mode, "1", "ORB"),
            filled(mode, "1", "BUY"),
            placed(mode, "2", SCALPING_EXIT),
            filled(mode, "2", "SELL"),
        ];
        for event in &exit {
            subscriber.handle_sync(event).unwrap();
        }
        let orb =
            |quantity: f64, price: f64| [("ORB".to_string(), "CNC".to_string(), quantity, price)];
        assert_eq!(legs(&kit, mode), orb(10.0, 100.0));

        let closing = Event::PositionClosing {
            mode,
            placed_by: SCALPING_EXIT.into(),
            symbol: "SBIN".into(),
            exchange: "NSE".into(),
            product: "CNC".into(),
            orders: vec![ClosingOrder {
                orderid: "2".into(),
                quantity: 10.0,
            }],
        };
        subscriber.handle_sync(&closing).unwrap();
        assert_eq!(legs(&kit, mode), orb(0.0, 0.0), "{mode:?}");
    }
}

/// An event that never reaches the book is a position it does not know.
#[test]
fn the_book_hears_every_event_it_acts_on() {
    let (subscriber, _kit) = heard();
    let topics = subscriber.topics();
    for event in [
        placed(Mode::Live, "1", "A"),
        filled(Mode::Live, "1", "BUY"),
        triggered(None),
    ] {
        assert!(topics.contains(&event.topic()), "{:?}", event.topic());
    }
}

/// What the broker says of an order for 100: its status, what has filled so
/// far and the average price of that (0: not said).
fn said(mode: Mode, orderid: &str, action: &str, status: &str, filled: i64, average: f64) -> Event {
    Event::OrderUpdate(OrderUpdate {
        mode: mode.as_str().into(),
        orderid: orderid.into(),
        action: action.into(),
        order_status: status.into(),
        quantity: 100.into(),
        filled_quantity: filled.into(),
        average_price: average,
        ..Default::default()
    })
}

fn orb(quantity: f64, price: f64) -> Vec<(String, String, f64, f64)> {
    vec![("ORB".into(), "CNC".into(), quantity, price)]
}

/// An order that ended after part of it filled holds that part. The book
/// counted only "complete" and "partial", so it said that nothing was held.
#[test]
fn an_order_cut_short_is_booked_with_what_it_filled() {
    for mode in MODES {
        for ended in ["cancelled", "canceled", "Rejected"] {
            let (subscriber, kit) = heard();
            let hear = |event: Event| subscriber.handle_sync(&event).unwrap();
            hear(placed(mode, "1", "ORB"));
            hear(said(mode, "1", "BUY", ended, 40, 100.0));
            let what = format!("{mode:?} {ended}");
            assert_eq!(legs(&kit, mode), orb(40.0, 100.0), "{what}");
            // Told again, and told after a restart.
            hear(said(mode, "1", "BUY", ended, 40, 100.0));
            let again = StrategyBook::new(kit.db.clone(), kit.clock.clone(), (3, 0));
            StrategyBookSubscriber::new(Arc::new(again))
                .handle_sync(&said(mode, "1", "BUY", ended, 40, 100.0))
                .unwrap();
            assert_eq!(legs(&kit, mode), orb(40.0, 100.0), "{what}, told again");
            // It filled after all: only what is new is added.
            hear(said(mode, "1", "BUY", "complete", 100, 103.0));
            assert_eq!(
                legs(&kit, mode),
                orb(100.0, 103.0),
                "{what}, then all of it"
            );
        }
    }
}

/// Many brokers say "open" of an order that has filled in part.
#[test]
fn an_open_order_is_booked_as_it_fills_and_each_part_once() {
    for mode in MODES {
        let (subscriber, kit) = heard();
        let hear = |event: Event| subscriber.handle_sync(&event).unwrap();
        hear(placed(mode, "1", "ORB"));
        for status in ["open", "trigger pending", "pending"] {
            hear(said(mode, "1", "BUY", status, 0, 0.0));
            assert!(legs(&kit, mode).is_empty(), "{mode:?} {status}");
        }
        hear(said(mode, "1", "BUY", "open", 25, 100.0));
        assert_eq!(legs(&kit, mode), orb(25.0, 100.0), "{mode:?}");
        hear(said(mode, "1", "BUY", "partially filled", 40, 100.0));
        // An older word, late.
        hear(said(mode, "1", "BUY", "open", 25, 100.0));
        assert_eq!(legs(&kit, mode), orb(40.0, 100.0), "{mode:?}");
        hear(said(mode, "1", "BUY", "complete", 100, 100.0));
        assert_eq!(legs(&kit, mode), orb(100.0, 100.0), "{mode:?}");
    }
}

/// While the order works, a fill without a price waits for the word that has
/// one: booked at zero it would read as all profit.
#[test]
fn a_part_filled_order_without_a_price_waits_for_one() {
    let (subscriber, kit) = heard();
    let hear = |event: Event| subscriber.handle_sync(&event).unwrap();
    hear(placed(Mode::Live, "1", "ORB"));
    hear(said(Mode::Live, "1", "BUY", "open", 25, 0.0));
    assert!(legs(&kit, Mode::Live).is_empty());
    hear(said(Mode::Live, "1", "BUY", "open", 25, 100.0));
    assert_eq!(legs(&kit, Mode::Live), orb(25.0, 100.0));
}

/// The quantity ordered is never taken for the quantity filled, except of an
/// order that the broker calls complete.
#[test]
fn an_order_that_ended_unfilled_books_nothing() {
    for ended in ["cancelled", "rejected", "open"] {
        let (subscriber, kit) = heard();
        subscriber
            .handle_sync(&placed(Mode::Live, "1", "ORB"))
            .unwrap();
        subscriber
            .handle_sync(&said(Mode::Live, "1", "BUY", ended, 0, 0.0))
            .unwrap();
        assert!(legs(&kit, Mode::Live).is_empty(), "{ended}");
    }
}

/// A close of the whole position that was cancelled after 40 of its 100
/// leaves the strategy with 60.
#[test]
fn a_close_cut_short_ends_the_part_it_filled() {
    for mode in MODES {
        let (subscriber, kit) = heard();
        let hear = |event: Event| subscriber.handle_sync(&event).unwrap();
        hear(placed(mode, "1", "ORB"));
        hear(said(mode, "1", "BUY", "complete", 100, 100.0));
        hear(Event::PositionClosing {
            mode,
            placed_by: SCALPING_EXIT.into(),
            symbol: "SBIN".into(),
            exchange: "NSE".into(),
            product: "CNC".into(),
            orders: vec![ClosingOrder {
                orderid: "2".into(),
                quantity: 100.0,
            }],
        });
        for _ in 0..2 {
            hear(said(mode, "2", "SELL", "cancelled", 40, 110.0));
            assert_eq!(legs(&kit, mode), orb(60.0, 100.0), "{mode:?}");
        }
    }
}
