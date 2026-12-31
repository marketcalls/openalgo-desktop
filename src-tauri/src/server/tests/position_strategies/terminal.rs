//! A position that the scalping terminal closes, as the Positions page then
//! shows it. The terminal sends the orders of an exit under one name and
//! says after the last one which they were (`position.closing`); here its
//! two events stand for it.

use super::pages::{carry, held_by};
use super::*;
use crate::events::{ClosingOrder, Event, Mode, OrderMeta, OrderUpdate};
use crate::strategy::book::SCALPING_EXIT;

fn exit(orderid: &str) -> Event {
    Event::OrderPlaced {
        meta: OrderMeta {
            mode: Mode::Live,
            api_type: "placeorder".into(),
            request_data: json!({}),
            response_data: json!({}),
        },
        strategy: SCALPING_EXIT.into(),
        symbol: "NIFTY26JAN27FUT".into(),
        exchange: "NFO".into(),
        action: "SELL".into(),
        quantity: 75.into(),
        pricetype: "MARKET".into(),
        product: "NRML".into(),
        orderid: orderid.into(),
    }
}

fn sold(orderid: &str) -> Event {
    Event::OrderUpdate(OrderUpdate {
        mode: "live".into(),
        orderid: orderid.into(),
        action: "SELL".into(),
        order_status: "complete".into(),
        quantity: 75.into(),
        filled_quantity: 75.into(),
        average_price: 110.0,
        ..Default::default()
    })
}

/// The answer once `done` says so of it.
async fn once(page: &Page, done: impl Fn(&Value) -> bool) -> Value {
    // Up to ten seconds: a commit has taken two on a busy CI runner.
    for _ in 0..1_000 {
        let (_, answer) = page.held("?mode=live").await;
        if done(&answer) {
            return answer;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("the strategy book did not take the exit in");
}

/// A strategy bought 75 and the trader 75 from Charts; the terminal closes
/// all 150 in two orders. Nobody holds anything after that, no page has a
/// position the other way round, and the next day nobody is named.
#[tokio::test]
async fn a_position_the_terminal_closed_is_held_by_nobody() {
    let page = Page::new().await;
    carry(&page, "1", "ORB", 75.0, 100.0);
    carry(&page, "2", "chart-trading", 75.0, 104.0);
    let bus = &page.h.ctx().bus;
    let orders = ["3", "4"];
    // The first part fills before the last one is sent.
    for event in [exit("3"), sold("3"), exit("4")] {
        bus.publish(event);
    }
    bus.publish(Event::PositionClosing {
        mode: Mode::Live,
        placed_by: SCALPING_EXIT.into(),
        symbol: "NIFTY26JAN27FUT".into(),
        exchange: "NFO".into(),
        product: "NRML".into(),
        orders: orders
            .map(|orderid| ClosingOrder {
                orderid: orderid.into(),
                quantity: 75.0,
            })
            .into(),
    });
    bus.publish(sold("4"));

    let flat = |answer: &Value| held_by(answer).iter().all(|(_, _, held, _)| *held == 0.0);
    let answer = once(&page, flat).await;
    let made: Vec<(&str, f64)> = answer["legs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|leg| {
            let made = leg["today_realized_pnl"].as_f64().unwrap();
            (leg["name"].as_str().unwrap(), made)
        })
        .collect();
    assert_eq!(made, [("ORB", 750.0), ("Charts", 450.0)], "{answer}");

    page.h.t.clock.set(ist(2026, 10, 6, 10, 0));
    page.h.connect_broker();
    let (cookie, csrf) = page.h.session(true);
    let next_day = Page {
        cookie,
        csrf,
        h: page.h,
    };
    let (status, answer) = next_day.held("?mode=live").await;
    assert_eq!((status, &answer["legs"]), (StatusCode::OK, &json!([])));
}
