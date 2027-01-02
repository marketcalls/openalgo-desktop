//! Live runs on the server build's embedded engine (docs/server-build.md,
//! W4): the real runner bundle in QuickJS, a real compiled program, the
//! runner and its page routes as the app has them, and the fake destination
//! of this file's parent. Bars come in, the strategy's order goes to the
//! sandbox, and Pause ends the run and its thread. A run that loops or
//! grows without end is stopped with its sentence while another carries on.

use super::*;
use crate::embedded_runner::{compile, runner_bundle};
use openalgo_desktop_lib::trading::runner::embedded::{EmbeddedHost, RunLimits};
use std::time::Instant;

/// Buys on every bar that closes up (every bar of the fake history).
const UP_CLOSE: &str =
    "version 1\n\nstrategy(\"Up close\", overlay = true, qty = 1)\n\nif close > open\n    buy()\n";

/// Never finishes its first bar.
const SPIN: &str = "version 1\n\nstrategy(\"Spin\", qty = 1)\n\nspins = 0.0\nwhile close > 0\n    spins += 1\nplot(spins, \"Spins\")\n";

/// Holds an array at the engine's element ceiling from its first bar.
const HOARD: &str = "version 1\n\nstrategy(\"Hoard\", qty = 1)\n\nvar kept: array<number> = []\nfor i = 1 to 1_000_000\n    push(kept, close)\nplot(size(kept), \"Held\")\n";

/// Orders nothing at all from bar `index` on, which the engine refuses
/// (OS7004): the script stops on that bar.
fn stops_on_bar(index: usize) -> String {
    format!(
        "version 1\n\nstrategy(\"Stops\", qty = 1)\n\nif bar.index >= {index}\n    buy(qty = 0)\n"
    )
}

/// Reads another instrument, which this engine does not load (OS6006).
const NOT_LOADED: &str = "version 1\n\nstrategy(\"Other\", qty = 1)\n\nx = req.symbol(\"NSE:INFY\", \"1m\", close)\nplot(x, \"x\")\n";

/// Takes about a tenth of a second over every bar, and buys on bar 102
/// only.
const HEAVY: &str = "version 1\n\nstrategy(\"Heavy\", qty = 1)\n\nwork = 0.0\nfor i = 1 to 15_000\n    work += i\nplot(work, \"Work\")\nif bar.index == 102\n    buy()\n";
/// The live bars up to and with bar 102, after the three replayed.
const HEAVY_LIVE_BARS: u64 = 100;

/// Never finishes its first live bar.
const SPINS_LIVE: &str = "version 1\n\nstrategy(\"Spins live\", qty = 1)\n\nspins = 0.0\nwhile bar.index >= 3\n    spins += 1\nplot(spins, \"Spins\")\n";

pub(super) const WAIT: Duration = Duration::from_secs(120);

/// A run that ended is not running a moment later. Far below the heartbeat
/// (60 s here), which ends a run nothing answers for with another reason.
const AT_ONCE: Duration = Duration::from_secs(15);

/// The runner with the embedded host instead of the recording one.
pub(super) async fn embedded(limits: RunLimits) -> (T, Arc<EmbeddedHost>) {
    embedded_with(limits, runner_bundle()).await
}

/// As [`embedded`], running `bundle` in place of the runner's own.
async fn embedded_with(limits: RunLimits, bundle: Arc<str>) -> (T, Arc<EmbeddedHost>) {
    let t = setup().await;
    let host = Arc::new(EmbeddedHost::with(
        &t.h.ctx,
        tokio::runtime::Handle::current(),
        limits,
        Some(bundle),
    ));
    t.h.ctx.trading.runner.set_host(host.clone());
    (t, host)
}

/// Save `source` as `file` with its compiled program and deploy it on
/// `symbol`; answers the deployment.
async fn deploy_script(t: &T, file: &str, source: &str, symbol: &str) -> String {
    let program = compile(file, source);
    let (s, v) = t
        .call(
            Method::POST,
            &format!("/openscript/{}", file),
            Some(json!({"source": source, "program": program})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    let (s, v) = t
        .call(
            Method::POST,
            &format!("/openscript/runner/config/{}", file),
            Some(json!({"symbol": symbol, "exchange": "NSE", "interval": "1m", "product": "MIS"})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    v["settings"]["deployment"].as_str().unwrap().to_string()
}

/// Everything the run's logs say so far.
fn log_of(t: &T, run: &str) -> String {
    let dir = t.h.ctx.trading.runner.logs_dir().to_path_buf();
    let mut text = String::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if e.file_name().to_string_lossy().starts_with(run) {
            text.push_str(&std::fs::read_to_string(e.path()).unwrap_or_default());
        }
    }
    text
}

/// Wait, within `bound`, until `done` holds.
pub(super) async fn until(bound: Duration, what: &str, mut done: impl FnMut() -> bool) {
    let t = Instant::now();
    while !done() {
        assert!(t.elapsed() < bound, "waited {:?} for {}", bound, what);
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Start the up-close strategy on SBIN and wait for its replay.
pub(super) async fn replayed_good_run(t: &T) -> String {
    replayed_run(t, "t.oscript", UP_CLOSE).await
}

/// Start `source` on SBIN and wait for its replay.
async fn replayed_run(t: &T, file: &str, source: &str) -> String {
    let id = deploy_script(t, file, source, "SBIN").await;
    assert_eq!(t.start(&id).await["run"]["mode"], "sandbox");
    until(WAIT, "the replay", || {
        log_of(t, &id).contains("Replayed 3 bars of history")
    })
    .await;
    id
}

/// A new bar closes up: the run buys, and the order reaches the sandbox.
pub(super) async fn trades_its_next_bar(t: &T, id: &str) {
    t.fake.more_bars.store(1, Ordering::SeqCst);
    t.h.ctx.trading.runner.pump_once(id).await;
    until(WAIT, "the order", || {
        !t.fake.placed_on(RunMode::Sandbox).is_empty()
    })
    .await;
    let placed = t.fake.placed_on(RunMode::Sandbox);
    assert_eq!(placed.len(), 1, "{:?}", placed);
    assert_eq!(placed[0]["symbol"], "SBIN");
    assert_eq!(placed[0]["action"], "BUY");
    assert!(t.fake.placed_on(RunMode::Live).is_empty());
}

/// Start `source` beside a good run, wait for the host to stop it, and
/// answer its log; the good run still trades its next bar.
async fn stopped_beside_a_good_run(limits: RunLimits, file: &str, source: &str) -> String {
    let (t, host) = embedded(limits).await;
    let good = replayed_good_run(&t).await;
    let bad = deploy_script(&t, file, source, "INFY").await;
    t.start(&bad).await;
    until(WAIT, "the runaway run to be stopped", || {
        !t.h.ctx.trading.runner.is_running(&bad)
    })
    .await;
    let said = log_of(&t, &bad);
    assert!(t.h.ctx.trading.runner.is_running(&good));
    until(WAIT, "the stopped run's thread", || host.open_count() == 1).await;
    trades_its_next_bar(&t, &good).await;
    t.h.ctx.trading.runner.pause(&good).unwrap();
    assert_eq!(host.open_count(), 0);
    said
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_live_run_trades_its_new_bar_in_the_sandbox_and_pauses_cleanly() {
    let (t, host) = embedded(RunLimits::default()).await;
    // History is replayed in the engine and nothing is sent for it.
    let id = replayed_good_run(&t).await;
    assert_eq!(host.open_count(), 1);
    assert!(t.fake.placed.lock().is_empty());

    trades_its_next_bar(&t, &id).await;

    // Pause ends the run, its thread and nothing else.
    let (s, v) = t
        .call(
            Method::POST,
            &format!("/openscript/runner/pause/{}", id),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{}", v);
    assert_eq!(host.open_count(), 0);
    assert!(!t.h.ctx.trading.runner.is_running(&id));
    assert_eq!(t.fake.placed.lock().len(), 1);
}

/// Wait for `run` to end by itself, at once, and answer its log: it ended
/// once, and its thread with it.
async fn ended_at_once(t: &T, host: &EmbeddedHost, run: &str) -> String {
    until(AT_ONCE, "the run to end by itself", || {
        !t.h.ctx.trading.runner.is_running(run)
    })
    .await;
    until(AT_ONCE, "its thread to end", || host.open_count() == 0).await;
    // The run leaves the list first, then its log gets the reason.
    until(AT_ONCE, "its reason in the log", || {
        log_of(t, run).contains("=== Stopped: ")
    })
    .await;
    let said = log_of(t, run);
    assert_eq!(said.matches("=== Stopped: ").count(), 1, "{}", said);
    said
}

/// The session ended before it had told anyone, so the run was shown as
/// running, with nothing executing its bars or its exits, until the
/// heartbeat ended it 90 seconds later with another reason.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_script_that_stops_on_a_live_bar_ends_its_run_at_once_with_its_reason() {
    let (t, host) = embedded(RunLimits::default()).await;
    let id = replayed_run(&t, "stops.oscript", &stops_on_bar(3)).await;
    t.fake.more_bars.store(1, Ordering::SeqCst);
    t.h.ctx.trading.runner.pump_once(&id).await;
    let said = ended_at_once(&t, &host, &id).await;
    assert!(
        said.contains("=== Stopped: stops.oscript stopped on bar 3: OS7004 "),
        "{}",
        said
    );
    assert!(t.fake.placed.lock().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_script_that_stops_in_its_replay_ends_its_run_at_once_with_its_reason() {
    let (t, host) = embedded(RunLimits::default()).await;
    let id = deploy_script(&t, "stops.oscript", &stops_on_bar(1), "SBIN").await;
    t.start(&id).await;
    let said = ended_at_once(&t, &host, &id).await;
    assert!(
        said.contains("=== Stopped: stops.oscript stopped on bar 1: OS7004 "),
        "{}",
        said
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_script_the_engine_does_not_load_ends_its_run_at_once_with_its_reason() {
    let (t, host) = embedded(RunLimits::default()).await;
    let id = deploy_script(&t, "other.oscript", NOT_LOADED, "SBIN").await;
    t.start(&id).await;
    let said = ended_at_once(&t, &host, &id).await;
    assert!(
        said.contains("=== Stopped: other.oscript could not be loaded: OS6006 "),
        "{}",
        said
    );
}

/// The host's own half: a session that settles, or fails, having told
/// nobody still ends its run.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_session_that_settles_without_a_word_ends_its_run_at_once() {
    for settles in ["Promise.resolve()", "Promise.reject(new Error('gone'))"] {
        let bundle = format!("var openalgoRunner = {{ startRun: () => {} }};", settles);
        let (t, host) = embedded_with(RunLimits::default(), Arc::from(bundle)).await;
        let id = deploy_script(&t, "t.oscript", UP_CLOSE, "SBIN").await;
        t.start(&id).await;
        let said = ended_at_once(&t, &host, &id).await;
        assert!(
            said.contains(
                "=== Stopped: t.oscript was stopped because its run ended without a reason OpenAlgo could read. Nothing further was sent for it."
            ),
            "{}",
            said
        );
    }
}

/// Bars that arrived together (an outage) are executed in one call, each
/// with the bar limit to itself: the run was stopped, its position left
/// open, for "one bar" that took longer than it did.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_catch_up_of_many_bars_is_not_timed_as_one_bar() {
    let bar_budget = Duration::from_millis(1500);
    let (t, host) = embedded(RunLimits {
        bar_budget,
        ..RunLimits::default()
    })
    .await;
    let id = replayed_run(&t, "heavy.oscript", HEAVY).await;
    t.fake.more_bars.store(HEAVY_LIVE_BARS, Ordering::SeqCst);
    let began = Instant::now();
    t.h.ctx.trading.runner.pump_once(&id).await;
    until(WAIT, "the last bar's order", || {
        assert!(
            t.h.ctx.trading.runner.is_running(&id),
            "{}",
            log_of(&t, &id)
        );
        !t.fake.placed.lock().is_empty()
    })
    .await;
    let took = began.elapsed();
    assert!(took > bar_budget, "the catch-up took only {:?}", took);
    t.h.ctx.trading.runner.pause(&id).unwrap();
    assert_eq!(host.open_count(), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_live_bar_that_never_ends_is_stopped_at_the_bar_limit() {
    let (t, host) = embedded(RunLimits {
        bar_budget: Duration::from_secs(1),
        ..RunLimits::default()
    })
    .await;
    let id = replayed_run(&t, "spins.oscript", SPINS_LIVE).await;
    t.fake.more_bars.store(2, Ordering::SeqCst);
    t.h.ctx.trading.runner.pump_once(&id).await;
    let said = ended_at_once(&t, &host, &id).await;
    assert!(
        said.contains(
            "spins.oscript was stopped because one bar took longer than 1 seconds to run."
        ),
        "{}",
        said
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pause_during_a_long_catch_up_ends_the_run_at_once() {
    let (t, host) = embedded(RunLimits::default()).await;
    let id = replayed_run(&t, "heavy.oscript", HEAVY).await;
    t.fake.more_bars.store(HEAVY_LIVE_BARS, Ordering::SeqCst);
    t.h.ctx.trading.runner.pump_once(&id).await;
    until(WAIT, "the catch-up to begin", || host.busy(&id)).await;
    let asked = Instant::now();
    t.h.ctx.trading.runner.pause(&id).unwrap();
    assert!(
        asked.elapsed() < Duration::from_secs(2),
        "{:?}",
        asked.elapsed()
    );
    assert_eq!(host.open_count(), 0);
    // The last bar, the only one that orders, was never reached.
    assert!(t.fake.placed.lock().is_empty());
}

/// A replay may take up to two minutes and asks nothing meanwhile. The
/// heartbeat (90 s) used to end it first, as a page that stopped answering:
/// the replay's own limit and its sentence were never reached.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_heartbeat_leaves_a_run_at_work_to_its_own_limit() {
    let (t, host) = embedded(RunLimits {
        replay_budget: Duration::from_secs(4),
        ..RunLimits::default()
    })
    .await;
    t.h.ctx.trading.runner.set_options(RunnerOptions {
        heartbeat_timeout: Duration::from_secs(1),
        order_poll: Duration::from_millis(100),
        ..fast()
    });
    let id = deploy_script(&t, "spin.oscript", SPIN, "SBIN").await;
    t.start(&id).await;
    let said = ended_at_once(&t, &host, &id).await;
    assert!(
        said.contains("replaying its history took longer than 4 seconds"),
        "{}",
        said
    );
    assert!(!said.contains("stopped answering"), "{}", said);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_endless_loop_is_stopped_with_its_sentence_while_another_run_carries_on() {
    let said = stopped_beside_a_good_run(
        RunLimits {
            replay_budget: Duration::from_secs(3),
            ..RunLimits::default()
        },
        "spin.oscript",
        SPIN,
    )
    .await;
    assert!(
        said.contains(
            "spin.oscript was stopped because loading it and replaying its history took longer than 3 seconds."
        ),
        "{}",
        said
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_heap_without_end_is_stopped_with_its_sentence_while_another_run_carries_on() {
    let said = stopped_beside_a_good_run(
        RunLimits {
            memory_bytes: HOARD_LIMIT,
            ..RunLimits::default()
        },
        "hoard.oscript",
        HOARD,
    )
    .await;
    assert!(
        said.contains(
            "hoard.oscript was stopped because it needed more memory than one strategy may use on this server."
        ),
        "{}",
        said
    );
}

/// Security audit 2026-12-21, L10: the host runs at most `max_runs` at
/// once; one more is refused with its sentence before any thread starts,
/// and starts again once a run stops.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_run_more_than_the_host_runs_at_once_is_refused() {
    let (t, host) = embedded(RunLimits {
        max_runs: 1,
        ..RunLimits::default()
    })
    .await;
    let good = replayed_good_run(&t).await;
    let second = deploy_script(&t, "u.oscript", UP_CLOSE, "INFY").await;
    let (s, v) = t
        .call(
            Method::POST,
            &format!("/openscript/runner/start/{}", second),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT, "{}", v);
    assert!(
        v.to_string()
            .contains("1 strategies are already running on this server"),
        "{}",
        v
    );
    assert_eq!(host.open_count(), 1);
    assert!(!t.h.ctx.trading.runner.is_running(&second));
    t.h.ctx.trading.runner.pause(&good).unwrap();
    assert_eq!(host.open_count(), 0);
    t.start(&second).await;
    assert_eq!(host.open_count(), 1);
    t.h.ctx.trading.runner.pause(&second).unwrap();
}

/// Room for a run of the up-close strategy, and not for a million numbers.
const HOARD_LIMIT: usize = 24 * 1024 * 1024;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn starts_and_pauses_leave_no_thread_or_task_behind() {
    let (t, host) = embedded(RunLimits::default()).await;
    let id = deploy_script(&t, "t.oscript", UP_CLOSE, "SBIN").await;
    let tasks = t.h.ctx.task_count();
    for _ in 0..5 {
        t.start(&id).await;
        assert_eq!(host.open_count(), 1);
        t.h.ctx.trading.runner.pause(&id).unwrap();
        assert_eq!(host.open_count(), 0);
    }
    assert!(t.h.ctx.task_count() <= tasks);
    assert!(t.fake.placed.lock().is_empty());
}

/// Without a window, nothing from outside the process reaches a run's
/// channel, even with the run's own token; the runner's own call does.
#[cfg(not(feature = "runner-window"))]
#[tokio::test]
async fn the_page_channel_answers_only_the_runner_itself() {
    let t = setup().await;
    let id = t.deploy("SBIN").await;
    t.start(&id).await;
    let outside = Request::builder()
        .uri(format!("/openscript/runner/host/{}/spec", id))
        .header("accept", "application/json")
        .header("x-runner-token", t.token(&id))
        .body(Body::empty())
        .unwrap();
    let (s, _) = t.h.json(outside).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = t.page(Method::GET, &id, "spec", None).await;
    assert_eq!(s, StatusCode::OK);
    t.h.ctx.trading.runner.pause(&id).unwrap();
}
