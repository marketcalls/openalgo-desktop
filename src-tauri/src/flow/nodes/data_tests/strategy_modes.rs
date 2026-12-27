//! The Strategy P&L node over the app's own strategy book, where an exit
//! acts on its figures with real money: it reads the mode OpenAlgo is in
//! (web `test/test_strategy_book_modes.py`), and a position that was closed
//! is not open any more (web `test/test_strategy_book_leg_ends.py`).

use super::app::ctx;
use super::support::run;
use crate::agent::tools::testkit::Kit;
use crate::brokers::types::{Position, Quote};
use crate::events::{Event, Mode, OrderMeta, OrderUpdate};
use crate::services::order_service::{self, Route};
use crate::services::ui_order_service;
use serde_json::{json, Value};
use std::time::Duration;

/// The workflow the node runs in: its orders carry this name.
const WORKFLOW: &str = "Golden Flow";

fn position(quantity: i32, ltp: f64) -> Position {
    Position {
        symbol: "SBIN".into(),
        exchange: "NSE".into(),
        product: "MIS".into(),
        quantity,
        average_price_basis: None,
        overnight_quantity: 0,
        average_price: 500.0,
        ltp,
        pnl: 0.0,
        realized_pnl: 0.0,
        unrealized_pnl: 0.0,
        buy_quantity: quantity.max(0),
        buy_value: 0.0,
        sell_quantity: 0,
        sell_value: 0.0,
    }
}

fn placed(mode: Mode, orderid: &str, strategy: &str) -> Event {
    Event::OrderPlaced {
        meta: OrderMeta {
            mode,
            api_type: "placeorder".into(),
            request_data: json!({}),
            response_data: json!({}),
        },
        strategy: strategy.into(),
        symbol: "SBIN".into(),
        exchange: "NSE".into(),
        action: "BUY".into(),
        quantity: 1,
        pricetype: "MARKET".into(),
        product: "MIS".into(),
        orderid: orderid.into(),
    }
}

fn filled(mode: Mode, orderid: &str, action: &str, quantity: i64, price: f64) -> Event {
    Event::OrderUpdate(OrderUpdate {
        mode: mode.as_str().into(),
        orderid: orderid.into(),
        action: action.into(),
        order_status: "complete".into(),
        quantity,
        filled_quantity: quantity,
        average_price: price,
        ..Default::default()
    })
}

/// One filled order, as the two events OpenAlgo publishes for it.
fn trade(kit: &Kit, mode: Mode, orderid: &str, action: &str, quantity: i64, price: f64) {
    let bus = &kit.app().bus;
    bus.publish(placed(mode, orderid, WORKFLOW));
    bus.publish(filled(mode, orderid, action, quantity, price));
}

async fn figures(kit: &Kit) -> Value {
    let out = run(&ctx(kit), "strategyPnl", json!({})).await;
    out.value().cloned().unwrap_or(Value::Null)
}

/// Wait until the book has handled everything published so far: it takes
/// its events in order, and an order of another strategy goes last.
async fn settled(kit: &Kit) {
    let marker = format!("marker-{}", uuid::Uuid::new_v4());
    kit.app().bus.publish(placed(Mode::Live, &marker, "Marker"));
    for _ in 0..1000 {
        let found: bool = kit
            .app()
            .sqlite
            .conn()
            .unwrap()
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM strategy_order_tags WHERE orderid = ?1)",
                [&marker],
                |r| r.get(0),
            )
            .unwrap();
        if found {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("the strategy book did not take the events");
}

/// Web `test_a_sandbox_fill_never_reaches_a_live_reader` and
/// `test_each_reader_reads_only_its_own_mode`: a workflow tried in the
/// sandbox and then run Live keeps two books.
#[tokio::test]
async fn a_workflow_reads_only_the_mode_openalgo_is_in() {
    let kit = Kit::new();
    kit.analyzer(false);
    *kit.mock.positions.lock() = Some(Ok(vec![position(10, 610.0)]));
    trade(&kit, Mode::Analyze, "26100900000001", "BUY", 100, 500.0);
    trade(&kit, Mode::Live, "261009000000001", "BUY", 10, 600.0);
    settled(&kit).await;

    let live = figures(&kit).await;
    assert_eq!(live["open_quantity"], 10.0, "{live}");
    assert_eq!(live["legs"][0]["average_price"], 600.0);
    assert_eq!(live["total"], 100.0);

    kit.analyzer(true);
    let sandbox = figures(&kit).await;
    assert_eq!(sandbox["open_quantity"], 100.0, "{sandbox}");
}

/// Web `test_close_on_the_positions_page_ends_the_leg_in_live`.
#[tokio::test]
async fn close_on_the_positions_page_ends_the_leg_in_live() {
    let kit = Kit::new();
    kit.analyzer(false);
    *kit.mock.positions.lock() = Some(Ok(vec![position(100, 510.0)]));
    trade(&kit, Mode::Live, "1", "BUY", 100, 500.0);
    kit.mock.order_ids.lock().push_back(Ok("2".into()));

    let reply = ui_order_service::close_position(kit.app(), "SBIN", "NSE", "MIS").await;
    assert_eq!(reply.status, 200, "{}", reply.body);
    kit.app()
        .bus
        .publish(filled(Mode::Live, "2", "SELL", 100, 510.0));
    settled(&kit).await;

    let left = figures(&kit).await;
    assert_eq!(left["open_quantity"], 0.0, "{left}");
    assert_eq!(left["realized"], 1000.0);
}

/// Web `test_close_on_the_positions_page_ends_the_leg_in_the_sandbox`, and
/// the same for Close All and for the close a Flow node sends.
#[tokio::test]
async fn a_sandbox_close_ends_the_leg_however_it_is_sent() {
    for close in ["page", "all", "flow"] {
        let kit = Kit::new();
        kit.analyzer(true);
        let quote = |ltp: f64| Quote {
            symbol: "SBIN".into(),
            exchange: "NSE".into(),
            ltp,
            ..Default::default()
        };
        kit.mock.set_quote(quote(500.0));
        let order = json!({
            "strategy": WORKFLOW, "symbol": "SBIN", "exchange": "NSE", "action": "BUY",
            "product": "MIS", "pricetype": "MARKET", "quantity": 100, "price": 0.0,
            "trigger_price": 0.0, "disclosed_quantity": 0,
        });
        let reply = order_service::place_order(kit.app(), &order, Route::INTERNAL).await;
        assert_eq!(reply.status, 200, "{}", reply.body);
        settled(&kit).await;
        assert_eq!(figures(&kit).await["open_quantity"], 100.0);

        kit.mock.set_quote(quote(510.0));
        let app = kit.app();
        let reply = match close {
            "page" => ui_order_service::close_position(app, "SBIN", "NSE", "MIS").await,
            "all" => order_service::close_position(app, &json!({}), Route::INTERNAL).await,
            _ => {
                let one = json!({"strategy": "Another flow", "symbol": "SBIN",
                    "exchange": "NSE", "product": "MIS"});
                order_service::close_one_position(app, &one, Route::INTERNAL).await
            }
        };
        assert_eq!(reply.status, 200, "{}", reply.body);
        settled(&kit).await;

        let left = figures(&kit).await;
        assert_eq!(left["open_quantity"], 0.0, "{close}: {left}");
        assert_eq!(left["today_realized"], left["realized"], "{close}: {left}");
        assert_ne!(left["realized"], 0.0, "{close}: {left}");
    }
}

/// Web `test_an_intraday_leg_is_flat_from_the_next_day_on`: the broker
/// squares it off with no order of the strategy's.
#[tokio::test]
async fn an_intraday_leg_is_flat_from_the_next_day_on() {
    let kit = Kit::new();
    kit.analyzer(false);
    trade(&kit, Mode::Live, "1", "BUY", 100, 500.0);
    settled(&kit).await;
    assert_eq!(figures(&kit).await["open_quantity"], 100.0);

    kit.t.clock.advance(chrono::Duration::days(3));
    let monday = figures(&kit).await;
    assert_eq!(monday["open_quantity"], 0.0, "{monday}");
    assert_eq!(monday["unpriced_legs"], 0);
}
