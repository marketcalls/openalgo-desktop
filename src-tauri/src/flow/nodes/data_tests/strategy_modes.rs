//! The Strategy P&L node over the app's own strategy book, where an exit
//! acts on its figures with real money: it reads the mode OpenAlgo is in
//! (web `test/test_strategy_book_modes.py`), and a position that was closed
//! is not open any more (web `test/test_strategy_book_leg_ends.py`).

use super::app::ctx;
use super::support::run;
use crate::agent::tools::testkit::Kit;
use crate::brokers::types::{Position, Quote};
use crate::events::{ClosingOrder, Event, Mode, OrderMeta, OrderUpdate};
use crate::services::broker_auth_service::BrokerAuthService;
use crate::services::order_service::{self, Route};
use crate::services::ui_order_service;
use crate::state::{AppState, BrokerSession};
use crate::strategy::book::SCALPING_EXIT;
use crate::strategy::RunMode;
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
        quantity: 1.into(),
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
        quantity: quantity.into(),
        filled_quantity: quantity.into(),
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

    let reply = ui_order_service::close_position(kit.app(), "SBIN", "NSE", "MIS", None).await;
    assert_eq!(reply.status, 200, "{}", reply.body);
    kit.app()
        .bus
        .publish(filled(Mode::Live, "2", "SELL", 100, 510.0));
    settled(&kit).await;

    let left = figures(&kit).await;
    assert_eq!(left["open_quantity"], 0.0, "{left}");
    assert_eq!(left["realized"], 1000.0);
}

/// Buy 100 for the workflow in the sandbox, `close` them ten rupees higher,
/// and answer what the node then says.
async fn after_a_sandbox_close<F, R>(close: F) -> Value
where
    F: FnOnce(std::sync::Arc<AppState>) -> R,
    R: std::future::Future<Output = crate::services::core::Reply>,
{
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
    let reply = close(kit.app().clone()).await;
    assert_eq!(reply.status, 200, "{}", reply.body);
    settled(&kit).await;
    figures(&kit).await
}

fn assert_closed(left: &Value) {
    assert_eq!(left["open_quantity"], 0.0, "{left}");
    assert_eq!(left["today_realized"], left["realized"], "{left}");
    assert_ne!(left["realized"], 0.0, "{left}");
}

/// Web `test_close_on_the_positions_page_ends_the_leg_in_the_sandbox`.
#[tokio::test]
async fn close_on_the_positions_page_ends_the_leg_in_the_sandbox() {
    let left = after_a_sandbox_close(|app| async move {
        ui_order_service::close_position(&app, "SBIN", "NSE", "MIS", Some(RunMode::Sandbox)).await
    });
    assert_closed(&left.await);
}

/// Web `test_closing_every_sandbox_position_ends_the_leg`: a square-off order is
/// named by nobody.
#[tokio::test]
async fn close_all_ends_the_leg_in_the_sandbox() {
    let left = after_a_sandbox_close(|app| async move {
        ui_order_service::close_all_positions(&app, Some(RunMode::Sandbox)).await
    });
    assert_closed(&left.await);
}

/// The Close Positions node of another workflow closes this one's shares.
#[tokio::test]
async fn a_flow_that_closes_a_position_ends_every_strategys_leg() {
    let left = after_a_sandbox_close(|app| async move {
        let one = json!({"strategy": "Another flow", "symbol": "SBIN",
            "exchange": "NSE", "product": "MIS"});
        order_service::close_one_position(&app, &one, Route::INTERNAL).await
    });
    assert_closed(&left.await);
}

/// The scalping terminal sends a large exit in parts, and says which orders
/// they were after the last one. The book takes them for the close they are,
/// in either mode and whether they filled before that or after, and the
/// share of a part that was refused stays open.
#[tokio::test]
async fn an_exit_of_the_terminal_in_parts_ends_the_leg_when_all_have_filled() {
    for (mode, filled_first) in [(Mode::Live, false), (Mode::Analyze, true)] {
        for (second, left_open, realized) in [("3", 0.0, 800.0), ("", 40.0, 600.0)] {
            let kit = Kit::new();
            kit.analyzer(mode == Mode::Analyze);
            *kit.mock.positions.lock() = Some(Ok(Vec::new()));
            trade(&kit, mode, "1", "BUY", 100, 500.0);
            let bus = &kit.app().bus;
            let sent = [("2", 60_i32, 510.0), (second, 40, 505.0)];
            let accepted = || sent.iter().filter(|(orderid, ..)| !orderid.is_empty());
            let fill_all = || {
                for (orderid, quantity, price) in accepted() {
                    bus.publish(filled(mode, orderid, "SELL", i64::from(*quantity), *price));
                }
            };
            for (orderid, ..) in accepted() {
                bus.publish(placed(mode, orderid, SCALPING_EXIT));
            }
            if filled_first {
                fill_all();
            }
            let orders = sent.map(|(orderid, quantity, _)| ClosingOrder {
                orderid: orderid.into(),
                quantity: f64::from(quantity),
            });
            bus.publish(Event::PositionClosing {
                mode,
                placed_by: SCALPING_EXIT.into(),
                symbol: "SBIN".into(),
                exchange: "NSE".into(),
                product: "MIS".into(),
                orders: orders.into(),
            });
            if !filled_first {
                settled(&kit).await;
                assert_eq!(figures(&kit).await["open_quantity"], 100.0);
                fill_all();
            }
            settled(&kit).await;
            let left = figures(&kit).await;
            assert_eq!(left["open_quantity"], left_open, "{mode:?}: {left}");
            assert_eq!(left["realized"], realized, "{mode:?}: {left}");
        }
    }
}

/// Web `test_an_intraday_leg_ends_with_its_day_except_on_a_crypto_venue`: the broker
/// squares it off with no order of the strategy's.
#[tokio::test]
async fn an_intraday_leg_is_flat_from_the_next_day_on() {
    let kit = Kit::new();
    kit.analyzer(false);
    *kit.mock.positions.lock() = Some(Ok(Vec::new()));
    trade(&kit, Mode::Live, "1", "BUY", 100, 500.0);
    settled(&kit).await;
    assert_eq!(figures(&kit).await["open_quantity"], 100.0);

    kit.t.clock.advance(chrono::Duration::days(3));
    // Friday's broker session ended, so the trader has signed in again.
    let session = BrokerSession {
        broker_id: "zerodha".into(),
        auth_token: "mock-access-token".into(),
        feed_token: None,
        user_id: "AB1234".into(),
        user_name: None,
        authenticated_at: kit.app().now(),
    };
    BrokerAuthService::persist(kit.app(), &session).unwrap();
    let monday = figures(&kit).await;
    assert_eq!(monday["open_quantity"], 0.0, "{monday}");
    assert_eq!(monday["unpriced_legs"], 0);
}

/// IIFL Capital reports a trade as "complete" with the size of that trade.
/// It is no more than a part of the exit (web `fill_only`).
#[tokio::test]
async fn a_trade_reported_as_complete_is_a_part_of_its_order() {
    let kit = Kit::new();
    kit.analyzer(false);
    *kit.mock.positions.lock() = Some(Ok(vec![position(60, 510.0)]));
    trade(&kit, Mode::Live, "1", "BUY", 100, 500.0);
    let bus = &kit.app().bus;
    bus.publish(Event::PositionClosing {
        mode: Mode::Live,
        placed_by: SCALPING_EXIT.into(),
        symbol: "SBIN".into(),
        exchange: "NSE".into(),
        product: "MIS".into(),
        orders: vec![ClosingOrder {
            orderid: "2".into(),
            quantity: 0.0,
        }],
    });
    let Event::OrderUpdate(mut one_trade) = filled(Mode::Live, "2", "SELL", 40, 510.0) else {
        unreachable!("a fill is an order update")
    };
    one_trade.fill_only = true;
    bus.publish(Event::OrderUpdate(one_trade));
    settled(&kit).await;
    assert_eq!(figures(&kit).await["open_quantity"], 60.0);

    bus.publish(filled(Mode::Live, "2", "SELL", 100, 510.0));
    settled(&kit).await;
    assert_eq!(figures(&kit).await["open_quantity"], 0.0);
}

/// Web `test_the_reset_on_the_sandbox_page_clears_the_sandbox_legs`.
#[tokio::test]
async fn a_reset_of_the_sandbox_leaves_the_live_position() {
    let kit = Kit::new();
    kit.analyzer(true);
    *kit.mock.positions.lock() = Some(Ok(vec![position(10, 610.0)]));
    trade(&kit, Mode::Analyze, "26100900000001", "BUY", 100, 500.0);
    trade(&kit, Mode::Live, "261009000000001", "BUY", 10, 600.0);
    settled(&kit).await;
    assert_eq!(figures(&kit).await["open_quantity"], 100.0);

    kit.app().sandbox.reset().await.unwrap();
    settled(&kit).await;
    let sandbox = figures(&kit).await;
    assert_eq!(sandbox["legs"], json!([]), "{sandbox}");
    kit.analyzer(false);
    assert_eq!(figures(&kit).await["open_quantity"], 10.0);
}
