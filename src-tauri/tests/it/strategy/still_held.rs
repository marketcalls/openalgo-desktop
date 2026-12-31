//! `GET /positions/running`: a running strategy that holds a position does
//! not hear of a close from the Positions page or a chart. Its stop-loss,
//! target or square-off can then sell the same quantity again, so the page
//! asks first, from what the engine itself holds and not from the strategy
//! book.

use super::*;
use axum::http::StatusCode;
use openalgo_desktop_lib::events::OrderUpdate;

const MODES: [&str; 2] = ["live", "sandbox"];

fn other(mode: &str) -> &'static str {
    MODES[usize::from(mode == MODES[0])]
}

/// A strategy "ORB" with one short call, started in `mode`: its run.
async fn started(a: &App, mode: &str) -> (i64, i64) {
    a.ctx.reconciler.stop();
    let m = &a.ctx.strategy;
    let cfg = config("ORB", json!([short_call_leg()]), json!({}));
    let sid = m.store.create_strategy(USER, &cfg).unwrap().0.id;
    m.store.set_live_enabled(sid, USER, true).unwrap();
    a.ctx.sqlite.set_analyze_mode(mode == "sandbox").unwrap();
    m.start_run(sid, USER, mode, "manual", None).await;
    let run = m.store.list_open_runs().unwrap()[0].id;
    (sid, run)
}

async fn still_held(a: &App, mode: &str) -> Value {
    let (s, v) = a.get(&format!("/positions/running?mode={mode}")).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["mode"], mode);
    v
}

/// `stage`: what the strategy can do with it now, by which the question says
/// what can happen and where to close it.
fn orb(sid: i64, quantity: Value, stage: &str) -> Value {
    json!([{"kind": "strategy", "name": "ORB", "strategy_id": sid, "symbol": ATM_CE,
        "exchange": "NFO", "product": "NRML", "quantity": quantity, "stage": stage}])
}

/// The broker says this of the run's entry (SELL 65).
async fn entry_says(a: &App, run: i64, status: &str, filled: i64) {
    let m = &a.ctx.strategy;
    let id = m.store.list_orders(run).unwrap()[0].broker_order_id.clone();
    let id = id.unwrap();
    let update = OrderUpdate {
        orderid: id.clone(),
        action: "SELL".into(),
        quantity: 65.into(),
        order_status: status.into(),
        filled_quantity: filled.into(),
        average_price: 100.0,
        ..Default::default()
    };
    m.apply_update(&id, update).await;
}

/// Live only: a sandbox order fills by itself. The broker has the entry and
/// OpenAlgo has not heard of a fill yet: the position the trader closes may be
/// that fill.
#[tokio::test]
async fn a_strategy_is_named_from_its_entry_until_it_is_flat() {
    let a = app();
    let (sid, run) = started(&a, "live").await;
    let answer = still_held(&a, "live").await;
    assert_eq!(answer["held"], orb(sid, Value::Null, "entering"));
    assert_eq!(answer["unread"], json!([]));

    entry_says(&a, run, "open", 25).await;
    let held = still_held(&a, "live").await["held"].clone();
    assert_eq!(held, orb(sid, json!(-25), "entering"), "a part has filled");
    entry_says(&a, run, "complete", 65).await;
    let held = still_held(&a, "live").await["held"].clone();
    assert_eq!(held, orb(sid, json!(-65), "holds"));
    let sandbox = still_held(&a, "sandbox").await;
    assert_eq!(sandbox["held"], json!([]));

    // Its exit is at the broker: it holds the position until that fills.
    assert!(a.ctx.strategy.close_leg(run, 1, USER).await.ok);
    let held = still_held(&a, "live").await["held"].clone();
    assert_eq!(held, orb(sid, json!(-65), "leaving"));
    let exit = a.ctx.strategy.store.list_orders(run).unwrap().remove(1);
    let id = exit.broker_order_id.unwrap();
    let filled = OrderUpdate {
        orderid: id.clone(),
        action: "BUY".into(),
        quantity: 65.into(),
        order_status: "complete".into(),
        filled_quantity: 65.into(),
        average_price: 90.0,
        ..Default::default()
    };
    a.ctx.strategy.apply_update(&id, filled).await;
    assert_eq!(still_held(&a, "live").await["held"], json!([]), "flat");
    a.ctx.shutdown().await;
}

#[tokio::test]
async fn each_mode_names_its_own_runs() {
    for mode in MODES {
        let a = app();
        let (sid, run) = started(&a, mode).await;
        a.ctx
            .strategy
            .apply_fill(run, 1, Some(100.0), true, FillOpts::default())
            .await;
        let held = still_held(&a, mode).await["held"].clone();
        assert_eq!(held, orb(sid, json!(-65), "holds"), "{mode}");
        assert_eq!(still_held(&a, other(mode)).await["held"], json!([]));
        a.ctx.shutdown().await;
    }
}

/// Its entry was sent and never answered: it may hold the position.
#[tokio::test]
async fn an_entry_without_an_answer_may_be_a_position() {
    use openalgo_desktop_lib::brokers::mock::AfterSend;
    let a = app();
    a.mock
        .after_send
        .lock()
        .push_back((AfterSend::Dropped, "open"));
    let (sid, _) = started(&a, "live").await;
    let answer = still_held(&a, "live").await;
    let held = orb(sid, Value::Null, "unanswered");
    assert_eq!(answer["held"], held, "{answer}");
    a.ctx.shutdown().await;
}

/// The broker refused the entry, so nothing is held and nothing waits.
#[tokio::test]
async fn a_refused_entry_is_not_named() {
    let a = app();
    let (_, run) = started(&a, "live").await;
    entry_says(&a, run, "rejected", 0).await;
    assert_eq!(still_held(&a, "live").await["held"], json!([]));
    a.ctx.shutdown().await;
}

/// Nothing watches a run that could not be read back after a restart, and it
/// sends nothing. It is named for the contracts it traded only: the trader is
/// told to close those, and was asked about every other position too.
#[tokio::test]
async fn a_run_that_could_not_be_read_back_is_named_for_its_own_contracts() {
    use openalgo_desktop_lib::strategy::recovery::recover_run;
    let a = app();
    let m = &a.ctx.strategy;
    let (sid, run) = started(&a, "live").await;
    // An exit that works while its entry never filled: whose it is cannot be
    // told.
    let ambiguous = format!(
        "INSERT INTO sm_strategy_order (run_id, leg_id, kind, position_ref, broker_order_id, \
         symbol, exchange, action, qty, pricetype, status, placed_at) SELECT run_id, leg_id, \
         'exit_sl', position_ref, 'X-1', symbol, exchange, 'BUY', qty, 'MARKET', 'open', \
         placed_at FROM sm_strategy_order WHERE run_id = {run}"
    );
    m.store.execute_raw(&ambiguous).unwrap();
    m.state.clear(run);
    let read_back = recover_run(m, run).await;
    assert!(!read_back.ok && !read_back.finalised, "{read_back:?}");
    let answer = still_held(&a, "live").await;
    assert_eq!(answer["held"], orb(sid, Value::Null, "unwatched"));
    assert_eq!(answer["unread"], json!([]));
    a.ctx.shutdown().await;
}

/// A run OpenAlgo has no state of just now, though nothing failed (it is being
/// read back), is named as one of which nothing is known, never left out.
#[tokio::test]
async fn a_run_without_a_state_is_named() {
    let a = app();
    let (sid, run) = started(&a, "live").await;
    entry_says(&a, run, "complete", 65).await;
    a.ctx.strategy.state.clear(run);
    let answer = still_held(&a, "live").await;
    assert_eq!(answer["held"], json!([]));
    let unread = json!([{"kind": "strategy", "name": "ORB", "strategy_id": sid}]);
    assert_eq!(answer["unread"], unread);
    a.ctx.shutdown().await;
}

/// A run opened through another account sends nothing through this one, and
/// the positions shown are this one's.
#[tokio::test]
async fn a_run_of_another_account_is_not_named() {
    let a = app();
    let (_, run) = started(&a, "live").await;
    entry_says(&a, run, "complete", 65).await;
    let moved = "UPDATE sm_strategy_run SET broker_account = 'ZZ9999' WHERE id = ?1";
    a.ctx.sqlite.conn().unwrap().execute(moved, [run]).unwrap();
    let answer = still_held(&a, "live").await;
    assert_eq!(
        (&answer["held"], &answer["unread"]),
        (&json!([]), &json!([]))
    );
    a.ctx.shutdown().await;
}

/// "Nothing is held" is never the answer to a read that failed.
#[tokio::test]
async fn runs_that_cannot_be_read_are_an_error() {
    let a = app();
    started(&a, "live").await;
    let away = "ALTER TABLE sm_strategy_run RENAME TO sm_strategy_run_away";
    a.ctx.sqlite.conn().unwrap().execute_batch(away).unwrap();
    let (s, v) = a.get("/positions/running?mode=live").await;
    assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE, "{v}");
    assert_eq!(v["status"], "error");
    let said = v["message"].as_str().unwrap();
    assert!(said.contains("could not read"), "{said}");
    for named in ["", "?mode=", "?mode=analyze"] {
        let (s, _) = a.get(&format!("/positions/running{named}")).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{named}");
    }
    a.ctx.shutdown().await;
}
