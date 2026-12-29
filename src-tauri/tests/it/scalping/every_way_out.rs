//! Every way this app closes a whole position, beside a stop on it: Close
//! and Close All on the Positions page and `closeposition` of an API client.
//! The position is sold once, in Live and in the sandbox, whether the stop
//! has just fired or fires while the close is under way. (The Agent's close:
//! `agent_orders`. The strategies' shares: `strategy_shares`.)

use super::closes::Page;
use super::*;
use openalgo_desktop_lib::sandbox::Tick;

pub(super) const PUT: &str = "NIFTY06OCT2622000PE";

/// A close from outside the scalping page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Way {
    /// Close on a row of the Positions page; also when it is grouped by
    /// strategy, where it closes the whole contract.
    Row,
    /// Close All there.
    All,
    /// `/api/v1/closeposition`.
    Api,
}

pub(super) const WAYS: [Way; 3] = [Way::Row, Way::All, Way::Api];

impl Way {
    /// `shown`: the mode of the positions the page shows.
    pub(super) async fn press(self, p: &Page, shown: &str) -> (StatusCode, Value) {
        let row = json!({"symbol": OPT, "exchange": "NFO", "product": "MIS", "mode": shown});
        match self {
            Way::Row => p.post("/close_position", row).await,
            Way::All => p.post("/close_all_positions", json!({"mode": shown})).await,
            Way::Api => {
                let body = p.h.with_key(json!({"strategy": "t"}));
                p.h.post("/api/v1/closeposition", body).await
            }
        }
    }
}

/// The net sandbox position in the test contract.
pub(super) async fn sandbox_net(p: &Page) -> i64 {
    let book = p.h.ctx.sandbox.positionbook().await.unwrap();
    let book = serde_json::to_value(book).unwrap();
    let rows = book["data"].as_array().unwrap().iter();
    let mine = rows.filter(|r| r["symbol"] == OPT);
    mine.filter_map(|r| r["quantity"].as_i64()).sum()
}

/// 65 bought in the sandbox on the scalping page, with a stop at 95.
pub(super) async fn long_in_the_sandbox(p: &Page) {
    p.h.analyze(true);
    let entry = json!({"symbol": OPT, "exchange": "NFO", "product": "MIS",
        "action": "BUY", "quantity": 65, "lots": 1});
    let (s, b) = p.post("/scalping/api/order", entry).await;
    assert_eq!(s, StatusCode::OK, "{b}");
    p.save_stop("analyze").await;
    assert_eq!(sandbox_net(p).await, 65);
}

/// The stop's exit is accepted and the broker's position book is late: no
/// way out sells the position again. The one beside it, without a stop, is
/// closed by Close All.
#[tokio::test]
async fn no_way_out_sells_again_what_the_stop_has_sold() {
    for way in WAYS {
        let p = Page::open().await;
        p.holds(&[(OPT, 65), (PUT, 65)]);
        p.save_stop("live").await;
        p.price(94.0).await;
        assert_eq!(p.sold(OPT), 65, "the stop");
        let (_, b) = way.press(&p, "live").await;
        assert_eq!(p.sold(OPT), 65, "{way:?}: {b}");
        let rest = if way == Way::Row { 0 } else { 65 };
        assert_eq!(p.sold(PUT), rest, "{way:?}: {b}");
        p.h.shutdown().await;
    }
}

/// The price goes beyond the stop while the close is at the broker.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_that_fires_during_any_close_sells_nothing_more() {
    for way in WAYS {
        let p = Page::open().await;
        p.holds(&[(OPT, 65), (PUT, 65)]);
        p.save_stop("live").await;
        let gate = p.hold_orders();
        let hit = async {
            p.first_order_waits(&gate).await;
            p.price(94.0).await;
            gate.release.notify_one();
        };
        let ((s, b), ()) = tokio::join!(way.press(&p, "live"), hit);
        assert_eq!(s, StatusCode::OK, "{way:?}: {b}");
        p.price_after(4, 93.0).await;
        assert_eq!(p.sold(OPT), 65, "{way:?}: {b}");
        p.h.shutdown().await;
    }
}

/// Close All in Live with a stop on one of the positions answers as it does
/// without one: done when the broker took every order, and an error that
/// names what is still open when it did not.
#[tokio::test]
async fn close_all_beside_a_stop_says_what_is_still_open() {
    for way in [Way::All, Way::Api] {
        let p = Page::open().await;
        p.holds(&[(OPT, 65), (PUT, 65)]);
        p.save_stop("live").await;
        let (s, b) = way.press(&p, "live").await;
        assert_eq!((s, &b["status"]), (StatusCode::OK, &json!("success")));
        assert_eq!(b["message"], "All Open Positions Squared Off");
        assert_eq!((p.sold(OPT), p.sold(PUT)), (65, 65));
        p.h.shutdown().await;

        let p = Page::open().await;
        p.holds(&[(OPT, 65), (PUT, 65)]);
        p.save_stop("live").await;
        p.answers(&[Err("No margin"), Err("No margin")]);
        let (s, b) = way.press(&p, "live").await;
        assert_eq!(s, StatusCode::INTERNAL_SERVER_ERROR, "{b}");
        let message = b["message"].as_str().unwrap();
        let named = [OPT, PUT, "No margin", "could not be squared off"];
        assert!(named.iter().all(|n| message.contains(n)), "{b}");
        p.h.shutdown().await;
    }
}

/// The broker did not return some exchanges: Close All closes the rest, names
/// those exchanges once, and is no success.
#[tokio::test]
async fn close_all_beside_a_stop_names_the_exchanges_that_were_not_read() {
    for way in [Way::All, Way::Api] {
        let p = Page::open().await;
        p.holds(&[(OPT, 65), (PUT, 65)]);
        *p.h.mock.unread_positions.lock() = &["BFO", "MCX"];
        p.save_stop("live").await;
        let (s, b) = way.press(&p, "live").await;
        assert_eq!(s, StatusCode::INTERNAL_SERVER_ERROR, "{b}");
        assert_eq!((p.sold(OPT), p.sold(PUT)), (65, 65), "{b}");
        let message = b["message"].as_str().unwrap();
        for part in ["BFO", "MCX", "did not return"] {
            assert_eq!(message.matches(part).count(), 1, "{part}: {b}");
        }
        assert!(!message.contains("are still open"), "{b}");
        p.h.shutdown().await;
    }
}

/// The stop's exit has filled and the position book is behind it: Close All
/// says that, and not that the position is still open.
#[tokio::test]
async fn close_all_after_a_filled_stop_does_not_call_the_position_open() {
    for way in [Way::All, Way::Api] {
        let p = Page::open().await;
        p.holds(&[(OPT, 65)]);
        p.save_stop("live").await;
        p.price(94.0).await;
        p.order_book(&[("MOCK-1", "SELL", 65, "complete")]);
        p.h.ctx.reconciler.pass().await;
        let (_, b) = way.press(&p, "live").await;
        assert_eq!(p.sold(OPT), 65, "{b}");
        let message = b["message"].as_str().unwrap();
        assert!(message.contains("has filled"), "{b}");
        assert!(!message.contains("still open"), "{b}");
        p.h.shutdown().await;
    }
}

/// The sandbox, with the stop's exit filled, or still waiting for a price.
#[tokio::test]
async fn in_the_sandbox_no_way_out_sells_again_what_the_stop_has_sold() {
    for way in WAYS {
        for rests in [false, true] {
            let p = Page::open().await;
            long_in_the_sandbox(&p).await;
            if rests {
                p.h.mock.quotes.lock().remove(&format!("NFO:{OPT}"));
            }
            p.price(94.0).await;
            let (_, b) = way.press(&p, "sandbox").await;
            let tick = Tick::new(OPT, "NFO", "94".parse().unwrap());
            p.h.ctx.sandbox.on_tick(tick).await.unwrap();
            assert_eq!(sandbox_net(&p).await, 0, "{way:?}, rests {rests}: {b}");
            assert_eq!(p.sold(OPT), 0, "nothing at the broker");
            p.h.shutdown().await;
        }
    }
}

/// The sandbox, with the close still waiting for a price when the stop is
/// hit.
#[tokio::test]
async fn in_the_sandbox_a_stop_sells_nothing_beside_a_close_that_waits() {
    for way in WAYS {
        let p = Page::open().await;
        long_in_the_sandbox(&p).await;
        p.h.mock.quotes.lock().remove(&format!("NFO:{OPT}"));
        let (_, b) = way.press(&p, "sandbox").await;
        p.price_after(1, 94.0).await;
        let tick = Tick::new(OPT, "NFO", "94".parse().unwrap());
        p.h.ctx.sandbox.on_tick(tick).await.unwrap();
        assert_eq!(sandbox_net(&p).await, 0, "{way:?}: {b}");
        p.h.shutdown().await;
    }
}

/// Close All in the sandbox says how many are closed, also with a stop on
/// one of them.
#[tokio::test]
async fn close_all_in_the_sandbox_counts_the_position_with_a_stop() {
    let p = Page::open().await;
    long_in_the_sandbox(&p).await;
    let (s, b) = Way::Api.press(&p, "sandbox").await;
    assert_eq!(s, StatusCode::OK, "{b}");
    assert_eq!(
        (&b["closed_positions"], &b["failed_closures"], &b["mode"]),
        (&json!(1), &json!(0), &json!("analyze")),
        "{b}"
    );
    assert_eq!(b["message"], "Closed 1 positions", "{b}");
}

/// The page shows one mode and OpenAlgo was switched to the other, with a
/// stop on the same contract in both: nothing is sent in either.
#[tokio::test]
async fn a_close_pressed_before_a_mode_switch_sends_nothing_in_either_mode() {
    for (shown, sandbox) in [("live", true), ("sandbox", false)] {
        for way in [Way::Row, Way::All] {
            let p = Page::open().await;
            p.holds(&[(OPT, 65)]);
            long_in_the_sandbox(&p).await;
            p.save_stop("live").await;
            p.h.analyze(sandbox);
            let (s, b) = way.press(&p, shown).await;
            assert_eq!(s, StatusCode::CONFLICT, "{way:?} on {shown}: {b}");
            assert_eq!(b["code"], "mode_changed", "{b}");
            assert_eq!(p.sold(OPT), 0, "{way:?} on {shown}");
            assert_eq!(sandbox_net(&p).await, 65, "{way:?} on {shown}");
            p.h.shutdown().await;
        }
    }
}
