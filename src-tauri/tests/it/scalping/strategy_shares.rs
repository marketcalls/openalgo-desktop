//! What the strategies hold of a position the terminal closes. A stop, a
//! Close, F6 and a Sell of all of it end every strategy's share, once, as
//! Close on the Positions page does. They were booked as trades of the
//! terminal's own beside the shares, so a workflow's Strategy P&L went on
//! holding what was sold, and its own exit sold it again.

use super::closes::Page;
use super::every_way_out::{long_in_the_sandbox, sandbox_net, Way};
use super::*;
use openalgo_desktop_lib::brokers::mock::AfterSend;
use openalgo_desktop_lib::strategy::book::{BookFill, BookOrder as Order};

/// Who closes the position in a test.
#[derive(Clone, Copy, Debug)]
enum By {
    Stop,
    Close,
    CloseAll,
    /// The page's Sell key, for all of it.
    Sell,
    Outside(Way),
}

const EVERYONE: [By; 7] = [
    By::Stop,
    By::Close,
    By::CloseAll,
    By::Sell,
    By::Outside(Way::Row),
    By::Outside(Way::All),
    By::Outside(Way::Api),
];

impl By {
    async fn acts(self, p: &Page, shown: &str) {
        let (s, b) = match self {
            By::Stop => return p.price(94.0).await,
            By::Close => p.close(OPT, 65).await,
            By::CloseAll => p.close_all().await,
            By::Sell => p.post("/scalping/api/order", order("SELL")).await,
            By::Outside(way) => way.press(p, shown).await,
        };
        assert_eq!(s, StatusCode::OK, "{self:?}: {b}");
    }
}

fn order(action: &str) -> Value {
    json!({"symbol": OPT, "exchange": "NFO", "product": "MIS",
        "action": action, "quantity": 65, "lots": 1})
}

/// The strategies' shares of the mode's position, by the strategy book.
fn shares(p: &Page, mode: RunMode) -> Vec<(String, f64)> {
    let (legs, _) = p.h.ctx.strategy.book.counted_legs(mode, None).unwrap();
    let held = legs.into_iter().filter(|leg| leg.quantity != 0.0);
    held.map(|leg| (leg.strategy, leg.quantity)).collect()
}

/// The shares once the book has heard whose every order is, and its fill.
async fn shares_become(p: &Page, mode: RunMode, wanted: &[(&str, f64)]) {
    let own = |s: &[(&str, f64)]| -> Vec<(String, f64)> {
        s.iter().map(|(n, q)| (n.to_string(), *q)).collect()
    };
    let wanted = own(wanted);
    let done = || {
        let unheard = p.h.ctx.strategy.book.pending_fill_count().unwrap();
        unheard == 0 && shares(p, mode) == wanted
    };
    wait_for(done).await;
    let unheard = p.h.ctx.strategy.book.pending_fill_count().unwrap();
    assert_eq!(shares(p, mode), wanted);
    assert_eq!(unheard, 0, "a fill nobody claims");
}

/// The broker reports what a Live order has filled.
fn filled(p: &Page, orderid: &str, action: &str, quantity: i64) {
    let fill = BookFill {
        orderid,
        mode: RunMode::Live,
        filled_quantity: quantity as f64,
        average_price: 94.0,
        action,
        completes_order: true,
    };
    p.h.ctx.strategy.book.apply_fill(&fill).unwrap();
}

/// A workflow called RSI holds `quantity`, and so does the account.
fn held_by_a_workflow(p: &Page, quantity: i64) {
    p.holds(&[(OPT, quantity)]);
    let order = Order {
        orderid: "W1",
        mode: RunMode::Live,
        user_id: "trader",
        strategy: "RSI",
        symbol: OPT,
        exchange: "NFO",
        product: "MIS",
    };
    p.h.ctx.strategy.book.record_order(&order).unwrap();
    filled(p, "W1", "BUY", quantity);
}

/// Live: whoever of the terminal, or beside it, closes the position ends the
/// workflow's share of it.
#[tokio::test]
async fn whoever_closes_the_position_ends_the_workflows_share() {
    for by in EVERYONE {
        let p = Page::open().await;
        held_by_a_workflow(&p, 65);
        p.lists(&[OPT], "live");
        p.save_stop("live").await;
        by.acts(&p, "live").await;
        assert_eq!(p.sold(OPT), 65, "{by:?}");
        filled(&p, "MOCK-1", "SELL", 65);
        shares_become(&p, RunMode::Live, &[]).await;
        p.h.shutdown().await;
    }
}

/// The same in analyzer mode, where the sandbox reports its own fills.
#[tokio::test]
async fn whoever_closes_the_sandbox_position_ends_the_workflows_share() {
    for by in EVERYONE {
        let p = Page::open().await;
        p.h.analyze(true);
        let entry = json!({"strategy": "RSI", "symbol": OPT, "exchange": "NFO", "product": "MIS",
            "action": "BUY", "quantity": 65, "pricetype": "MARKET"});
        let (s, b) = p.h.post("/api/v1/placeorder", p.h.with_key(entry)).await;
        assert_eq!(s, StatusCode::OK, "{b}");
        shares_become(&p, RunMode::Sandbox, &[("RSI", 65.0)]).await;
        p.lists(&[OPT], "analyze");
        p.save_stop("analyze").await;
        by.acts(&p, "sandbox").await;
        assert_eq!(sandbox_net(&p).await, 0, "{by:?}");
        shares_become(&p, RunMode::Sandbox, &[]).await;
        p.h.shutdown().await;
    }
}

/// The stop has fired and Close is pressed on the Positions page before its
/// fill is known: the share ends once, and no strategy is short after it.
#[tokio::test]
async fn a_stop_and_a_close_end_the_share_once() {
    let p = Page::open().await;
    held_by_a_workflow(&p, 65);
    p.save_stop("live").await;
    p.price(94.0).await;
    for way in [Way::Row, Way::All, Way::Api] {
        way.press(&p, "live").await;
    }
    assert_eq!(p.sold(OPT), 65);
    filled(&p, "MOCK-1", "SELL", 65);
    filled(&p, "MOCK-1", "SELL", 65);
    shares_become(&p, RunMode::Live, &[]).await;

    // The next position is nobody's but its own strategy's.
    long_in_the_sandbox(&p).await;
    shares_become(&p, RunMode::Live, &[]).await;
}

/// A Close of a part, and a Sell of a part, are trades of the terminal's
/// own: the workflow still holds what it bought.
#[tokio::test]
async fn a_part_that_is_closed_is_the_terminals_own_trade() {
    for by in [By::Close, By::Sell] {
        let p = Page::open().await;
        held_by_a_workflow(&p, 130);
        by.acts(&p, "live").await;
        assert_eq!(p.sold(OPT), 65, "{by:?}");
        filled(&p, "MOCK-1", "SELL", 65);
        let both = [("RSI", 130.0), ("Scalping", -65.0)];
        shares_become(&p, RunMode::Live, &both).await;
        p.h.shutdown().await;
    }
}

/// A stop's exit in two orders of which the broker refused the second: the
/// workflow keeps the share the position keeps, and the next exit ends it.
#[tokio::test]
async fn a_refused_part_leaves_its_share_until_the_next_exit() {
    let f = freeze_chunk();
    let p = Page::open().await;
    held_by_a_workflow(&p, 2 * f);
    p.save_stop("live").await;
    p.answers(&[Ok("A1"), Err("No margin"), Ok("A2")]);
    p.price(94.0).await;
    filled(&p, "A1", "SELL", f);
    let half = f as f64;
    shares_become(&p, RunMode::Live, &[("RSI", half)]).await;

    p.order_book(&[("A1", "SELL", f, "complete")]);
    p.holds(&[(OPT, f)]);
    p.h.ctx.reconciler.pass().await;
    p.price_after(30, 93.0).await;
    assert_eq!(p.sold(OPT), 3 * f, "two of them, one refused");
    filled(&p, "A2", "SELL", f);
    shares_become(&p, RunMode::Live, &[]).await;
}

/// The broker did not answer an order of the terminal, and it is found in the
/// order book later: it is booked like one that was answered, and once,
/// also when the broker had reported its fill before.
#[tokio::test]
async fn an_order_found_later_is_booked_once() {
    for reported_before in [false, true] {
        for (by, before, after) in [
            (By::Stop, 65, vec![]),
            (By::Close, 65, vec![]),
            (By::Sell, 65, vec![]),
            (By::Sell, 130, vec![("RSI", 130.0), ("Scalping", -65.0)]),
        ] {
            let p = Page::open().await;
            held_by_a_workflow(&p, before);
            if before == 65 {
                p.save_stop("live").await;
            }
            let lost = (AfterSend::Dropped, "open");
            p.h.mock.after_send.lock().push_back(lost);
            match by {
                By::Stop => p.price(94.0).await,
                By::Close => drop(p.close(OPT, 65).await),
                _ => drop(p.post("/scalping/api/order", order("SELL")).await),
            }
            assert_eq!(p.sold(OPT), 65, "{by:?}");
            if reported_before {
                filled(&p, "MOCK-1", "SELL", 65);
            }
            p.order_book(&[("MOCK-1", "SELL", 65, "complete")]);
            p.h.ctx.reconciler.pass().await;
            shares_become(&p, RunMode::Live, &after).await;
            p.h.ctx.reconciler.pass().await;
            shares_become(&p, RunMode::Live, &after).await;
            p.h.shutdown().await;
        }
    }
}
