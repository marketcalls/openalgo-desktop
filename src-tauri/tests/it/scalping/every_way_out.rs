//! Every way this app closes a whole position, beside a stop on it: Close
//! and Close All on the Positions page and `closeposition` of an API client.
//! The position is sold once, in Live and in the sandbox, whether the stop
//! has just fired or fires while the close is under way. (The Agent's close:
//! `agent_orders`. The strategies' shares: `strategy_shares`.)

use super::closes::Page;
use super::*;
use openalgo_desktop_lib::brokers::mock::PositionsPace;
use openalgo_desktop_lib::sandbox::Tick;
use std::future::Future;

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
            p.price_beside_a_close(94.0).await;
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

/// Close All beside a stop goes from one position to the next, and somebody
/// else can close one that it has not come to yet: what is held then is sold,
/// on its side, and not what was held at the start.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn close_all_closes_what_is_held_when_it_comes_to_a_position() {
    for way in [Way::All, Way::Api] {
        for left in [0, 65, -65] {
            let p = Page::open().await;
            p.holds(&[(OPT, 65), (PUT, 130)]);
            p.save_stop("live").await;
            let gate = p.hold_orders();
            let meanwhile = async {
                p.first_order_waits(&gate).await;
                p.holds(&[(OPT, 65), (PUT, left)]);
                gate.release.notify_one();
            };
            let ((s, b), ()) = tokio::join!(way.press(&p, "live"), meanwhile);
            assert_eq!(p.sold(PUT), left, "{way:?}: {b}");
            assert_eq!((s, p.sold(OPT)), (StatusCode::OK, 65), "{way:?}: {b}");
            p.h.shutdown().await;
        }
    }
}

/// The order of a row's Close is at the broker when Close All comes to the
/// same position: it waits for that one, and sells nothing more.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn close_all_waits_for_a_close_of_the_same_position() {
    let p = Page::open().await;
    p.holds(&[(OPT, 65), (PUT, 65)]);
    p.save_stop("live").await;
    let gate = p.hold_orders();
    let row = json!({"symbol": PUT, "exchange": "NFO", "product": "MIS", "mode": "live"});
    let all = async {
        p.first_order_waits(&gate).await;
        let filled = async {
            wait_for(|| p.sold(OPT) == 65).await;
            tokio::time::sleep(Duration::from_millis(500)).await;
            p.holds(&[(OPT, 65), (PUT, 0)]);
            gate.release.notify_one();
        };
        tokio::join!(Way::All.press(&p, "live"), filled).0
    };
    let (one, all) = tokio::join!(p.post("/close_position", row), all);
    assert_eq!(one.0, StatusCode::OK, "{}", one.1);
    assert_eq!(all.0, StatusCode::OK, "{}", all.1);
    assert_eq!((p.sold(OPT), p.sold(PUT)), (65, 65));
}

/// A stop is set on the other position while Close All is at the first, and
/// it is hit. The position book is late: the terminal knows that its exit is
/// on its way, and nothing more is sold.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn close_all_leaves_a_position_to_a_stop_that_was_set_meanwhile() {
    let p = Page::open().await;
    p.holds(&[(OPT, 65), (PUT, 65)]);
    p.save_stop("live").await;
    let gate = p.hold_orders();
    let meanwhile = async {
        p.first_order_waits(&gate).await;
        let (scalping, mut stop) = (&p.h.ctx.scalping, leg("live"));
        stop.symbol = PUT.into();
        scalping.store.upsert_sl(&stop).unwrap();
        scalping.monitor.sync().await;
        scalping.monitor.process_tick(PUT, "NFO", 94.0).await;
        wait_for(|| p.sold(PUT) == 65).await;
        gate.release.notify_one();
    };
    let ((_, b), ()) = tokio::join!(Way::All.press(&p, "live"), meanwhile);
    assert_eq!((p.sold(OPT), p.sold(PUT)), (65, 65), "{b}");
}

/// What is held of a position cannot be read when Close All comes to it:
/// nothing is sent for it by the size from before, and it is named.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn close_all_sends_nothing_for_a_position_it_cannot_read_again() {
    for exchange_left_out in [false, true] {
        let p = Page::open().await;
        p.holds(&[(OPT, 65), (PUT, 65)]);
        p.save_stop("live").await;
        let gate = p.hold_orders();
        let meanwhile = async {
            p.first_order_waits(&gate).await;
            if exchange_left_out {
                p.holds(&[]);
                *p.h.mock.unread_positions.lock() = &["NFO"];
            } else {
                *p.h.mock.positions.lock() = Some(Err("Try again later".into()));
            }
            gate.release.notify_one();
        };
        let ((s, b), ()) = tokio::join!(Way::All.press(&p, "live"), meanwhile);
        assert_eq!(p.sold(PUT), 0, "{b}");
        assert_eq!(s, StatusCode::INTERNAL_SERVER_ERROR, "{b}");
        let message = b["message"].as_str().unwrap();
        for part in [PUT, "could not be read", "may still be open"] {
            assert!(message.contains(part), "{part}: {b}");
        }
        p.h.shutdown().await;
    }
}

/// Close All is pressed with a stop on the call and none on the put. The broker
/// does as `refuse` says from its second read of the positions on, which is the
/// one for the call; `meanwhile` begins as that read ends. The answer.
async fn close_all_refused(
    p: &Page,
    refuse: impl Fn(),
    meanwhile: impl Future<Output = ()>,
) -> Value {
    let (first, second) = (p.hold_positions(), Arc::new(PlaceGate::default()));
    let broker = async {
        first.entered.notified().await;
        *p.h.mock.positions_gate.lock() = Some(second.clone());
        first.release.notify_one();
        second.entered.notified().await;
        refuse();
        second.release.notify_one();
        meanwhile.await;
    };
    tokio::join!(Way::All.press(p, "live"), broker).0 .1
}

/// How often the broker was asked for the positions.
fn position_reads(p: &Page) -> usize {
    let calls = p.h.mock.calls();
    calls.iter().filter(|c| **c == MockCall::Positions).count()
}

/// The broker answers one read of the positions a second, and Close All reads
/// them again for each position: it asks once more after a second, whether the
/// broker fails the read or leaves the exchange out. All is sold, and once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn close_all_asks_again_at_a_broker_with_one_read_a_second() {
    let mut wrong = Vec::new();
    for left_out in [&[][..], &["NFO"][..]] {
        let p = Page::open().await;
        p.holds(&[(OPT, 65), (PUT, 65)]);
        p.save_stop("live").await;
        *p.h.mock.positions_pace.lock() = Some(PositionsPace::leaving_out(left_out));
        let (_, b) = Way::All.press(&p, "live").await;
        let sold = (p.sold(OPT), p.sold(PUT));
        if sold != (65, 65) || b["message"] != "All Open Positions Squared Off" {
            wrong.push(format!("left out {left_out:?}: sold {sold:?}, {b}"));
        }
        p.h.shutdown().await;
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The broker does not say what is held any more: Close All asks twice for
/// each position and no more, sends nothing, and names both.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn close_all_asks_twice_for_a_position_and_then_names_it() {
    let p = Page::open().await;
    p.holds(&[(OPT, 65), (PUT, 65)]);
    p.save_stop("live").await;
    let before = position_reads(&p);
    let b = close_all_refused(&p, || p.positions_unreadable(), async {}).await;
    assert_eq!((p.sold(OPT), p.sold(PUT)), (0, 0), "{b}");
    assert_eq!(b["status"], "error", "{b}");
    let message = b["message"].as_str().unwrap();
    assert!([OPT, PUT].iter().all(|n| message.contains(n)), "{b}");
    assert_eq!(position_reads(&p) - before, 5, "all, and two for each");
}

/// The stop is hit in the second before Close All asks again: its exit is the
/// one that is sent, and Close All says so.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_hit_before_close_all_asks_again_sells_once() {
    let p = Page::open().await;
    p.holds(&[(OPT, 65), (PUT, 65)]);
    p.save_stop("live").await;
    let hit = async {
        // The refused read has ended, and the leg is free.
        tokio::time::sleep(Duration::from_millis(200)).await;
        p.holds(&[(OPT, 65), (PUT, 65)]);
        p.price(94.0).await;
        wait_for(|| p.sold(OPT) == 65).await;
    };
    let b = close_all_refused(&p, || p.positions_unreadable(), hit).await;
    assert_eq!((p.sold(OPT), p.sold(PUT)), (65, 65), "{b}");
    assert_eq!(b["status"], "error", "{b}");
    assert!(b["message"].as_str().unwrap().contains(OPT), "{b}");
}

/// A Buy of the scalping page has just filled, and the position book does not
/// show it: Close All closes the rest, and does not say that all is closed.
#[tokio::test]
async fn close_all_names_a_buy_that_the_position_book_does_not_show() {
    for way in [Way::All, Way::Api] {
        for shown in [&[(PUT, 65)][..], &[(OPT, 0), (PUT, 65)][..], &[][..]] {
            let p = Page::open().await;
            p.holds(shown);
            let (s, b) = p.sends("BUY", 65, Value::Null).await;
            assert_eq!(s, StatusCode::OK, "{b}");
            p.pass(1, &[("MOCK-1", "BUY", 65, "complete")]).await;
            let (_, b) = way.press(&p, "live").await;
            let rest = if shown.is_empty() { 0 } else { 65 };
            assert_eq!((p.sold(OPT), p.sold(PUT)), (-65, rest), "{b}");
            assert_eq!(b["status"], "error", "{way:?}: {b}");
            let message = b["message"].as_str().unwrap();
            let named = [OPT, "has just filled", "does not show it yet"];
            assert!(named.iter().all(|n| message.contains(n)), "{b}");
            p.h.shutdown().await;
        }
    }
}

/// `bought` by key and held, and 65 of it sold, by `how`; the position book
/// shows nothing of it any more, and a put. The Buy has filled, which OpenAlgo
/// sees before the sale or after it, and with it what became of the sale.
async fn sold_65_and_not_shown(bought: i64, how: &str, sale: &str) -> Page {
    let p = Page::open().await;
    p.holds(&[]);
    let (s, b) = p.sends("BUY", bought, Value::Null).await;
    assert_eq!(s, StatusCode::OK, "{b}");
    let bought = ("MOCK-1", "BUY", bought, "complete");
    if how == "a Close after its fill was seen" {
        p.pass(1, &[bought]).await;
    }
    p.holds(&[(OPT, bought.2)]);
    let (s, b) = match how {
        "the Sell key" => p.sends("SELL", 65, Value::Null).await,
        _ => p.close(OPT, 65).await,
    };
    assert_eq!(s, StatusCode::OK, "{b}");
    p.holds(&[(PUT, 65)]);
    p.pass(1, &[bought, ("MOCK-2", "SELL", 65, sale)]).await;
    p
}

/// A Buy of the scalping page has filled and a Close of 65 is at the broker,
/// when the position book shows nothing of either. Close All says that the
/// exit is on its way, and what it leaves open; once that has filled, only
/// what is left. It never calls the 65 the size of a Buy of 130. A Close that
/// went out after the fill was seen went by a position book that had the Buy,
/// so one that shows nothing now has the Close as well.
#[tokio::test]
async fn close_all_says_what_an_exit_on_its_way_leaves_open() {
    let on_its_way = "is already placed and not filled yet";
    let rest = "65 more from your last order is not in the position book yet";
    let filled = "65 from your last orders in NIFTY06OCT2622000CE has just filled";
    let open = "65 from your last orders in NIFTY06OCT2622000CE may not have filled yet";
    let mut wrong = Vec::new();
    for (bought, how, sale, said) in [
        (65, "a Close", "open", &[on_its_way][..]),
        (65, "a Close", "complete", &[][..]),
        (65, "a Close after its fill was seen", "open", &[][..]),
        (130, "a Close", "open", &[on_its_way, rest][..]),
        (130, "a Close", "complete", &[filled][..]),
        (130, "the Sell key", "open", &[open][..]),
        (130, "the Sell key", "complete", &[filled][..]),
    ] {
        let p = sold_65_and_not_shown(bought, how, sale).await;
        let (_, b) = Way::All.press(&p, "live").await;
        let done = if said.is_empty() { "success" } else { "error" };
        let message = b["message"].as_str().unwrap();
        let right = b["status"] == done
            && said.iter().all(|w| message.contains(w))
            && !message.contains("Your Buy of 65")
            && (p.sold(OPT), p.sold(PUT)) == (65 - bought, 65);
        if !right {
            wrong.push(format!("{how} of 65 of {bought}, {sale}: {b}"));
        }
        p.h.shutdown().await;
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A Buy of the scalping page that has been at the broker for a minute is an
/// order, and no position: Close All closes the others and is done.
#[tokio::test]
async fn close_all_does_not_take_a_resting_order_for_a_position() {
    let p = Page::open().await;
    p.holds(&[(PUT, 65)]);
    let (s, b) = p.sends("BUY", 65, Value::Null).await;
    assert_eq!(s, StatusCode::OK, "{b}");
    p.pass(60, &[("MOCK-1", "BUY", 65, "open")]).await;
    let (s, b) = Way::All.press(&p, "live").await;
    assert_eq!((s, p.sold(PUT)), (StatusCode::OK, 65), "{b}");
    assert_eq!(b["message"], "All Open Positions Squared Off");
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

/// The exit of a position with a stop waits for a price in the sandbox. Close
/// All pressed again says that, as it does for a position without a stop, and
/// not that closing it failed.
#[tokio::test]
async fn close_all_pressed_again_in_the_sandbox_says_that_the_exit_waits() {
    let p = Page::open().await;
    long_in_the_sandbox(&p).await;
    p.h.mock.quotes.lock().remove(&format!("NFO:{OPT}"));
    for press in 1..=2 {
        let (s, b) = Way::Api.press(&p, "sandbox").await;
        assert_eq!(
            (s, &b["failed_closures"]),
            (StatusCode::OK, &json!(0)),
            "{press}: {b}"
        );
        let waits = "Closed 0 positions (1 close order waiting for a price)";
        assert_eq!(b["message"], waits, "{press}");
    }
    assert_eq!(sandbox_net(&p).await, 65);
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
