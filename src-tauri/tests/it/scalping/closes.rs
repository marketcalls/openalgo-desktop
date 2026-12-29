//! A Close beside a stop, a second Close, Close All and the other ways this
//! app closes one position, against the real app with the mock broker: every
//! position is sold once, and the trader is told when it was not.

use super::told::Notices;
use super::*;
use openalgo_desktop_lib::brokers::mock::AfterSend;
use openalgo_desktop_lib::events::Event;
use openalgo_desktop_lib::sandbox::Tick;
use openalgo_desktop_lib::services::live_owner::LiveOwner;
use openalgo_desktop_lib::services::order_service::{close_one_position, Route};

const PUT: &str = "NIFTY06OCT2622000PE";
const FAR: &str = "NIFTY06OCT2622100CE";
const UNDER_WAY: &str = "Your Close is already under way. Nothing was sent for this one.";

/// The app with the trader signed in, order books read only when asked for.
pub(super) struct Page {
    pub(super) h: H,
    pub(super) notices: Arc<Notices>,
    cookie: String,
    csrf: String,
}

/// What the broker's order book shows for the test contract (MIS).
pub(super) fn order_book(h: &H, rows: &[(&str, &str, i64, &str)]) {
    use openalgo_desktop_lib::brokers::types::Order;
    let rows = rows
        .iter()
        .map(|(id, side, qty, status)| {
            let qty = i32::try_from(*qty).unwrap();
            let filled = if *status == "complete" { qty } else { 0 };
            Order {
                order_id: id.to_string(),
                exchange_order_id: None,
                symbol: OPT.into(),
                exchange: "NFO".into(),
                side: side.to_string(),
                quantity: qty,
                filled_quantity: filled,
                pending_quantity: qty - filled,
                price: 0.0,
                trigger_price: 0.0,
                average_price: 94.0,
                order_type: "MARKET".into(),
                product: "MIS".into(),
                status: status.to_string(),
                validity: "DAY".into(),
                order_timestamp: "2026-10-03 09:42:05".into(),
                exchange_timestamp: None,
                rejection_reason: None,
                order_tag: None,
                reported_filled_quantity: None,
            }
        })
        .collect();
    *h.mock.order_book.lock() = Some(Ok(rows));
}

impl Page {
    pub(super) async fn open() -> Self {
        let h = H::new_with(crate::quick_store::prepare).await;
        h.ctx.reconciler.stop();
        let mon = h.ctx.scalping.monitor.clone();
        wait_for(|| mon.is_running()).await;
        let (cookie, csrf) = session(&h);
        let notices = Notices::of(&h.ctx);
        crate::quick_store::waits_for_no_disk(&h.ctx.sqlite);
        Self {
            h,
            notices,
            cookie,
            csrf,
        }
    }

    /// What the broker's position book shows (MIS).
    pub(super) fn holds(&self, rows: &[(&str, i64)]) {
        let rows = rows
            .iter()
            .map(|(s, q)| pos(s, "NFO", "MIS", i32::try_from(*q).unwrap()))
            .collect();
        *self.h.mock.positions.lock() = Some(Ok(rows));
    }

    pub(super) fn order_book(&self, rows: &[(&str, &str, i64, &str)]) {
        order_book(&self.h, rows);
    }

    pub(super) async fn post(&self, path: &str, body: Value) -> (StatusCode, Value) {
        let (cookie, csrf) = (Some(&*self.cookie), Some(&*self.csrf));
        call(&self.h, req(Method::POST, path, Some(body), cookie, csrf)).await
    }

    /// The row's Close of a long.
    pub(super) async fn close(&self, symbol: &str, quantity: i64) -> (StatusCode, Value) {
        let body = json!({"symbol": symbol, "exchange": "NFO", "product": "MIS",
            "action": "SELL", "quantity": quantity});
        self.post("/scalping/api/close_leg", body).await
    }

    pub(super) async fn close_all(&self) -> (StatusCode, Value) {
        self.post("/scalping/api/close_all", json!({})).await
    }

    /// On the scalping list, as an entry from the page puts it there.
    pub(super) fn lists(&self, symbols: &[&str], mode: &str) {
        for s in symbols {
            self.h
                .ctx
                .scalping
                .store
                .track(s, "NFO", "MIS", mode)
                .unwrap();
        }
    }

    /// The test contract's stop at 95 is saved.
    pub(super) async fn save_stop(&self, mode: &str) {
        let scalping = &self.h.ctx.scalping;
        scalping.store.upsert_sl(&leg(mode)).unwrap();
        scalping.monitor.sync().await;
    }

    pub(super) async fn price(&self, ltp: f64) {
        let mon = &self.h.ctx.scalping.monitor;
        mon.process_tick(OPT, "NFO", ltp).await;
        mon.wait_idle().await;
    }

    pub(super) async fn price_after(&self, secs: i64, ltp: f64) {
        self.h.clock.advance(chrono::Duration::seconds(secs));
        self.price(ltp).await;
    }

    /// The same while a Close is held at the broker, whose end `price` would
    /// wait for: the stop has half a second to send something beside it.
    pub(super) async fn price_beside_a_close(&self, ltp: f64) {
        let sent = self.sold(OPT);
        let mon = &self.h.ctx.scalping.monitor;
        mon.process_tick(OPT, "NFO", ltp).await;
        within(Duration::from_millis(500), || self.sold(OPT) != sent).await;
    }

    /// The broker's answers to the next orders: an id, or its refusal.
    pub(super) fn answers(&self, script: &[Result<&str, &str>]) {
        let owned = |r: &Result<&str, &str>| r.map(str::to_string).map_err(str::to_string);
        *self.h.mock.order_ids.lock() = script.iter().map(owned).collect();
    }

    /// The next order waits at the broker for `release`.
    pub(super) fn hold_orders(&self) -> Arc<PlaceGate> {
        let gate = Arc::new(PlaceGate::default());
        *self.h.mock.place_gate.lock() = Some(gate.clone());
        gate
    }

    /// The first held order is at the broker; the ones after it are not held.
    pub(super) async fn first_order_waits(&self, gate: &PlaceGate) {
        self.order_waits(gate).await;
        *self.h.mock.place_gate.lock() = None;
    }

    async fn order_waits(&self, gate: &PlaceGate) {
        tokio::time::timeout(Duration::from_secs(20), gate.entered.notified())
            .await
            .expect("an order reached the broker");
    }

    /// What the orders at the broker sold of `symbol`, less what they bought.
    pub(super) fn sold(&self, symbol: &str) -> i64 {
        let orders = self.h.mock.calls().into_iter().filter_map(|c| match c {
            MockCall::PlaceOrder(o) if o.symbol == symbol => Some(o),
            _ => None,
        });
        orders
            .map(
                |o| match format!("{:?}", o.action).to_uppercase().as_str() {
                    "SELL" => o.quantity,
                    _ => -o.quantity,
                },
            )
            .sum()
    }

    /// The scalping alerts on the Health page: the last message about each
    /// position, whatever was said before it (`hears`).
    pub(super) fn alerts(&self) -> Vec<String> {
        let conn = self.h.ctx.logs.conn().unwrap();
        let sql = "SELECT message FROM health_alerts WHERE alert_type LIKE 'scalping_protection%'";
        let mut st = conn.prepare(sql).unwrap();
        let rows = st.query_map([], |r| r.get(0)).unwrap();
        rows.map(Result::unwrap).collect()
    }
}

fn message(b: &Value) -> &str {
    b["message"].as_str().unwrap_or_default()
}

/// A:X8, B:B1. The Close is accepted and the position book is late: a price
/// beyond the stop sells nothing more.
#[tokio::test]
async fn a_stop_hit_after_a_close_sells_nothing_more() {
    let p = Page::open().await;
    p.holds(&[(OPT, 65)]);
    p.save_stop("live").await;
    let (s, b) = p.close(OPT, 65).await;
    assert_eq!(
        (s, &b["status"]),
        (StatusCode::OK, &json!("success")),
        "{b}"
    );
    p.price_after(1, 94.0).await;
    p.price_after(4, 93.0).await;
    assert_eq!(p.sold(OPT), 65);
    assert_eq!(p.h.ctx.scalping.monitor.leg_count(), 1, "still protected");
}

/// B:B1 with the Close still at the broker when the stop is hit.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_hit_while_a_close_is_at_the_broker_sells_nothing_more() {
    let p = Page::open().await;
    p.holds(&[(OPT, 65)]);
    p.save_stop("live").await;
    let gate = p.hold_orders();
    let hit = async {
        p.first_order_waits(&gate).await;
        p.price_beside_a_close(94.0).await;
        gate.release.notify_one();
    };
    let ((s, b), ()) = tokio::join!(p.close(OPT, 65), hit);
    assert_eq!(s, StatusCode::OK, "{b}");
    assert_eq!(p.sold(OPT), 65);
}

/// A:X8 the other way round: the stop's exit is accepted, the row still
/// shows the position, and the trader presses Close, then F6.
#[tokio::test]
async fn a_close_after_the_stops_exit_sells_nothing_more() {
    let p = Page::open().await;
    p.holds(&[(OPT, 65)]);
    p.lists(&[OPT], "live");
    p.save_stop("live").await;
    p.price(94.0).await;
    let (s, b) = p.close(OPT, 65).await;
    assert_eq!(s, StatusCode::CONFLICT, "{b}");
    assert!(message(&b).contains("Nothing was sent"), "{b}");
    let (_, b) = p.close_all().await;
    assert_ne!(b["message"], "Closed 1 scalping position(s)", "{b}");
    assert_eq!(p.sold(OPT), 65);
}

/// B:B2. A stop's exit in two orders is on its way when the trader presses
/// Close for all of it: each lot is sold once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_close_during_a_stops_split_exit_sells_each_lot_once() {
    let f = freeze_chunk();
    let p = Page::open().await;
    p.holds(&[(OPT, 2 * f)]);
    p.save_stop("live").await;
    let gate = p.hold_orders();
    let mon = p.h.ctx.scalping.monitor.clone();
    mon.process_tick(OPT, "NFO", 94.0).await;
    p.first_order_waits(&gate).await;
    let (s, b) = p.close(OPT, 2 * f).await;
    assert_eq!(s, StatusCode::CONFLICT, "{b}");
    gate.release.notify_one();
    mon.wait_idle().await;
    assert_eq!(p.sold(OPT), 2 * f);
}

/// B:B2 the other way round: the stop is hit between a Close's two orders,
/// with a position book that already shows the first.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_hit_between_a_closes_two_orders_sells_each_lot_once() {
    let f = freeze_chunk();
    let p = Page::open().await;
    p.holds(&[(OPT, 2 * f)]);
    p.save_stop("live").await;
    let gate = p.hold_orders();
    let hit = async {
        p.order_waits(&gate).await;
        gate.release.notify_one();
        p.first_order_waits(&gate).await;
        p.holds(&[(OPT, f)]);
        p.price_beside_a_close(94.0).await;
        gate.release.notify_one();
    };
    let ((s, b), ()) = tokio::join!(p.close(OPT, 2 * f), hit);
    assert_eq!(s, StatusCode::OK, "{b}");
    assert_eq!(p.sold(OPT), 2 * f);
}

/// B:B3. Close pressed twice, and F6 beside it, on a leg without a stop:
/// one order, and the others say so.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_second_close_under_way_is_refused_and_sends_nothing() {
    let p = Page::open().await;
    p.holds(&[(OPT, 65)]);
    p.lists(&[OPT], "live");
    let gate = p.hold_orders();
    let again = async {
        p.first_order_waits(&gate).await;
        let second = p.close(OPT, 65).await;
        let all = p.close_all().await;
        gate.release.notify_one();
        (second, all)
    };
    let ((s, b), (second, all)) = tokio::join!(p.close(OPT, 65), again);
    assert_eq!(s, StatusCode::OK, "{b}");
    assert_eq!(p.sold(OPT), 65);
    assert_eq!(second.0, StatusCode::CONFLICT, "{}", second.1);
    assert_eq!(second.1["message"], UNDER_WAY);
    assert_ne!(all.1["status"], "success", "{}", all.1);
    assert!(message(&all.1).contains(OPT), "{}", all.1);
}

/// B:B3. The Close was accepted a second ago and the book is late: neither
/// Close nor F6 sells the position again.
#[tokio::test]
async fn a_close_pressed_again_on_a_late_book_sells_nothing_more() {
    let p = Page::open().await;
    p.holds(&[(OPT, 65)]);
    p.lists(&[OPT], "live");
    assert_eq!(p.close(OPT, 65).await.0, StatusCode::OK);
    p.h.clock.advance(chrono::Duration::seconds(1));
    let (s, b) = p.close(OPT, 65).await;
    assert_eq!(s, StatusCode::CONFLICT, "{b}");
    p.close_all().await;
    p.close_all().await;
    assert_eq!(p.sold(OPT), 65);
}

/// B:B4. A Close in two orders of which the broker refused both, or one:
/// never reported as done, and it says what is still open.
#[tokio::test]
async fn a_split_close_the_broker_refused_says_what_is_still_open() {
    let f = freeze_chunk();
    for (script, open) in [
        (vec![Err("No margin"), Err("No margin")], 2 * f),
        (vec![Ok("A1"), Err("No margin")], f),
    ] {
        let p = Page::open().await;
        p.holds(&[(OPT, 2 * f)]);
        p.lists(&[OPT], "live");
        p.answers(&script);
        let (_, b) = p.close(OPT, 2 * f).await;
        assert_ne!(b["status"], "success", "{b}");
        assert!(message(&b).contains(&open.to_string()), "{b}");
        assert!(message(&b).contains("No margin"), "{b}");
        p.h.shutdown().await;

        let p = Page::open().await;
        p.holds(&[(OPT, 2 * f)]);
        p.lists(&[OPT], "live");
        p.answers(&script);
        let (_, b) = p.close_all().await;
        assert_ne!(b["status"], "success", "{b}");
        assert!(!message(&b).contains("Closed 1"), "{b}");
        assert!(
            message(&b).contains(OPT) && message(&b).contains(&open.to_string()),
            "{b}"
        );
        p.h.shutdown().await;
    }
}

/// B:B5. The broker did not confirm the Close: the stop sends nothing
/// beside it, and the trader is told that it cannot.
#[tokio::test]
async fn a_stop_waits_for_a_close_the_broker_did_not_confirm() {
    let p = Page::open().await;
    p.holds(&[(OPT, 65)]);
    p.save_stop("live").await;
    let lost = (AfterSend::Dropped, "open");
    p.h.mock.after_send.lock().push_back(lost);
    let (s, b) = p.close(OPT, 65).await;
    assert_eq!(s, StatusCode::INTERNAL_SERVER_ERROR, "{b}");
    p.price_after(6, 94.0).await;
    p.price_after(4, 93.0).await;
    assert_eq!(p.sold(OPT), 65);
    assert!(within(Duration::from_secs(10), || !p.alerts().is_empty()).await);
    let alerts = p.alerts();
    assert_eq!(alerts.len(), 1, "{alerts:?}");
    assert!(
        alerts[0].contains(OPT) && alerts[0].contains("Close"),
        "{alerts:?}"
    );
}

/// B:B5 the other way round: the stop's exit has no answer, so a Close is
/// refused like a second order of the page.
#[tokio::test]
async fn a_close_waits_for_a_stops_exit_the_broker_did_not_confirm() {
    let p = Page::open().await;
    p.holds(&[(OPT, 65)]);
    p.save_stop("live").await;
    let lost = (AfterSend::Dropped, "open");
    p.h.mock.after_send.lock().push_back(lost);
    p.price(94.0).await;
    let (s, b) = p.close(OPT, 65).await;
    assert_eq!(s, StatusCode::CONFLICT, "{b}");
    assert!(message(&b).contains("not confirmed"), "{b}");
    assert_eq!(p.sold(OPT), 65);
}

/// B:B6. In analyzer mode a Close can wait for a price. A stop hit
/// meanwhile sends nothing beside it: the price makes the position flat.
#[tokio::test]
async fn a_stop_waits_for_a_sandbox_close_that_rests_without_a_price() {
    let p = Page::open().await;
    p.h.analyze(true);
    let entry = json!({"symbol": OPT, "exchange": "NFO", "product": "MIS",
        "action": "BUY", "quantity": 65, "lots": 1});
    let (s, b) = p.post("/scalping/api/order", entry).await;
    assert_eq!(s, StatusCode::OK, "{b}");
    p.save_stop("analyze").await;
    p.h.mock.quotes.lock().remove(&format!("NFO:{OPT}"));
    let (s, b) = p.close(OPT, 65).await;
    assert_eq!(s, StatusCode::OK, "{b}");
    p.price_after(1, 94.0).await;
    let tick = Tick::new(OPT, "NFO", "94".parse().unwrap());
    p.h.ctx.sandbox.on_tick(tick).await.unwrap();
    let book = p.h.ctx.sandbox.positionbook().await.unwrap();
    let book = serde_json::to_value(book).unwrap();
    let rows = book["data"].as_array().unwrap();
    let net: i64 = rows.iter().filter_map(|r| r["quantity"].as_i64()).sum();
    assert_eq!(net, 0, "{book}");
}

/// B:B8. Close All works on A for a while; the trader closes B on its own
/// row meanwhile. B is not sold again on the book Close All began with.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn close_all_reads_the_book_again_after_another_close() {
    let p = Page::open().await;
    let all = [(OPT, 65), (PUT, 65), (FAR, 65)];
    p.holds(&all);
    p.lists(&[OPT, PUT, FAR], "live");
    let gate = p.hold_orders();
    let row = async {
        p.first_order_waits(&gate).await;
        let (s, b) = p.close(PUT, 65).await;
        assert_eq!(s, StatusCode::OK, "{b}");
        p.holds(&[(OPT, 65), (PUT, 0), (FAR, 65)]);
        gate.release.notify_one();
    };
    let ((s, b), ()) = tokio::join!(p.close_all(), row);
    assert_eq!(s, StatusCode::OK, "{b}");
    assert_eq!(all.map(|(s, _)| p.sold(s)), [65, 65, 65]);
}

/// B:B9. The scalping list cannot be read: not "No scalping positions to
/// close" with success while every position stays open.
#[tokio::test]
async fn close_all_says_when_its_list_cannot_be_read() {
    let p = Page::open().await;
    p.holds(&[(OPT, 65)]);
    p.h.ctx
        .sqlite
        .conn()
        .unwrap()
        .execute_batch("ALTER TABLE scalping_tracked_symbol RENAME TO gone")
        .unwrap();
    let (s, b) = p.close_all().await;
    assert_ne!(b["status"], "success", "{s} {b}");
    assert!(message(&b).contains("Nothing was closed"), "{b}");
    assert_eq!(p.sold(OPT), 0);
}

/// B:B9. The broker left its F&O positions out of the book (Groww refuses
/// that read on its own when it is asked too often): not "Closed 0" with
/// success.
#[tokio::test]
async fn close_all_says_when_the_broker_left_positions_out() {
    let p = Page::open().await;
    p.holds(&[]);
    p.lists(&[OPT], "live");
    *p.h.mock.unread_positions.lock() = &["NFO", "BFO"];
    let (_, b) = p.close_all().await;
    assert_ne!(b["status"], "success", "{b}");
    assert!(
        message(&b).contains(OPT) && message(&b).contains("did not return"),
        "{b}"
    );
}

/// B:B9. A listed position with a stop that the broker's book does not show
/// is named, not passed over.
#[tokio::test]
async fn close_all_names_a_protected_position_the_book_does_not_show() {
    let p = Page::open().await;
    p.holds(&[(PUT, 65)]);
    p.lists(&[OPT, PUT], "live");
    p.save_stop("live").await;
    let (_, b) = p.close_all().await;
    assert_ne!(b["status"], "success", "{b}");
    assert!(message(&b).contains(OPT), "{b}");
    assert_eq!(p.sold(PUT), 65);
}

/// B:B10. The stop's exit is accepted and the book is late: Close on the
/// Positions page and a Flow's Close Position sell nothing more.
#[tokio::test]
async fn the_other_ways_to_close_one_position_ask_the_stop_too() {
    let p = Page::open().await;
    p.holds(&[(OPT, 65)]);
    p.save_stop("live").await;
    p.price(94.0).await;
    let position = json!({"symbol": OPT, "exchange": "NFO", "product": "MIS", "strategy": "t"});
    let r = close_one_position(&p.h.ctx, &position, Route::API).await;
    assert_eq!(p.sold(OPT), 65, "{}", r.body);
    let (_, b) = p.post("/close_position", position).await;
    assert_eq!(p.sold(OPT), 65, "{b}");
}

/// B:X2. A Close that made the position flat takes its stop with it: no
/// price beyond the stop is needed, and no later position meets it.
#[tokio::test]
async fn a_close_that_filled_takes_its_stop_with_it() {
    let p = Page::open().await;
    p.holds(&[(OPT, 65)]);
    p.save_stop("live").await;
    assert_eq!(p.close(OPT, 65).await.0, StatusCode::OK);
    p.order_book(&[("MOCK-1", "SELL", 65, "complete")]);
    p.holds(&[]);
    p.h.ctx.reconciler.pass().await;
    let scalping = &p.h.ctx.scalping;
    assert!(scalping.store.active_sl(None).unwrap().is_empty());
    assert_eq!(scalping.monitor.leg_count(), 0);
}

/// B:B11. The page is reloaded while the first of a Close's two orders is
/// at the broker, and Close is pressed again: one position is sold.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_close_pressed_again_after_a_reload_sells_nothing_more() {
    let f = freeze_chunk();
    let p = Arc::new(Page::open().await);
    p.holds(&[(OPT, 2 * f)]);
    let gate = p.hold_orders();
    let page = p.clone();
    let first = tokio::spawn(async move { page.close(OPT, 2 * f).await });
    p.first_order_waits(&gate).await;
    first.abort();
    let _ = first.await;
    let (s, b) = p.close(OPT, 2 * f).await;
    assert_eq!(s, StatusCode::CONFLICT, "{b}");
    gate.release.notify_one();
    let done = within(Duration::from_secs(5), || p.sold(OPT) >= 2 * f).await;
    assert!(done, "the first Close went on: {}", p.sold(OPT));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(p.sold(OPT), 2 * f);
}

/// A:X1. Stopped out, back in within seconds and the stop saved again: the
/// old exit fills, the book shows the new position, and the next price
/// beyond the stop sells it. (The price is back above the stop when they buy:
/// `an_entry_beside_the_stops_own_exit_is_refused`.)
#[tokio::test]
async fn a_position_entered_again_during_the_old_exit_is_protected_at_once() {
    let p = Page::open().await;
    p.holds(&[(OPT, 65)]);
    p.save_stop("live").await;
    p.price(94.0).await;
    p.price(100.0).await;
    let entry = json!({"symbol": OPT, "exchange": "NFO", "product": "MIS",
        "action": "BUY", "quantity": 65, "lots": 1});
    let (s, b) = p.post("/scalping/api/order", entry).await;
    assert_eq!(s, StatusCode::OK, "{b}");
    p.save_stop("live").await;
    p.order_book(&[
        ("MOCK-1", "SELL", 65, "complete"),
        ("MOCK-2", "BUY", 65, "complete"),
    ]);
    p.h.ctx.reconciler.pass().await;
    p.price_after(4, 93.0).await;
    assert_eq!(p.sold(OPT), 65, "sold 65, bought 65, sold 65");
}

/// A:X1 with the new entry rejected by the broker after it was accepted:
/// the 65 the position book still shows are the old ones, already sold.
#[tokio::test]
async fn a_rejected_new_entry_does_not_let_the_stop_sell_the_old_position_again() {
    let p = Page::open().await;
    p.holds(&[(OPT, 65)]);
    p.save_stop("live").await;
    p.price(94.0).await;
    p.price(100.0).await;
    let entry = json!({"symbol": OPT, "exchange": "NFO", "product": "MIS",
        "action": "BUY", "quantity": 65, "lots": 1});
    assert_eq!(p.post("/scalping/api/order", entry).await.0, StatusCode::OK);
    p.save_stop("live").await;
    p.order_book(&[
        ("MOCK-1", "SELL", 65, "complete"),
        ("MOCK-2", "BUY", 65, "rejected"),
    ]);
    p.h.ctx.reconciler.pass().await;
    p.price_after(4, 93.0).await;
    assert_eq!(p.sold(OPT), 0, "one sell and the rejected buy");
}

/// The broker did not confirm an order from the page. One that buys more
/// cannot be the same sale as the Close of what is held, so the Positions
/// page and a Flow still close it; one that sells can.
#[tokio::test]
async fn only_an_unconfirmed_order_on_its_side_holds_a_close_back() {
    for (action, closes) in [("BUY", true), ("SELL", false)] {
        let p = Page::open().await;
        p.holds(&[(OPT, 65)]);
        p.save_stop("live").await;
        let lost = (AfterSend::Dropped, "open");
        p.h.mock.after_send.lock().push_back(lost);
        let order = json!({"symbol": OPT, "exchange": "NFO", "product": "MIS",
            "action": action, "quantity": 65, "lots": 1});
        let (s, b) = p.post("/scalping/api/order", order).await;
        assert_eq!(s, StatusCode::INTERNAL_SERVER_ERROR, "{b}");
        let before = p.sold(OPT);
        let position = json!({"symbol": OPT, "exchange": "NFO", "product": "MIS", "strategy": "t"});
        let r = close_one_position(&p.h.ctx, &position, Route::API).await;
        assert_eq!(p.sold(OPT) - before, if closes { 65 } else { 0 });
        assert_eq!(r.is_success(), closes, "{action}: {}", r.body);
    }
}

/// The trader was alerted about a stop before OpenAlgo was restarted. The
/// Health page's alert still ends with the position, not only by hand.
#[tokio::test]
async fn an_alert_from_before_a_restart_ends_with_the_position() {
    let p = Page::open().await;
    let open = || {
        let conn = p.h.ctx.logs.conn().unwrap();
        let sql = "SELECT COUNT(*) FROM health_alerts WHERE alert_type LIKE 'scalping_protection%' AND resolved = 0";
        conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap()
    };
    let earlier = StopNotice {
        mode: "live".into(),
        symbol: OPT.into(),
        exchange: "NFO".into(),
        product: "MIS".into(),
        text: "The exit was refused.".into(),
        needs_trader: true,
    };
    p.h.ctx.bus.publish(Event::ScalpingStop(earlier));
    assert!(within(Duration::from_secs(10), || open() == 1).await);
    p.holds(&[(OPT, 65)]);
    p.save_stop("live").await;
    p.price(94.0).await;
    p.order_book(&[("MOCK-1", "SELL", 65, "complete")]);
    p.holds(&[]);
    p.h.ctx.reconciler.pass().await;
    assert_eq!(p.h.ctx.scalping.monitor.leg_count(), 0);
    assert!(within(Duration::from_secs(10), || open() == 0).await);
}

/// A stop saved before accounts were told by the saved keys meets a Close
/// of the same session: the Close's fill counts, though the two rows name
/// the account differently and the position book is behind.
#[tokio::test]
async fn an_old_stop_counts_the_close_of_the_same_session() {
    use openalgo_desktop_lib::db::sqlite::credentials::{self, CredentialUpdate};
    let p = Page::open().await;
    p.holds(&[(OPT, 65)]);
    let stop = SlUpsert {
        owner: Some(LiveOwner::new("zerodha", "zerodha")),
        ..leg("live")
    };
    p.h.ctx.scalping.store.upsert_sl(&stop).unwrap();
    let keys = CredentialUpdate {
        api_key: Some("kitekey".into()),
        api_secret: Some("kitesecret".into()),
        ..Default::default()
    };
    {
        let conn = p.h.ctx.sqlite.conn().unwrap();
        credentials::save(&conn, &p.h.ctx.security, "zerodha", keys).unwrap();
    }
    let mut own = p.h.ctx.get_broker_session().unwrap();
    own.user_id = String::new();
    p.h.ctx.set_broker_session(Some(own));
    p.h.ctx.scalping.monitor.sync().await;
    let (s, b) = p.close(OPT, 65).await;
    assert_eq!(s, StatusCode::OK, "{b}");
    p.order_book(&[("MOCK-1", "SELL", 65, "complete")]);
    p.h.ctx.reconciler.pass().await;
    p.price_after(4, 94.0).await;
    assert_eq!(p.sold(OPT), 65, "sold twice");
}
