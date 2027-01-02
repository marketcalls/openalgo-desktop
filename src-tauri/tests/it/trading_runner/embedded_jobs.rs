//! Short script jobs on the server build's engine, beside live runs: the real
//! bundle in QuickJS, real scripts compiled in it, bars from Historify. A
//! backtest is answered while every live place is taken; one that loops or grows
//! without end is stopped; and no live run is the worse for any of it.

use super::embedded::{embedded, replayed_good_run, trades_its_next_bar, until, WAIT};
use super::*;
use crate::embedded_runner::runner_bundle;
use crate::script_jobs::{store_days, Probe};
use openalgo_desktop_lib::state::AppState;
use openalgo_desktop_lib::trading::runner::embedded::{EmbeddedHost, RunLimits};
use openalgo_desktop_lib::trading::script_jobs::{Places, Stop, IN_PROCESS_AT_ONCE};
use std::time::Instant;
use tokio_util::sync::CancellationToken;

/// Bought at the open of 8 January and sold at the open of the 11th.
const TWO_ORDERS: &str = "version 1\nstrategy(\"Two orders\", capital = 100000, qty = 10)\nif bar.index == 1\n    buy(tag = \"Up\")\nif bar.index == 4\n    close(tag = \"Up\")\n";

/// Minutes of work over ten bars, each within the engine's own limit on a loop.
const SLOW: &str = "version 1\nstrategy(\"Slow\", capital = 100000, qty = 1)\nwork = 0.0\nfor i = 1 to 1_900_000\n    work += i\nplot(work, \"Work\")\n";

/// Keeps a million numbers from its first bar.
const HOARD: &str = "version 1\nstrategy(\"Hoard\", capital = 100000, qty = 1)\nvar kept: array<number> = []\nfor i = 1 to 1_000_000\n    push(kept, close)\nplot(size(kept), \"Held\")\n";

/// The jobs' own host in the server's own way, with `memory_bytes` for one.
fn jobs_host(ctx: &Arc<AppState>, memory_bytes: usize) -> Arc<EmbeddedHost> {
    let host = Arc::new(EmbeddedHost::for_jobs_with(
        ctx,
        tokio::runtime::Handle::current(),
        RunLimits {
            memory_bytes,
            ..RunLimits::of_a_job()
        },
        Some(runner_bundle()),
    ));
    ctx.trading.jobs.set_host(host.clone(), IN_PROCESS_AT_ONCE);
    host
}

/// A backtest of `script` over ten stored days, with this long to do it.
fn backtest(script: &str, time: Duration) -> Arc<Probe> {
    let mut probe = Probe::new(Places::Backtest);
    probe.bounds.time = time;
    probe.bounds.answer_bytes = 1_000_000;
    probe.job = json!({
        "script": script, "symbol": "SBIN", "exchange": "NSE", "interval": "D",
        "from": 0, "to": 4_102_444_800_000_i64, "capital": 100_000, "size": null,
        "facts": null, "charges": null,
    });
    Arc::new(probe)
}

async fn run(ctx: &Arc<AppState>, probe: Arc<Probe>) -> Result<Value, Stop> {
    let cancel = CancellationToken::new();
    ctx.trading.jobs.run(ctx, probe, &cancel).await
}

const MEMORY: usize = 256 * 1024 * 1024;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_backtest_is_answered_while_every_live_place_is_taken() {
    let (t, live) = embedded(RunLimits {
        max_runs: 1,
        ..RunLimits::default()
    })
    .await;
    let id = replayed_good_run(&t).await;
    store_days(&t.h, "SBIN", 15);
    let host = jobs_host(&t.h.ctx, MEMORY);

    let got = run(&t.h.ctx, backtest(TWO_ORDERS, WAIT)).await.unwrap();
    assert_eq!(got["outcome"], "done", "{}", got);
    let trades = got["trades"].as_array().unwrap();
    assert_eq!(trades.len(), 1, "{}", got);
    // The store's days open at 100 and one more each day; the period begins on
    // the sixth day, 105. Bar 1 decides, bar 2 fills.
    assert_eq!(trades[0][4], 107.0);
    assert_eq!(trades[0][5], 110.0);
    assert_eq!(got["summary"]["netProfit"], 30.0);

    // Nothing is left of it, and the live run goes on.
    assert_eq!(host.open_count(), 0);
    assert_eq!(live.open_count(), 1);
    trades_its_next_bar(&t, &id).await;
    t.h.ctx.trading.runner.pause(&id).unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_backtest_ended_at_its_limit_leaves_a_live_runs_next_bar_on_time() {
    let (t, live) = embedded(RunLimits::default()).await;
    let id = replayed_good_run(&t).await;
    store_days(&t.h, "SBIN", 15);
    let host = jobs_host(&t.h.ctx, MEMORY);
    let limit = Duration::from_secs(8);
    let (ctx, begun) = (t.h.ctx.clone(), Instant::now());
    let working = tokio::spawn(async move { run(&ctx, backtest(SLOW, limit)).await });
    until(WAIT, "the backtest's thread", || host.open_count() == 1).await;
    tokio::time::sleep(Duration::from_secs(2)).await;

    // In the middle of it the live run has its bar and its order, far within
    // what one bar may take.
    let asked = Instant::now();
    trades_its_next_bar(&t, &id).await;
    let took = asked.elapsed();
    assert!(took < RunLimits::default().bar_budget, "{:?}", took);
    assert!(!working.is_finished());

    let stopped = working.await.unwrap();
    assert_eq!(stopped, Err(Stop::TimedOut(limit)));
    assert!(begun.elapsed() < limit + Duration::from_secs(5));
    assert_eq!(host.open_count(), 0);
    assert_eq!(live.open_count(), 1);
    assert!(t.h.ctx.trading.runner.is_running(&id));
    t.h.ctx.trading.runner.pause(&id).unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_backtest_that_outgrows_its_memory_is_stopped_alone() {
    let (t, live) = embedded(RunLimits::default()).await;
    let id = replayed_good_run(&t).await;
    store_days(&t.h, "SBIN", 15);
    let host = jobs_host(&t.h.ctx, 24 * 1024 * 1024);
    let stopped = run(&t.h.ctx, backtest(HOARD, WAIT)).await;
    assert_eq!(stopped, Err(Stop::OutOfMemory));
    assert_eq!((host.open_count(), live.open_count()), (0, 1));
    trades_its_next_bar(&t, &id).await;
    t.h.ctx.trading.runner.pause(&id).unwrap();

    // The place is free again.
    jobs_host(&t.h.ctx, MEMORY);
    let got = run(&t.h.ctx, backtest(TWO_ORDERS, WAIT)).await.unwrap();
    assert_eq!(got["outcome"], "done", "{}", got);
}

/// A kind the page has no code for is an answer too, and at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_job_the_page_cannot_do_fails_at_once() {
    let (t, _live) = embedded(RunLimits::default()).await;
    let host = jobs_host(&t.h.ctx, MEMORY);
    let mut probe = Probe::new(Places::Backtest);
    probe.job = json!(null);
    let begun = Instant::now();
    assert_eq!(run(&t.h.ctx, Arc::new(probe)).await, Err(Stop::Failed));
    assert!(begun.elapsed() < Duration::from_secs(30));
    assert_eq!(host.open_count(), 0);
}

/// What the engine needs in this process, for the limit on bars
/// (`agent::backtest::limits`): an EMA crossover with a stop, as the skill writes
/// one. Read the times nextest prints beside the names.
mod measured {
    use super::*;
    use crate::script_jobs::store_minutes;

    const EMA: &str = "version 1\nstrategy(\"EMA\", capital = 1000000, qty = 10)\nfast = ema(close, 20)\nslow = ema(close, 50)\nif crossUp(fast, slow) and pos.isFlat\n    buy(tag = \"Up\")\nif pos.isLong and (crossDown(fast, slow) or close <= pos.avgPrice * 0.99)\n    close(tag = \"Up\")\n";

    async fn of(bars: usize) {
        let (t, _live) = embedded(RunLimits::default()).await;
        store_minutes(&t.h, "SBIN", bars);
        let host = jobs_host(&t.h.ctx, MEMORY);
        let mut probe = Probe::new(Places::Backtest);
        probe.bounds.time = Duration::from_secs(300);
        probe.bounds.bars = 100_000;
        probe.bounds.answer_bytes = usize::MAX;
        probe.interval = "1m".into();
        probe.job = json!({
            "script": EMA, "symbol": "SBIN", "exchange": "NSE", "interval": "1m",
            "from": 0, "to": 4_102_444_800_000_i64, "capital": 1_000_000, "size": null,
            "facts": null, "charges": null,
        });
        let begun = Instant::now();
        let got = run(&t.h.ctx, Arc::new(probe)).await.unwrap();
        let took = begun.elapsed();
        assert_eq!(got["outcome"], "done");
        assert_eq!(got["equity"].as_array().unwrap().len(), bars);
        assert!(got["trades"].as_array().unwrap().len() > bars / 1_000);
        assert_eq!(host.open_count(), 0);
        println!("{} bars in {:?}", bars, took);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn bars_1000() {
        of(1_000).await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn bars_5000() {
        of(5_000).await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn bars_20000() {
        of(20_000).await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn bars_50000() {
        of(50_000).await;
    }
}
