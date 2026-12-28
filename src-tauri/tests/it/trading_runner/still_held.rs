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

fn sbin(quantity: i64) -> Value {
    json!({"kind": "openscript", "name": "t (1m)", "strategy_id": null, "symbol": "SBIN",
        "exchange": "NSE", "product": "MIS", "quantity": quantity})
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
        assert_eq!(answer["held"], json!([sbin(75)]), "{mode}");
        assert_eq!(answer["unread"], json!([]));
        assert_eq!(t.still_held(elsewhere).await["held"], json!([]));

        t.order(&id, 2, "sell", 25).await;
        runner.pump_once(&id).await;
        assert_eq!(t.still_held(mode).await["held"], json!([sbin(50)]));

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

/// An order without a definite answer may be a position.
#[tokio::test]
async fn an_order_without_an_answer_may_be_a_position() {
    let t = setup().await;
    t.h.ctx.reconciler.stop();
    let id = t.deploy("SBIN").await;
    t.start(&id).await;
    t.fake.lose_reply.store(1, Ordering::SeqCst);
    t.buy(&id, 1, 75).await;
    let mut may_hold = sbin(0);
    may_hold["quantity"] = Value::Null;
    assert_eq!(t.still_held("sandbox").await["held"], json!([may_hold]));
}
