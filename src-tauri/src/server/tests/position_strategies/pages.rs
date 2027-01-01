//! What is held from OpenAlgo's own pages: they are named, they count as
//! one holder, and what they closed on an earlier day is not in today's
//! answer (web openalgo#2972 as it was merged, 522b777f5).

use super::*;
use crate::sandbox::{GttRequest, Tick};
use rust_decimal::Decimal;

const FUTURE: &str = "NIFTY26JAN27FUT";

/// One filled Live order for a contract that is carried overnight. A
/// negative quantity sells.
pub(super) fn carry(page: &Page, orderid: &str, strategy: &str, quantity: f64, price: f64) {
    let book = &page.h.ctx().strategy.book;
    let order = BookOrder {
        orderid,
        mode: RunMode::Live,
        user_id: USER,
        strategy,
        symbol: FUTURE,
        exchange: "NFO",
        product: "NRML",
    };
    book.record_order(&order).unwrap();
    let fill = BookFill {
        orderid,
        mode: RunMode::Live,
        filled_quantity: quantity.abs(),
        average_price: price,
        action: if quantity < 0.0 { "SELL" } else { "BUY" },
        completes_order: true,
    };
    book.apply_fill(&fill).unwrap();
}

/// Trade on the day before the one the trader is signed in on.
fn yesterday(page: &Page, trade: impl FnOnce()) {
    let clock = &page.h.t.clock;
    clock.set(ist(2026, 10, 4, 10, 0));
    trade();
    clock.set(ist(2026, 10, 5, 10, 0));
}

/// The name, whether it is a page, the quantity and the price of each leg.
pub(super) fn held_by(answer: &Value) -> Vec<(String, bool, f64, f64)> {
    let legs = answer["legs"].as_array().expect("legs");
    legs.iter()
        .map(|leg| {
            (
                leg["name"].as_str().unwrap().to_string(),
                leg["manual"] == true,
                leg["quantity"].as_f64().unwrap(),
                leg["average_price"].as_f64().unwrap_or(f64::NAN),
            )
        })
        .collect()
}

/// The answer once the strategy book has taken in an order of `name`.
async fn once_held_by(page: &Page, name: &str) -> Value {
    let mut answer = Value::Null;
    // Up to ten seconds: a commit has taken two on a busy CI runner.
    for _ in 0..1_000 {
        (_, answer) = page.held("?mode=sandbox").await;
        if held_by(&answer).iter().any(|(holder, ..)| holder == name) {
            return answer;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("nothing is held by {name}: {answer}");
}

/// The review's example: Charts bought 75 at 100 and the scalping terminal
/// sold them at 110, a day before a strategy bought 75 at 105. Their 750
/// showed beside the strategy as if it had been made today.
#[tokio::test]
async fn what_the_pages_closed_on_an_earlier_day_is_not_in_todays_answer() {
    let page = Page::new().await;
    yesterday(&page, || {
        carry(&page, "1", "chart-trading", 75.0, 100.0);
        carry(&page, "2", "Scalping", -75.0, 110.0);
    });
    carry(&page, "3", "ORB", 75.0, 105.0);

    let (_, answer) = page.held("?mode=live").await;
    let orb = ("ORB".to_string(), false, 75.0, 105.0);
    assert_eq!(held_by(&answer), [orb], "{answer}");
}

/// Web `test_an_order_from_one_of_openalgos_pages_is_named_after_the_page`.
#[tokio::test]
async fn an_order_from_one_of_openalgos_pages_is_named_after_the_page() {
    let page = Page::new().await;
    let pages = [
        ("calendar_arbitrage", "Calendar Arbitrage"),
        ("chart-trading", "Charts"),
        ("GTT", "GTT"),
        ("GTT Modify", "GTT"),
        ("Holdings", "Holdings"),
        ("OptionChain", "Option Chain"),
        ("Scalping", "Scalping"),
        ("UI Exit Position", "Positions"),
        ("(no strategy)", "OpenAlgo"),
    ];
    for (n, (tag, _)) in pages.iter().enumerate() {
        carry(&page, &n.to_string(), tag, 10.0, 500.0);
    }
    let (_, answer) = page.held("?mode=live").await;
    let wanted = pages.map(|(_, name)| (name.to_string(), true, 10.0, 500.0));
    assert_eq!(held_by(&answer), wanted, "{answer}");
}

/// Web `test_an_order_without_a_strategy_is_booked_as_openalgos`: it is not
/// a trade made in the broker's own app.
#[tokio::test]
async fn an_order_without_a_strategy_is_openalgos_own() {
    let page = Page::new().await;
    let order = json!({
        "strategy": "  ", "symbol": "SBIN", "exchange": "NSE", "action": "BUY",
        "product": "CNC", "pricetype": "MARKET", "quantity": 7, "price": 0.0,
        "trigger_price": 0.0, "disclosed_quantity": 0,
    });
    let bought = order_service::place_order(page.h.ctx(), &order, Route::INTERNAL).await;
    assert_eq!(bought.status, 200, "{}", bought.body);
    let answer = once_held_by(&page, "OpenAlgo").await;
    let own = ("OpenAlgo".to_string(), true, 7.0, 510.0);
    assert!(held_by(&answer).contains(&own), "{answer}");
}

/// Web `test_a_trigger_says_whose_order_it_placed` and
/// `test_the_order_a_sandbox_gtt_placed_belongs_to_who_placed_the_gtt`: the
/// order of a triggered GTT belonged to nobody.
#[tokio::test]
async fn the_order_of_a_triggered_sandbox_gtt_belongs_to_who_placed_the_gtt() {
    for (strategy, name, is_page) in [("Dip buyer", "Dip buyer", false), ("", "GTT", true)] {
        let page = Page::new().await;
        let sandbox = &page.h.ctx().sandbox;
        let gtt = GttRequest {
            trigger_type: "SINGLE".into(),
            symbol: "SBIN".into(),
            exchange: "NSE".into(),
            action: "BUY".into(),
            product: "CNC".into(),
            quantity: 10.into(),
            pricetype: "LIMIT".into(),
            price: Some(Decimal::from(505)),
            triggerprice_sl: Some(Decimal::from(505)),
            strategy: Some(strategy.into()),
            ..GttRequest::default()
        };
        sandbox.place_gtt(gtt).await.unwrap();
        page.h.mock.set_quote(Quote {
            symbol: "SBIN".into(),
            exchange: "NSE".into(),
            ltp: 504.0,
            ..Default::default()
        });
        let price = Tick::new("SBIN", "NSE", Decimal::from(504));
        let (_, triggered) = sandbox.on_tick(price).await.unwrap();
        assert_eq!(triggered, 1);

        let answer = once_held_by(&page, name).await;
        let bought = (name.to_string(), is_page, 10.0, 504.0);
        assert!(held_by(&answer).contains(&bought), "{answer}");
    }
}
