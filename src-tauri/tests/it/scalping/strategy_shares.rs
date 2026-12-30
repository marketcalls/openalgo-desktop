//! What the strategies hold of a position the terminal closes. A stop, a
//! Close, F6 and a Sell of all of it end every strategy's share, once, as
//! Close on the Positions page does. They were booked as trades of the
//! terminal's own beside the shares, so a workflow's Strategy P&L went on
//! holding what was sold, and its own exit sold it again.

use super::closes::Page;
use super::every_way_out::{long_in_the_sandbox, sandbox_net, Way, PUT};
use super::server_stop::holding;
use super::*;
use openalgo_desktop_lib::brokers::mock::AfterSend;
use openalgo_desktop_lib::strategy::book::{BookFill, BookOrder as Order, StrategyBook};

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
    /// Closes it, a Close by the row's `quantity`. What the trader is
    /// answered; none for the stop, which nobody pressed.
    async fn closes(self, p: &Page, shown: &str, quantity: i64) -> Option<(StatusCode, Value)> {
        Some(match self {
            By::Stop => {
                p.price(94.0).await;
                return None;
            }
            By::Close => p.close(OPT, quantity).await,
            By::CloseAll => p.close_all().await,
            By::Sell => p.post("/scalping/api/order", order("SELL")).await,
            By::Outside(way) => way.press(p, shown).await,
        })
    }

    async fn acts(self, p: &Page, shown: &str) {
        if let Some((s, b)) = self.closes(p, shown, 65).await {
            assert_eq!(s, StatusCode::OK, "{self:?}: {b}");
        }
    }
}

fn order(action: &str) -> Value {
    json!({"symbol": OPT, "exchange": "NFO", "product": "MIS",
        "action": action, "quantity": 65, "lots": 1})
}

/// The strategies' shares of the mode's position, by the strategy book.
fn shares(book: &StrategyBook, mode: RunMode) -> Vec<(String, f64)> {
    let (legs, _) = book.counted_legs(mode, None).unwrap();
    let held = legs.into_iter().filter(|leg| leg.quantity != 0.0);
    held.map(|leg| (leg.strategy, leg.quantity)).collect()
}

/// The shares once the book has heard whose every order is, and its fill.
pub(crate) async fn shares_in(book: &StrategyBook, mode: RunMode, wanted: &[(&str, f64)]) {
    let own = |s: &[(&str, f64)]| -> Vec<(String, f64)> {
        s.iter().map(|(n, q)| (n.to_string(), *q)).collect()
    };
    let wanted = own(wanted);
    let done = || book.pending_fill_count().unwrap() == 0 && shares(book, mode) == wanted;
    within(Duration::from_secs(5), done).await;
    assert_eq!(shares(book, mode), wanted);
    let unheard = book.pending_fill_count().unwrap();
    assert_eq!(unheard, 0, "a fill nobody claims");
}

async fn shares_become(p: &Page, mode: RunMode, wanted: &[(&str, f64)]) {
    shares_in(&p.h.ctx.strategy.book, mode, wanted).await;
}

/// The broker reports what a Live order has filled.
fn filled(p: &Page, orderid: &str, action: &str, quantity: i64) {
    reports(&p.h.ctx.strategy.book, orderid, action, quantity);
}

pub(crate) fn reports(book: &StrategyBook, orderid: &str, action: &str, quantity: i64) {
    let fill = BookFill {
        orderid,
        mode: RunMode::Live,
        filled_quantity: quantity as f64,
        average_price: 94.0,
        action,
        completes_order: true,
    };
    book.apply_fill(&fill).unwrap();
}

/// A workflow called RSI bought `quantity` of the option (its symbol and
/// product), Live.
pub(crate) fn a_workflow_bought(book: &StrategyBook, option: (&str, &str), quantity: i64) {
    let order = Order {
        orderid: "W1",
        mode: RunMode::Live,
        user_id: "trader",
        strategy: "RSI",
        symbol: option.0,
        exchange: "NFO",
        product: option.1,
    };
    book.record_order(&order).unwrap();
    reports(book, "W1", "BUY", quantity);
}

/// A workflow called RSI holds `quantity`, and so does the account.
fn held_by_a_workflow(p: &Page, quantity: i64) {
    p.holds(&[(OPT, quantity)]);
    a_workflow_bought(&p.h.ctx.strategy.book, (OPT, "MIS"), quantity);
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

/// Close All with a stop on one of two positions. The terminal closes that
/// one and ends the workflow's share of it. Close All names the order of the
/// other, and not the terminal's: remembered as a name alone, that one would
/// end no share.
#[tokio::test]
async fn close_all_names_its_own_orders_and_not_the_terminals() {
    let p = Page::open().await;
    a_workflow_bought(&p.h.ctx.strategy.book, (OPT, "MIS"), 65);
    p.holds(&[(OPT, 65), (PUT, 65)]);
    p.lists(&[OPT], "live");
    p.save_stop("live").await;
    let (s, b) = Way::All.press(&p, "live").await;
    assert_eq!(
        (s, p.sold(OPT), p.sold(PUT)),
        (StatusCode::OK, 65, 65),
        "{b}"
    );
    let sent = ["MOCK-1".to_string(), "MOCK-2".to_string()];
    let senders = || {
        let book = &p.h.ctx.strategy.book;
        let tags = book.tagged_orders(RunMode::Live, &sent).unwrap();
        let own = |id: &String| tags.get(id).map(|order| order.strategy.clone());
        sent.each_ref().map(own)
    };
    let wanted = ["Scalping exit", "AUTO_SQUARE_OFF"].map(|name| Some(name.to_string()));
    within(Duration::from_secs(5), || senders() == wanted).await;
    assert_eq!(senders(), wanted);
    filled(&p, "MOCK-1", "SELL", 65);
    filled(&p, "MOCK-2", "SELL", 65);
    shares_become(&p, RunMode::Live, &[]).await;
    p.h.shutdown().await;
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

/// What was held before the Sell key's order is not known, so an exit right
/// after it sends less than the position book shows, and no order explains the
/// rest: 65 may still be open, which the trader is told. The workflow keeps
/// its share until an exit closes all of it.
#[tokio::test]
async fn an_exit_that_holds_a_part_back_leaves_the_share_open() {
    for by in EVERYONE.into_iter().filter(|by| !matches!(by, By::Sell)) {
        let p = holding(195).await;
        held_by_a_workflow(&p, 195);
        p.lists(&[OPT], "live");
        let slow = p.hold_positions();
        p.order("SELL", 65).await;
        slow.release.notify_one();
        let sold = |id| (id, "SELL", 65, "complete");
        filled(&p, "MOCK-1", "SELL", 65);
        p.holds(&[(OPT, 130)]);
        p.pass(4, &[sold("MOCK-1")]).await;

        if let Some((s, b)) = by.closes(&p, "live", 130).await {
            assert!(!s.is_success() || b["status"] == "error", "{by:?}: {b}");
            let said = b["message"].as_str().unwrap_or_default();
            assert!(said.contains("65 was sent"), "{by:?}: {b}");
            assert!(said.contains("65 more may still be open"), "{by:?}: {b}");
        }
        assert_eq!(p.sold(OPT), 130, "{by:?}");
        filled(&p, "MOCK-2", "SELL", 65);
        let both = [("RSI", 195.0), ("Scalping", -130.0)];
        shares_become(&p, RunMode::Live, &both).await;

        p.holds(&[(OPT, 65)]);
        p.pass(1, &[sold("MOCK-1"), sold("MOCK-2")]).await;
        p.h.clock.advance(chrono::Duration::seconds(31));
        by.closes(&p, "live", 65).await;
        assert_eq!(p.sold(OPT), 195, "{by:?}");
        filled(&p, "MOCK-3", "SELL", 65);
        shares_become(&p, RunMode::Live, &[]).await;
        p.h.shutdown().await;
    }
}

/// 65 more were bought by key, and the position book does not show them yet:
/// an exit sends the 65 it shows, and as many stay open. The strategies hold
/// those between them, and not nothing.
#[tokio::test]
async fn an_exit_beside_a_buy_not_shown_yet_leaves_as_much_open() {
    for by in EVERYONE.into_iter().filter(|by| !matches!(by, By::Sell)) {
        let p = holding(65).await;
        held_by_a_workflow(&p, 65);
        p.lists(&[OPT], "live");
        p.order("BUY", 65).await;
        filled(&p, "MOCK-1", "BUY", 65);
        p.pass(1, &[("MOCK-1", "BUY", 65, "complete")]).await;
        by.closes(&p, "live", 65).await;
        assert_eq!(p.sold(OPT), 0, "{by:?}: 65 bought, 65 sold");
        filled(&p, "MOCK-2", "SELL", 65);
        shares_become(&p, RunMode::Live, &[("RSI", 65.0)]).await;
        p.h.shutdown().await;
    }
}

/// 65 of 195 were sold by key and the position book shows it, but OpenAlgo has
/// not seen that fill in the order book: an exit sends 65, as the order may
/// still sell its own, and 65 stay open. The workflow keeps its share.
#[tokio::test]
async fn an_exit_before_a_fill_was_seen_leaves_the_share_open() {
    for by in EVERYONE.into_iter().filter(|by| !matches!(by, By::Sell)) {
        let p = holding(195).await;
        held_by_a_workflow(&p, 195);
        p.lists(&[OPT], "live");
        p.order("SELL", 65).await;
        p.pass(1, &[("MOCK-1", "SELL", 65, "open")]).await;
        filled(&p, "MOCK-1", "SELL", 65);
        p.holds(&[(OPT, 130)]);
        by.closes(&p, "live", 130).await;
        assert_eq!(p.sold(OPT), 130, "{by:?}");
        filled(&p, "MOCK-2", "SELL", 65);
        let both = [("RSI", 195.0), ("Scalping", -130.0)];
        shares_become(&p, RunMode::Live, &both).await;
        p.h.shutdown().await;
    }
}
