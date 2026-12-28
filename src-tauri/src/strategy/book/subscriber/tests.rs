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
        quantity: 10,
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
        quantity: 10,
        filled_quantity: 10,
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
