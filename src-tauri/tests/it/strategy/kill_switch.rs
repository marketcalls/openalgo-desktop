//! The kill switch with a run open (FR-RMS-32): the webhook is locked before
//! the exits go out, every open leg is closed on the side it was opened on,
//! and nothing new is opened behind it. The web's suite has the lock alone
//! (test/test_strategy_module_lifecycle_api.py).

use super::*;
use axum::http::StatusCode;
use openalgo_desktop_lib::brokers::mock::{MockCall, PlaceGate};
use openalgo_desktop_lib::events::OrderUpdate;
use openalgo_desktop_lib::strategy::store::ClaimOutcome;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

const PE: &str = "NIFTY13OCT2624500PE";

/// A short straddle: two legs, both sold.
pub(super) fn straddle() -> Value {
    let mut put = short_call_leg();
    put["id"] = json!(2);
    put["option_type"] = json!("PE");
    json!([short_call_leg(), put])
}

pub(super) fn kill(sid: i64) -> String {
    format!("/strategy/api/strategies/{}/kill_switch", sid)
}

/// The orders the live broker was sent: side, symbol, quantity, type and
/// product.
pub(super) fn live_orders(a: &App) -> Vec<String> {
    a.mock
        .calls()
        .into_iter()
        .filter_map(|c| match c {
            MockCall::PlaceOrder(o) => Some(format!(
                "{} {} {} {} {}",
                o.action.as_str(),
                o.symbol,
                o.quantity,
                o.pricetype.as_str(),
                o.product.as_str()
            )),
            _ => None,
        })
        .collect()
}

/// A Live straddle whose two entries the broker has filled at 100. Answers
/// the strategy, its webhook token and the run.
pub(super) async fn live_straddle(a: &App) -> (i64, String, i64) {
    live_straddle_with(a, json!({})).await
}

/// The same with these settings of the strategy.
pub(super) async fn live_straddle_with(a: &App, settings: Value) -> (i64, String, i64) {
    let m = &a.ctx.strategy;
    let (row, token) = m
        .store
        .create_strategy(USER, &config("Live straddle", straddle(), settings))
        .unwrap();
    m.store.set_live_enabled(row.id, USER, true).unwrap();
    a.ctx.sqlite.set_analyze_mode(false).unwrap();
    let r = m.start_run(row.id, USER, "live", "manual", None).await;
    assert!(r.ok, "{:?}", r);
    let run = r.run_id.unwrap();
    for o in m.store.list_orders(run).unwrap() {
        broker_fills(a, &o.broker_order_id.unwrap(), o.qty, 100.0).await;
    }
    let s = m.state.snapshot(run).unwrap();
    assert!(s.legs.values().all(|l| l.status == "open"), "{:?}", s.legs);
    (row.id, token, run)
}

async fn broker_fills(a: &App, id: &str, qty: i64, price: f64) {
    a.ctx
        .strategy
        .apply_update(
            id,
            OrderUpdate {
                orderid: id.into(),
                order_status: "complete".into(),
                filled_quantity: qty.into(),
                average_price: price,
                ..Default::default()
            },
        )
        .await;
}

/// The broker fills every exit of `run` that is still working.
async fn broker_fills_exits(a: &App, run: i64, price: f64) {
    let rows = a.ctx.strategy.store.list_orders(run).unwrap();
    for o in rows
        .into_iter()
        .filter(|o| o.kind != "entry" && o.status == "open")
    {
        broker_fills(a, &o.broker_order_id.unwrap(), o.qty, price).await;
    }
}

#[tokio::test]
async fn the_kill_switch_closes_an_open_sandbox_run() {
    let a = app();
    let mut body = config("Straddle", straddle(), json!({}));
    body["strategy_type"] = json!("positional");
    let (_, b) = a.post("/strategy/api/strategies", body).await;
    let sid = b["data"]["id"].as_i64().unwrap();
    let token = b["webhook_token"].as_str().unwrap().to_string();
    let start = format!("/strategy/api/strategies/{}/start", sid);
    let (s, b) = a.post(&start, json!({"mode": "sandbox"})).await;
    assert_eq!(s, StatusCode::OK, "{}", b);
    let run = b["run_id"].as_i64().unwrap();
    let m = a.ctx.strategy.clone();
    let filled = || {
        m.state
            .snapshot(run)
            .is_some_and(|s| s.legs.values().all(|l| l.entry_status == "complete"))
    };
    assert!(a.until(filled).await);

    let (s, b) = a.post(&kill(sid), json!({})).await;
    assert_eq!(s, StatusCode::OK, "{}", b);
    assert_eq!(b["webhook_locked"], true);
    let exits = b["exits"].as_array().unwrap();
    assert_eq!(exits.len(), 2, "{}", b);
    assert!(exits.iter().all(|e| e["ok"] == true), "{}", b);

    let ended = || m.store.get_run(run).unwrap().unwrap().stopped_at.is_some();
    assert!(a.until(ended).await, "the run is still open");
    let run_row = m.store.get_run(run).unwrap().unwrap();
    assert_eq!(run_row.stop_reason.as_deref(), Some("manual"));
    let row = m.store.get_strategy(sid, USER).unwrap().unwrap();
    assert!(row.webhook_locked);
    assert_eq!((row.status.as_str(), row.current_run_id), ("stopped", None));
    // The sandbox holds nothing any more, and no live order was sent.
    let book = serde_json::to_value(a.ctx.sandbox.positionbook().await.unwrap()).unwrap();
    for p in book["data"].as_array().unwrap() {
        assert_eq!(p["quantity"], 0, "{}", p);
    }
    assert!(live_orders(&a).is_empty());
    // The audit trail names the run the switch was used on.
    let events = m
        .store
        .list_events(sid, None, Some("webhook_locked"), None, 10)
        .unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["run_id"], run);
    // And no signal opens another run behind it.
    let (s, b) = a
        .webhook(&token, r#"{"action":"start","mode":"sandbox"}"#)
        .await;
    assert_eq!(
        (s, &b["result"]),
        (StatusCode::FORBIDDEN, &json!("rejected_locked"))
    );
    assert_eq!(m.store.list_runs(sid, 10).unwrap().len(), 1);
}

#[tokio::test]
async fn the_kill_switch_closes_a_live_run_at_the_broker_whatever_the_mode_switch_says() {
    let a = app();
    let (sid, _, run) = live_straddle(&a).await;
    // Analyzer mode was switched on since: the positions are still live.
    a.ctx.sqlite.set_analyze_mode(true).unwrap();
    let (s, b) = a.post(&kill(sid), json!({})).await;
    assert_eq!(s, StatusCode::OK, "{}", b);
    assert_eq!(b["run_stopped"], false, "the exits have not filled yet");
    assert_eq!(b["stop_pending"], true);
    assert_eq!(b["message"], "Webhook locked; exit fills pending");
    let sent = live_orders(&a);
    assert_eq!(sent.len(), 4, "{:?}", sent);
    let mut exits = sent[2..].to_vec();
    exits.sort();
    assert_eq!(
        exits,
        vec![
            format!("BUY {} 65 MARKET NRML", ATM_CE),
            format!("BUY {} 65 MARKET NRML", PE),
        ]
    );
    let sandbox = serde_json::to_value(a.ctx.sandbox.orderbook().await.unwrap()).unwrap();
    assert!(sandbox["data"]["orders"].as_array().unwrap().is_empty());

    // Pressed again while the exits work: nothing is sent twice.
    let (s, _) = a.post(&kill(sid), json!({})).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(live_orders(&a).len(), 4);

    broker_fills_exits(&a, run, 104.0).await;
    let row = a.ctx.strategy.store.get_run(run).unwrap().unwrap();
    assert_eq!(row.stop_reason.as_deref(), Some("manual"));
    // Two legs sold at 100 and bought back at 104.
    assert_eq!(row.pnl_realized, -520.0);
    assert_eq!(live_orders(&a).len(), 4);
}

/// The lock is on before the first exit reaches the broker, so a signal that
/// arrives while the exits go out opens nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_webhook_is_locked_before_the_exits_are_sent() {
    let a = Arc::new(app());
    let (sid, token, _) = live_straddle(&a).await;
    let gate = Arc::new(PlaceGate::default());
    *a.mock.place_gate.lock() = Some(gate.clone());
    let b = a.clone();
    let press = tokio::spawn(async move { b.post(&kill(sid), json!({})).await });
    tokio::time::timeout(Duration::from_secs(10), gate.entered.notified())
        .await
        .expect("no exit was sent");
    let row = a
        .ctx
        .strategy
        .store
        .get_strategy(sid, USER)
        .unwrap()
        .unwrap();
    assert!(row.webhook_locked, "an exit went out before the lock");
    let (s, body) = a
        .webhook(&token, r#"{"action":"start","mode":"live"}"#)
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{}", body);
    *a.mock.place_gate.lock() = None;
    gate.release.notify_one();
    let (s, _) = press.await.unwrap();
    assert_eq!(s, StatusCode::OK);
    assert_eq!(live_orders(&a).len(), 4);
}

/// An exit the broker refuses leaves the run open and watched, the answer
/// says so, and the next press closes only what is still held.
#[tokio::test]
async fn a_refused_exit_is_told_and_pressing_again_closes_the_rest() {
    let t = t();
    let sid = t.make(config("Straddle", straddle(), json!({})));
    let run = t.start_filled(sid, 100.0).await;
    t.gw.reject_next("RMS: margin exceeds available balance");
    let k = t.m.kill_switch(&t.row(sid)).await.unwrap();
    assert!(!k.run_stopped && k.stop_pending, "{:?}", k);
    assert_eq!(
        k.message,
        "Webhook locked; flatten refused, stop remains pending and can be retried"
    );
    assert!(t.row(sid).webhook_locked);
    assert!(t.run(run).stopped_at.is_none(), "still open and managed");
    let refused = t.gw.placed()[2].symbol.clone();

    // The accepted exit fills; the refused leg is still held.
    t.fill_last_exit(run, 100.0).await;
    assert!(t.run(run).stopped_at.is_none());
    let k = t.m.kill_switch(&t.row(sid)).await.unwrap();
    assert!(k.stop_pending && !k.run_stopped, "{:?}", k);
    let sent = t.gw.placed();
    assert_eq!(sent.len(), 5, "two entries, two exits, one retry");
    assert_eq!(
        (&sent[4].symbol, sent[4].action.as_str()),
        (&refused, "BUY")
    );
    t.fill_last_exit(run, 100.0).await;
    assert!(t.run(run).stopped_at.is_some());
}

/// Entries still to be sent when the switch is used stay unsent; what was
/// opened is closed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_start_still_placing_its_legs_sends_no_more_entries() {
    let t = t();
    let sid = t.make(config("Straddle", straddle(), json!({})));
    let gate = Arc::new(Gate::default());
    *t.gw.place_gate.lock() = Some(gate.clone());
    let m = t.m.clone();
    let start =
        tokio::spawn(async move { m.start_run(sid, USER, "sandbox", "manual", None).await });
    // The first entry is at the broker; the second has not been sent.
    gate.entered().await;
    let run = t.row(sid).current_run_id.unwrap();
    let k = t.m.kill_switch(&t.row(sid)).await.unwrap();
    assert!(k.stop_pending && !k.run_stopped, "{:?}", k);
    *t.gw.place_gate.lock() = None;
    gate.release();
    let r = start.await.unwrap();
    assert!(!r.ok, "{:?}", r);
    assert!(r.error.unwrap().contains("stopped while it was starting"));
    assert_eq!(t.gw.actions(), vec!["SELL"], "an entry followed the switch");

    // The first entry fills after all: it is closed, and the run ends.
    let first = t.orders(run)[0].clone();
    t.frame(
        &first.broker_order_id.unwrap(),
        "complete",
        first.qty,
        100.0,
    )
    .await;
    assert_eq!(t.gw.actions(), vec!["SELL", "BUY"]);
    t.fill_last_exit(run, 100.0).await;
    let row = t.run(run);
    assert_eq!(row.stop_reason.as_deref(), Some("manual"));
    assert_eq!(t.row(sid).status, "stopped");
}

/// A start that claimed the strategy just before the lock went on has no run
/// yet when the switch looks: its run is waited for and stopped, before any
/// entry is sent.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_run_opened_as_the_switch_is_used_is_stopped_too() {
    use openalgo_desktop_lib::services::live_owner::LiveOwner;
    let t = t();
    let sid = t.default_strategy();
    // What the page shows and the route read: a strategy with no run.
    let seen = t.row(sid);
    assert_eq!(t.claim(sid), ClaimOutcome::Claimed);
    let m = t.m.clone();
    let press = tokio::spawn(async move { m.kill_switch(&seen).await.unwrap() });
    for _ in 0..400 {
        if t.row(sid).webhook_locked {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(t.row(sid).webhook_locked);
    // The start goes on and writes its run.
    let run =
        t.m.store
            .create_run(
                sid,
                "sandbox",
                &LiveOwner::new("sandbox", ""),
                "webhook",
                None,
                None,
            )
            .unwrap();
    t.m.store
        .set_strategy_status(sid, "running", Some(run))
        .unwrap();
    press.await.unwrap();
    assert_eq!(
        t.run(run).stop_requested_reason.as_deref(),
        Some("manual"),
        "the run was left open under an engaged kill switch"
    );
}

/// The kill switch is used just before a start sends its entries, and the
/// read that would show it fails: nothing is sent behind it.
#[tokio::test]
async fn a_start_that_cannot_tell_whether_it_was_stopped_sends_nothing() {
    let t = t();
    let sid = t.default_strategy();
    // The stop is recorded as the run is linked, in a row that cannot be
    // read until it is repaired.
    let sql = |sql: &str| t.db.conn().unwrap().execute_batch(sql).unwrap();
    sql(
        "CREATE TRIGGER stopped_unseen AFTER UPDATE OF current_run_id ON sm_strategy
         WHEN NEW.current_run_id IS NOT NULL BEGIN
           UPDATE sm_strategy_run SET stop_requested_reason = 'manual',
             stop_requested_at = '2026-10-07 04:30:00.000000', pnl_peak = 'unreadable'
           WHERE id = NEW.current_run_id;
         END;",
    );
    let r = t.start(sid).await;
    assert!(!r.ok, "{:?}", r);
    assert!(t.gw.actions().is_empty(), "sent behind the kill switch");

    // Readable again, the pending stop ends the run.
    sql("UPDATE sm_strategy_run SET pnl_peak = 0");
    t.m.reconcile_pending_stops().await;
    let run = t.run(r.run_id.unwrap());
    assert!(run.stopped_at.is_some(), "{:?}", run);
    assert_eq!(t.row(sid).status, "stopped");
}

/// A start that is held up for longer than the switch waits: the answer says
/// that a start is still in progress and what to do, and the next press
/// stops the run it opened meanwhile.
#[tokio::test]
async fn a_start_still_in_progress_is_told_and_the_next_press_stops_it() {
    let a = app();
    let m = &a.ctx.strategy;
    let cfg = config("Slow start", straddle(), json!({}));
    let row = m.store.create_strategy(USER, &cfg).unwrap().0;
    let claim = openalgo_desktop_lib::strategy::store::StartClaim {
        revision: row.revision,
        live: false,
        webhook: false,
    };
    m.store.claim_strategy_for_run(row.id, claim).unwrap();
    let (s, b) = a.post(&kill(row.id), json!({})).await;
    assert_eq!(s, StatusCode::OK, "{}", b);
    assert_eq!(b["webhook_locked"], true);
    assert_eq!(b["run_stopped"], false);
    assert_eq!(b["stop_pending"], true, "{}", b);
    let said = b["message"].as_str().unwrap();
    assert!(said.contains("a start is still in progress"), "{said}");
    assert!(said.contains("Press the kill switch again"), "{said}");

    let owner = openalgo_desktop_lib::services::live_owner::LiveOwner::new("sandbox", "");
    let run = m
        .store
        .create_run(row.id, "sandbox", &owner, "webhook", None, None)
        .unwrap();
    m.store
        .set_strategy_status(row.id, "running", Some(run))
        .unwrap();
    let (_, b) = a.post(&kill(row.id), json!({})).await;
    assert!(
        !b["message"].as_str().unwrap().contains("in progress"),
        "{}",
        b
    );
    let run = m.store.get_run(run).unwrap().unwrap();
    assert!(run.stopped_at.is_some() || run.stop_requested_reason.is_some());
}

/// A signal strategy's day run: its position is closed and the next signal
/// is refused.
#[tokio::test]
async fn a_signal_strategy_is_closed_and_takes_no_more_signals() {
    let t = t();
    let (sid, token) = t.make_with_token(signal_config(
        json!([signal_leg(1, "RELIANCE", "both")]),
        json!({}),
    ));
    let entry = json!({"action": "long_entry", "leg_id": 1}).to_string();
    let o =
        t.m.handle_webhook(&token, entry.as_bytes(), None, None)
            .await;
    assert_eq!(o.status, 200, "{:?}", o);
    let run = t.row(sid).current_run_id.unwrap();
    let id = t.orders(run)[0].broker_order_id.clone().unwrap();
    t.frame(&id, "complete", 10, 1000.0).await;
    let k = t.m.kill_switch(&t.row(sid)).await.unwrap();
    assert_eq!(k.message, "Webhook locked; exit fills pending");
    assert_eq!(t.gw.actions(), vec!["BUY", "SELL"]);
    t.fill_last_exit(run, 990.0).await;
    assert!(t.run(run).stopped_at.is_some());
    let o =
        t.m.handle_webhook(&token, entry.as_bytes(), None, None)
            .await;
    assert_eq!((o.status, o.result.as_str()), (403, "rejected_locked"));
    assert_eq!(t.gw.placed().len(), 2);
}

/// A broker session that is away: the webhook is locked, the answer says the
/// stop is pending, and the exits go out once the session is back.
#[tokio::test]
async fn without_a_broker_session_the_stop_waits_for_it() {
    let t = t();
    let sid = t.default_strategy();
    t.m.store.set_live_enabled(sid, USER, true).unwrap();
    let r = t.m.start_run(sid, USER, "live", "manual", None).await;
    let run = r.run_id.unwrap();
    t.m.apply_fill(run, 1, Some(100.0), true, FillOpts::default())
        .await;
    t.gw.unauthorised.store(true, Ordering::SeqCst);
    let k = t.m.kill_switch(&t.row(sid)).await.unwrap();
    assert!(!k.run_stopped && k.stop_pending, "{:?}", k);
    assert!(t.row(sid).webhook_locked);
    assert_eq!(t.gw.actions(), vec!["SELL"]);
    t.gw.unauthorised.store(false, Ordering::SeqCst);
    t.m.reconcile_pending_stops().await;
    assert_eq!(t.gw.actions(), vec!["SELL", "BUY"]);
}
