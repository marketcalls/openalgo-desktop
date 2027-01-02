//! The size of a crypto contract is kept with the position, for when the
//! broker stops listing it (web test/test_sandbox_contract_size.py,
//! openalgo#2908).
//!
//! A list holds the contracts that still trade. An expired one is gone at the
//! next download, and a position that then settles at a size of 1 books its
//! profit a thousand times too large.

use crate::sandbox_support;

use openalgo_desktop_lib::sandbox::{
    ModifyRequest, SmartOrderRequest, SymbolMeta, SymbolSource, Tick,
};
use parking_lot::Mutex;
use rust_decimal::Decimal;
use sandbox_support::*;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;

const FUTURE: &str = "LEDGERBTC12OCT26FUT";
const PERPETUAL: &str = "LEDGERBTCUSD.P";
const CAPITAL: &str = "10000000";
const SIZE_UNKNOWN: &str = "The size of this contract is not known: the broker no longer lists it, and the position was opened before sizes were kept. Its profit cannot be worked out, so it stays open and keeps its margin until the broker lists the contract again. A sandbox reset closes it and frees the margin";

/// A broker whose list of crypto contracts changes from one download to the
/// next; the Indian instruments stay.
struct Broker {
    crypto: Mutex<HashMap<String, SymbolMeta>>,
}

impl SymbolSource for Broker {
    fn lookup(&self, symbol: &str, exchange: &str) -> Option<SymbolMeta> {
        if exchange == "CRYPTO" {
            self.crypto.lock().get(symbol).cloned()
        } else {
            symbols().lookup(symbol, exchange)
        }
    }
}

impl Broker {
    fn list(&self, symbol: &str, size: &str) {
        let meta = SymbolMeta {
            contract_value: d(size),
            ..SymbolMeta::default()
        };
        self.crypto.lock().insert(symbol.to_string(), meta);
    }

    fn drop_from_list(&self, symbol: &str) {
        self.crypto.lock().remove(symbol);
    }
}

/// An account in the afternoon of the future's expiry day, with both
/// contracts listed at a thousandth of a coin.
fn account() -> (Env, Arc<Broker>) {
    let broker = Arc::new(Broker {
        crypto: Mutex::default(),
    });
    broker.list(FUTURE, "0.001");
    broker.list(PERPETUAL, "0.001");
    let env = Env::with_symbols("2026-10-12 14:00:00", broker.clone());
    (env, broker)
}

async fn trade(env: &Env, what: (&str, &str, &str), (action, quantity, price): (&str, i64, &str)) {
    let (symbol, exchange, product) = what;
    env.ltp(symbol, exchange, price);
    let id = place(
        env,
        req(symbol, exchange, action, quantity, "MARKET", product),
    )
    .await;
    assert_eq!(env.status(&id).await, "complete");
}

const FUTURE_NRML: (&str, &str, &str) = (FUTURE, "CRYPTO", "NRML");
const PERPETUAL_NRML: (&str, &str, &str) = (PERPETUAL, "CRYPTO", "NRML");
const RELIANCE_CNC: (&str, &str, &str) = ("RELIANCE", "NSE", "CNC");

/// Write columns of the only position, as an earlier version left them.
fn change(env: &Env, set: &str) {
    let changed = env
        .sb
        .db()
        .with_conn(|c| c.execute(&format!("UPDATE sandbox_positions SET {set}"), []));
    assert_eq!(changed.unwrap(), 1);
}

/// The next day: every contract of the 12th has expired.
async fn settle(env: &Env) {
    env.set_time("2026-10-13 10:00:00");
    env.sb.square_off_now().await.unwrap();
}

/// Quantity, margin and kept size of a position.
async fn held(
    env: &Env,
    (symbol, exchange, product): (&str, &str, &str),
) -> (i64, Decimal, Option<Decimal>) {
    let row = env.sb.position_row(symbol, exchange, product).await;
    let row = row.unwrap().unwrap();
    (row.quantity.whole(), row.margin_blocked, row.contract_value)
}

async fn assert_books(env: &Env, used: &str, realized: &str) {
    let funds = env.sb.funds_row().await.unwrap().unwrap();
    assert_eq!(
        (funds.used_margin, funds.realized_pnl),
        (d(used), d(realized))
    );
    assert_eq!(
        funds.available_balance + funds.used_margin,
        d(CAPITAL) + d(realized)
    );
    env.assert_margin_consistent().await;
}

/// The position book's only row.
async fn book(env: &Env) -> Value {
    let book = serde_json::to_value(env.sb.positionbook().await.unwrap()).unwrap();
    assert_eq!(book["data"].as_array().unwrap().len(), 1, "{book}");
    book["data"][0].clone()
}

#[tokio::test]
async fn a_contract_the_broker_dropped_settles_at_its_own_size() {
    for (action, profit) in [("BUY", "2"), ("SELL", "-2")] {
        let (env, broker) = account();
        trade(&env, FUTURE_NRML, (action, 20, "100")).await;
        change(&env, "ltp = '200'");
        broker.drop_from_list(FUTURE);
        env.sb.keep_contract_sizes();
        settle(&env).await;
        let (quantity, margin, _) = held(&env, FUTURE_NRML).await;
        assert_eq!((quantity, margin), (0, Decimal::ZERO), "{action}");
        assert_books(&env, "0", profit).await;
        env.shutdown().await;
    }
}

#[tokio::test]
async fn a_settled_position_is_dated_to_its_expiry_day() {
    let (env, _broker) = account();
    trade(&env, FUTURE_NRML, ("BUY", 20, "100")).await;
    settle(&env).await;
    let row = env.sb.position_row(FUTURE, "CRYPTO", "NRML").await;
    let row = row.unwrap().unwrap();
    assert_eq!(row.quantity, 0);
    assert!(
        row.updated_at.starts_with("2026-10-12 00:00:00"),
        "{}",
        row.updated_at
    );
    env.shutdown().await;
}

#[tokio::test]
async fn a_position_from_before_gets_its_size_at_the_start_and_keeps_its_time() {
    let (env, broker) = account();
    trade(&env, FUTURE_NRML, ("BUY", 20, "100")).await;
    let earlier = "2026-10-11 09:00:00.000000";
    change(
        &env,
        &format!("ltp = '200', contract_value = NULL, updated_at = '{earlier}'"),
    );
    env.sb.keep_contract_sizes();
    let row = env.sb.position_row(FUTURE, "CRYPTO", "NRML").await;
    let row = row.unwrap().unwrap();
    assert_eq!(
        (row.contract_value, row.updated_at.as_str()),
        (Some(d("0.001")), earlier)
    );
    broker.drop_from_list(FUTURE);
    settle(&env).await;
    assert_books(&env, "0", "2").await;
    env.shutdown().await;
}

#[tokio::test]
async fn a_size_known_nowhere_is_never_guessed() {
    let (env, broker) = account();
    trade(&env, FUTURE_NRML, ("BUY", 20, "100")).await;
    change(&env, "ltp = '200', contract_value = NULL");
    let before = held(&env, FUTURE_NRML).await;
    broker.drop_from_list(FUTURE);
    env.sb.keep_contract_sizes();
    settle(&env).await;

    let row = book(&env).await;
    assert_eq!(
        (&row["message"], &row["waiting"], &row["lot_size"]),
        (&json!(SIZE_UNKNOWN), &json!(true), &Value::Null)
    );
    assert_eq!(row["pnlpercent"], json!(0.0));
    assert_eq!(held(&env, FUTURE_NRML).await, before);
    assert_books(&env, &before.1.to_string(), "0").await;

    broker.list(FUTURE, "0.001");
    settle(&env).await;
    assert_eq!(held(&env, FUTURE_NRML).await.0, 0);
    assert_books(&env, "0", "2").await;
    env.shutdown().await;
}

#[tokio::test]
async fn a_closing_fill_and_the_mark_use_the_kept_size() {
    let (env, broker) = account();
    trade(&env, PERPETUAL_NRML, ("BUY", 20, "100")).await;
    broker.list(PERPETUAL, "1");
    env.ltp(PERPETUAL, "CRYPTO", "200");

    let row = book(&env).await;
    assert_eq!(
        (
            &row["pnl"],
            &row["pnlpercent"],
            &row["lot_size"],
            &row["message"],
            &row["waiting"]
        ),
        (
            &json!(2.0),
            &json!(100.0),
            &json!(0.001),
            &json!(""),
            &json!(false)
        )
    );
    let realized = |env: &Env| {
        let sb = env.sb.clone();
        async move { sb.funds_row().await.unwrap().unwrap().realized_pnl }
    };
    trade(&env, PERPETUAL_NRML, ("SELL", 5, "200")).await;
    assert_eq!(realized(&env).await, d("0.5"));
    trade(&env, PERPETUAL_NRML, ("SELL", 25, "200")).await;
    assert_eq!(realized(&env).await, d("2"));
    let (quantity, _, size) = held(&env, PERPETUAL_NRML).await;
    assert_eq!((quantity, size), (-10, Some(Decimal::ONE)));
    env.assert_margin_consistent().await;
    env.shutdown().await;
}

#[tokio::test]
async fn a_price_does_not_mark_a_position_whose_size_is_not_known() {
    let (env, broker) = account();
    trade(&env, PERPETUAL_NRML, ("BUY", 20, "100")).await;
    change(&env, "contract_value = NULL");
    broker.drop_from_list(PERPETUAL);
    env.ltp(PERPETUAL, "CRYPTO", "200");

    let row = book(&env).await;
    assert_eq!(
        (&row["pnl"], &row["ltp"], &row["message"]),
        (&json!(0.0), &json!(100.0), &json!(SIZE_UNKNOWN))
    );
    let tick = Tick::new(PERPETUAL, "CRYPTO", d("200"));
    env.sb.on_tick(tick).await.unwrap();
    let row = env.sb.position_row(PERPETUAL, "CRYPTO", "NRML").await;
    let row = row.unwrap().unwrap();
    assert_eq!(
        (row.pnl, row.pnl_percent, row.ltp),
        (Decimal::ZERO, Decimal::ZERO, Some(d("100")))
    );
    env.shutdown().await;
}

#[tokio::test]
async fn closing_by_hand_says_why_a_size_that_is_not_known_keeps_it_open() {
    let (env, broker) = account();
    trade(&env, FUTURE_NRML, ("BUY", 20, "100")).await;
    change(&env, "contract_value = NULL");
    broker.drop_from_list(FUTURE);
    let before = held(&env, FUTURE_NRML).await;

    let exit = SmartOrderRequest {
        symbol: FUTURE.into(),
        exchange: "CRYPTO".into(),
        product: "NRML".into(),
        action: "BUY".into(),
        price_type: "MARKET".into(),
        strategy: "UI Exit Position".into(),
        ..SmartOrderRequest::default()
    };
    let by_page = env.sb.place_smart_order(exit).await.unwrap_err();
    let by_api = env.sb.close_position(FUTURE, "CRYPTO", "NRML").await;
    for refused in [by_page, by_api.unwrap_err()] {
        assert_eq!(
            (refused.message.as_str(), refused.http_status),
            (SIZE_UNKNOWN, 400)
        );
    }
    assert_eq!(held(&env, FUTURE_NRML).await, before);

    // An order in a contract nobody holds is only not listed.
    let refused = env
        .sb
        .place_order(req("NOSUCHUSDFUT", "CRYPTO", "BUY", 1, "MARKET", "NRML"))
        .await
        .unwrap_err();
    assert_eq!(refused.message, "Symbol NOSUCHUSDFUT not found on CRYPTO");
    env.shutdown().await;
}

/// An exit that rested while the broker dropped the contract is refused when
/// its price comes, and nothing is booked at a guessed size.
#[tokio::test]
async fn a_resting_exit_does_not_close_a_position_whose_size_is_not_known() {
    let (env, broker) = account();
    trade(&env, PERPETUAL_NRML, ("BUY", 20, "100")).await;
    let exit = req(PERPETUAL, "CRYPTO", "SELL", 20, "LIMIT", "NRML");
    let exit = place(&env, limit(exit, "300")).await;
    change(&env, "contract_value = NULL");
    broker.drop_from_list(PERPETUAL);
    let before = held(&env, PERPETUAL_NRML).await;

    let tick = Tick::new(PERPETUAL, "CRYPTO", d("300"));
    env.sb.on_tick(tick).await.unwrap();
    let order = env.sb.order_row(&exit).await.unwrap().unwrap();
    assert_eq!(order.order_status.as_str(), "rejected");
    assert_eq!(order.rejection_reason.as_deref(), Some(SIZE_UNKNOWN));
    assert_eq!(held(&env, PERPETUAL_NRML).await, before);
    assert_books(&env, &before.1.to_string(), "0").await;
    env.shutdown().await;
}

/// The margin of a changed order cannot be worked out without a size, and at a
/// size of 1 it would be a thousand times too large.
#[tokio::test]
async fn an_order_in_a_contract_the_broker_dropped_keeps_its_terms_and_its_margin() {
    let (env, broker) = account();
    env.ltp(PERPETUAL, "CRYPTO", "100");
    let entry = req(PERPETUAL, "CRYPTO", "BUY", 20, "LIMIT", "NRML");
    let entry = place(&env, limit(entry, "90")).await;
    assert_eq!(env.used().await, d("0.18"));
    broker.drop_from_list(PERPETUAL);

    let more = ModifyRequest {
        quantity: Some(40.into()),
        ..ModifyRequest::default()
    };
    let refused = env.sb.modify_order(&entry, more).await.unwrap_err();
    assert_eq!(
        refused.message,
        "The margin for the new quantity and price could not be worked out. The order is unchanged."
    );
    assert_eq!(
        env.sb.order_row(&entry).await.unwrap().unwrap().quantity,
        20
    );
    assert_books(&env, "0.18", "0").await;

    // Its fill opens a position that holds what the order reserved.
    let tick = Tick::new(PERPETUAL, "CRYPTO", d("90"));
    env.sb.on_tick(tick).await.unwrap();
    assert_eq!(env.status(&entry).await, "complete");
    assert_eq!(held(&env, PERPETUAL_NRML).await, (20, d("0.18"), None));
    assert_books(&env, "0.18", "0").await;
    env.shutdown().await;
}

/// Web test_gthread_sandbox_squareoff.py::test_a_position_the_broker_does_not_offer_waits_and_closes_when_one_does,
/// with a broker switch in place of its patched lookup.
#[tokio::test]
async fn a_position_the_broker_does_not_offer_waits_and_closes_when_one_does() {
    struct Switched(Mutex<bool>);
    impl SymbolSource for Switched {
        fn lookup(&self, symbol: &str, exchange: &str) -> Option<SymbolMeta> {
            let indian = *self.0.lock();
            symbols()
                .lookup(symbol, exchange)
                .filter(|_| indian == (exchange != "CRYPTO"))
        }
    }
    let broker = Arc::new(Switched(Mutex::new(true)));
    let env = Env::with_symbols("2026-10-12 14:00:00", broker.clone());
    trade(&env, ("RELIANCE", "NSE", "MIS"), ("BUY", 50, "1000")).await;
    env.set_time("2026-10-12 15:16:00");

    *broker.0.lock() = false;
    for _ in 0..2 {
        let swept = env.sb.square_off_now().await.unwrap();
        assert_eq!((swept.closed_positions, swept.failed_closures), (0, 0));
    }
    assert_eq!(env.qty("RELIANCE", "NSE", "MIS").await, 50);
    assert_eq!(env.rec.count("sandbox.auto_squareoff"), 0);
    let row = book(&env).await;
    assert_eq!(
        (&row["waiting"], &row["message"], &row["lot_size"]),
        (&json!(true), &json!(""), &json!(1.0))
    );

    *broker.0.lock() = true;
    let swept = env.sb.square_off_now().await.unwrap();
    assert_eq!((swept.closed_positions, swept.failed_closures), (1, 0));
    assert_eq!(env.qty("RELIANCE", "NSE", "MIS").await, 0);
    env.shutdown().await;
}

// ---------------------------------------------------------------------------
// The cost report
// ---------------------------------------------------------------------------

async fn report(env: &Env) -> Value {
    let range = env.sb.report_range(None, None).unwrap();
    env.sb.cost_report(range).await.unwrap()
}

fn turnovers(report: &Value) -> HashMap<String, Value> {
    let rows = report["trades"].as_array().unwrap();
    rows.iter()
        .map(|t| {
            (
                t["symbol"].as_str().unwrap().to_string(),
                t["turnover"].clone(),
            )
        })
        .collect()
}

#[tokio::test]
async fn the_turnover_counts_the_contract_size_and_keeps_it() {
    let (env, broker) = account();
    trade(&env, FUTURE_NRML, ("BUY", 20, "500")).await;
    trade(&env, RELIANCE_CNC, ("BUY", 10, "100")).await;
    broker.drop_from_list(FUTURE);
    env.sb.keep_contract_sizes();

    let r = report(&env).await;
    let expected = |future: Value| {
        HashMap::from([
            (FUTURE.to_string(), future),
            ("RELIANCE".to_string(), json!(1000.0)),
        ])
    };
    assert_eq!(turnovers(&r), expected(json!(10.0)));
    let mut segments: Vec<f64> = r["by_segment"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["turnover"].as_f64().unwrap())
        .collect();
    segments.sort_by(f64::total_cmp);
    assert_eq!(segments, [10.0, 1000.0]);
    assert_eq!(r["by_day"][0]["turnover"], json!(1010.0));
    assert_eq!(r["totals"]["turnover"], json!(1010.0));
    assert_eq!(r["trades_without_turnover"], json!(0));

    // Every trade as an earlier version wrote it.
    env.sb
        .db()
        .with_conn(|c| c.execute("UPDATE sandbox_trades SET contract_value = NULL", []))
        .unwrap();
    let r = report(&env).await;
    assert_eq!(turnovers(&r), expected(Value::Null));
    assert_eq!(r["totals"]["turnover"], json!(1000.0));
    assert_eq!(r["trades_without_turnover"], json!(1));

    broker.list(FUTURE, "0.001");
    env.sb.keep_contract_sizes();
    let r = report(&env).await;
    assert_eq!(r["totals"]["turnover"], json!(1010.0));
    assert_eq!(r["trades_without_turnover"], json!(0));
    env.shutdown().await;
}

#[tokio::test]
async fn an_indian_position_has_no_size_and_books_as_before() {
    let (env, _broker) = account();
    trade(&env, RELIANCE_CNC, ("BUY", 10, "100")).await;
    env.sb.keep_contract_sizes();
    assert_eq!(held(&env, RELIANCE_CNC).await.2, None);
    let traded: Option<String> = env
        .sb
        .db()
        .with_conn(|c| {
            c.query_row("SELECT contract_value FROM sandbox_trades", [], |r| {
                r.get(0)
            })
        })
        .unwrap();
    assert_eq!(traded, None);
    let row = book(&env).await;
    assert_eq!(
        (&row["lot_size"], &row["message"], &row["waiting"]),
        (&json!(1.0), &json!(""), &json!(false))
    );
    trade(&env, RELIANCE_CNC, ("SELL", 10, "110")).await;
    assert_eq!(env.available().await, d(CAPITAL) + d("100"));
    env.shutdown().await;
}
