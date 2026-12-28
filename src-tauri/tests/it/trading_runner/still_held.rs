//! `GET /positions/running`: a running script that holds a position does not
//! hear of a close from the Positions page or a chart, and its next exit can
//! sell the same quantity again. The page asks first, from what the runner
//! itself counts.

use super::*;

impl T {
    async fn still_held(&self, mode: &str) -> Value {
        let path = format!("/positions/running?mode={mode}");
        let (s, v) = self.call(Method::GET, &path, None).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        assert_eq!(v["mode"], mode);
        v
    }
}

/// `stage`: what the run can do with it now (`services::running_positions`).
fn sbin(quantity: Value, stage: &str) -> Value {
    json!({"kind": "openscript", "name": "t (1m)", "strategy_id": null, "symbol": "SBIN",
        "exchange": "NSE", "product": "MIS", "quantity": quantity, "stage": stage})
}

#[tokio::test]
async fn a_running_script_is_named_while_it_holds_a_position() {
    for (mode, elsewhere) in [("live", "sandbox"), ("sandbox", "live")] {
        let t = setup().await;
        let id = t.deploy("SBIN").await;
        t.fake.fill_at_once.store(true, Ordering::SeqCst);
        if mode == "live" {
            t.go_live(&id).await;
        } else {
            t.start(&id).await;
        }
        let runner = &t.h.ctx.trading.runner;
        assert_eq!(t.still_held(mode).await["held"], json!([]), "flat");

        t.buy(&id, 1, 75).await;
        runner.pump_once(&id).await;
        let answer = t.still_held(mode).await;
        assert_eq!(answer["held"], json!([sbin(json!(75), "holds")]), "{mode}");
        assert_eq!(answer["unread"], json!([]));
        assert_eq!(t.still_held(elsewhere).await["held"], json!([]));

        t.order(&id, 2, "sell", 25).await;
        runner.pump_once(&id).await;
        assert_eq!(
            t.still_held(mode).await["held"],
            json!([sbin(json!(50), "holds")])
        );

        // Paused, it sends nothing.
        runner.pause(&id).unwrap();
        assert_eq!(t.still_held(mode).await["held"], json!([]), "paused");
    }
}

/// Its orders cannot be read: it is named all the same, as one of which that
/// is not known. "Nothing is held" would close without a question.
#[tokio::test]
async fn a_script_whose_orders_cannot_be_read_is_named() {
    let t = setup().await;
    let id = t.deploy("SBIN").await;
    t.fake.fill_at_once.store(true, Ordering::SeqCst);
    t.start(&id).await;
    t.buy(&id, 1, 75).await;
    let conn = t.h.ctx.sqlite.conn().unwrap();
    conn.execute_batch("ALTER TABLE openscript_orders RENAME TO openscript_orders_away")
        .unwrap();
    let answer = t.still_held("sandbox").await;
    assert_eq!(answer["held"], json!([]));
    let unread = json!([{"kind": "openscript", "name": "t (1m)", "strategy_id": null}]);
    assert_eq!(answer["unread"], unread);
}

/// An order without a definite answer may be a position. Until it is settled
/// the run sends nothing else and its Stop closes nothing, also of what it is
/// known to hold.
#[tokio::test]
async fn an_order_without_an_answer_may_be_a_position() {
    let t = setup().await;
    t.h.ctx.reconciler.stop();
    let id = t.deploy("SBIN").await;
    t.start(&id).await;
    t.fake.lose_reply.store(1, Ordering::SeqCst);
    t.buy(&id, 1, 75).await;
    let held = t.still_held("sandbox").await["held"].clone();
    assert_eq!(held, json!([sbin(Value::Null, "unanswered")]));
    let (s, v) = t.close(&id).await;
    assert_eq!(s, StatusCode::CONFLICT, "Stop cannot close it: {v}");

    let t = setup().await;
    t.h.ctx.reconciler.stop();
    let id = t.deploy("SBIN").await;
    t.fake.fill_at_once.store(true, Ordering::SeqCst);
    t.start(&id).await;
    t.buy(&id, 1, 75).await;
    t.h.ctx.trading.runner.pump_once(&id).await;
    t.fake.lose_reply.store(1, Ordering::SeqCst);
    t.order(&id, 2, "sell", 25).await;
    let held = t.still_held("sandbox").await["held"].clone();
    assert_eq!(held, json!([sbin(json!(75), "unanswered")]));
}

/// The destination has the order and the run has not read a fill of it yet: the
/// position the trader closes may be that fill.
#[tokio::test]
async fn an_order_that_works_may_be_a_position() {
    for mode in ["live", "sandbox"] {
        let t = setup().await;
        t.h.ctx.reconciler.stop();
        let id = t.deploy("SBIN").await;
        if mode == "live" {
            t.go_live(&id).await;
        } else {
            t.start(&id).await;
        }
        t.buy(&id, 1, 75).await;
        let held = t.still_held(mode).await["held"].clone();
        assert_eq!(held, json!([sbin(Value::Null, "entering")]), "{mode}");

        let side = RunMode::parse(mode).unwrap();
        let ended = json!({"order_status": "cancelled", "filled_quantity": 0});
        t.fake.set_status(side, "OID1", ended);
        t.h.ctx.trading.runner.pump_once(&id).await;
        assert_eq!(t.still_held(mode).await["held"], json!([]), "{mode}");
    }
}

/// An order that waits for approval is not one without an answer: the run
/// sends its next orders meanwhile, and what waits can be sent after the
/// trader closed. Its Stop closes nothing until it is approved or rejected.
#[tokio::test]
async fn an_order_that_waits_for_approval_is_told_as_that() {
    let (t, mock) = approvals::setup_live(true).await;
    let id = t.deploy("SBIN").await;
    t.start(&id).await;
    t.buy(&id, 1, 3).await;
    let held = t.still_held("live").await["held"].clone();
    assert_eq!(held, json!([sbin(Value::Null, "waiting")]));

    let bought = approvals::sbin_order("MOCK-1", "BUY", 3);
    *mock.order_book.lock() = Some(Ok(vec![bought]));
    *mock.positions.lock() = Some(Ok(vec![approvals::sbin_long(3)]));
    let (_, _, _, pending) = approvals::held_row(&t);
    let path = format!("/action-center/approve/{}", pending.unwrap());
    let (s, v) = t.call(Method::POST, &path, Some(json!({}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    t.h.ctx.trading.runner.pump_once(&id).await;
    let held = t.still_held("live").await["held"].clone();
    assert_eq!(held, json!([sbin(json!(3), "holds")]));

    for (intent, quantity) in [(2, 2), (3, 1)] {
        let v = t.order(&id, intent, "sell", quantity).await;
        assert_eq!(v["sent"], 1, "one that waits holds no other back: {v}");
        let held = t.still_held("live").await["held"].clone();
        assert_eq!(held, json!([sbin(json!(3), "waiting")]));
    }
    let (s, v) = t.close(&id).await;
    assert_eq!(s, StatusCode::CONFLICT, "Stop cannot close it: {v}");
    let sent = approvals::placed(&mock);
    assert_eq!(sent, vec![("BUY".to_string(), 3)]);
}
