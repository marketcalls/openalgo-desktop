//! One backtest engine, not two, in the server build as well: the Agent's run
//! over bars in Historify, in the embedded engine with the bundle the server
//! ships, makes the trades of the cases the chart's Backtest panel is held to
//! (`src/runner/backtestCases.test.ts`, the same file).

use crate::broker_support::sbin;
use crate::embedded_runner::runner_bundle;
use crate::webui_support::{ist, H};
use chrono::DateTime;
use chrono_tz::Asia::Kolkata;
use openalgo_desktop_lib::agent::backtest::order::Order;
use openalgo_desktop_lib::agent::backtest::result::Done;
use openalgo_desktop_lib::agent::backtest::{self, Ran};
use openalgo_desktop_lib::brokers::common::symbols::SymToken;
use openalgo_desktop_lib::brokers::types::Candle;
use openalgo_desktop_lib::historify::db;
use openalgo_desktop_lib::trading::runner::embedded::{EmbeddedHost, RunLimits};
use openalgo_desktop_lib::trading::script_jobs::IN_PROCESS_AT_ONCE;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

const CASES: &str = include_str!("../fixtures/agent_backtest/cases.json");

#[derive(Deserialize)]
struct Cases {
    bars: HashMap<String, Series>,
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Series {
    interval: String,
    first: i64,
    step: i64,
    rows: Vec<[f64; 4]>,
}

#[derive(Deserialize)]
struct Case {
    name: String,
    bars: String,
    lot: i32,
    capital: f64,
    size: Option<f64>,
    from: Option<i64>,
    script: String,
    trades: Value,
    net: f64,
    end: Option<f64>,
}

/// Historify makes every minute series of its bars of one minute: one of them at
/// the start of each bar here gives the same bar back.
fn store(h: &H, series: &Series) {
    let kept = match series.interval.as_str() {
        "D" => "D",
        _ => "1m",
    };
    let bars: Vec<Candle> = series
        .rows
        .iter()
        .zip(0i64..)
        .map(|([open, high, low, close], i)| Candle {
            timestamp: series.first + i * series.step,
            open: *open,
            high: *high,
            low: *low,
            close: *close,
            volume: 1_000,
            oi: 0,
        })
        .collect();
    let now = h.ctx.now().naive_utc();
    h.ctx
        .historify
        .db
        .mutate(|c| db::upsert_bars(c, "SBIN", "NSE", kept, &bars, now))
        .unwrap();
}

fn order(case: &Case, series: &Series) -> Order {
    let first = series.first + case.from.unwrap_or(0) * series.step;
    let first = DateTime::from_timestamp(first, 0).unwrap();
    let start = first.with_timezone(&Kolkata).date_naive();
    Order {
        code: case.script.clone(),
        symbol: "SBIN".into(),
        exchange: "NSE".into(),
        interval: series.interval.clone(),
        start,
        end: start + chrono::Days::new(30),
        capital: case.capital,
        size: case.size,
        charges: true,
        benchmark: None,
    }
}

/// As it is shown: two engines may differ in the last bit of a sum.
fn money(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

/// The trades as the file writes them.
fn trades(done: &Done) -> Vec<Value> {
    let closed_by = |trade: usize| {
        let mut out = done
            .fills
            .iter()
            .filter(|f| f.trade() == trade && f.is_exit());
        out.next_back().map(|fill| fill.tag().to_string())
    };
    let rows = done.trades.iter().enumerate();
    rows.map(|(i, trade)| {
        json!([
            if trade.is_long() { "long" } else { "short" },
            money(trade.units()),
            money(trade.entry()),
            trade.exit().map(money),
            money(trade.gross()),
            money(trade.own_charges()),
            closed_by(i),
        ])
    })
    .collect()
}

/// Every number of a JSON value as a float: the file writes `10` and a run `10.0`.
fn in_floats(value: &Value) -> Value {
    match value {
        Value::Number(n) => json!(n.as_f64()),
        Value::Array(all) => all.iter().map(in_floats).collect(),
        other => other.clone(),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_servers_engine_makes_the_charts_trades() {
    let all: Cases = serde_json::from_str(CASES).unwrap();
    assert!(all.cases.len() >= 5);
    for case in &all.cases {
        let series = &all.bars[&case.bars];
        let h = H::at(ist(2026, 10, 5, 10, 0));
        h.setup();
        h.session(true);
        h.ctx.load_symbol_cache(vec![SymToken {
            lot_size: case.lot,
            ..sbin()
        }]);
        store(&h, series);
        let host = Arc::new(EmbeddedHost::for_jobs_with(
            &h.ctx,
            tokio::runtime::Handle::current(),
            RunLimits::of_a_job(),
            Some(runner_bundle()),
        ));
        h.ctx.trading.jobs.set_host(host, IN_PROCESS_AT_ONCE);

        let order = order(case, series);
        let (done, read) = match backtest::run(&h.ctx, &order, &CancellationToken::new()).await {
            Ran::Done(done, read) => (done, read),
            other => panic!("{}: {:?}", case.name, other),
        };
        assert_eq!(read.source, "Historify");
        assert_eq!(
            Value::from(trades(&done)),
            in_floats(&case.trades),
            "{}",
            case.name
        );
        assert_eq!(money(done.summary.net_profit), case.net, "{}", case.name);
        let end = done.equity.last().unwrap().1;
        let wanted = case.end.unwrap_or(case.capital + case.net);
        assert_eq!(money(end), wanted, "{}", case.name);
    }
}
