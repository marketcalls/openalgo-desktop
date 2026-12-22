//! A run's runtime limits: a call that runs past its budget and a heap that
//! outgrows its ceiling are stopped by the host, uncatchably, and reported
//! as such, never as a script error.

use super::runner_bundle;
use openalgo_desktop_lib::trading::runner::embedded::{RunLimits, ScriptRuntime, ScriptStop};
use std::time::{Duration, Instant};

fn limited(memory_bytes: usize) -> ScriptRuntime {
    ScriptRuntime::new(&RunLimits {
        memory_bytes,
        ..RunLimits::default()
    })
    .unwrap()
}

#[test]
fn an_endless_loop_is_stopped_at_its_budget_even_inside_a_catch() {
    let rt = limited(64 * 1024 * 1024);
    let budget = Duration::from_millis(300);
    let t = Instant::now();
    let stopped = rt.evaluate("for (;;) { try { for (;;) {} } catch (e) {} }", budget);
    assert_eq!(
        stopped,
        Err(ScriptStop::OverBudget {
            budget,
            replaying: false
        })
    );
    assert!(t.elapsed() < Duration::from_secs(3), "{:?}", t.elapsed());
}

#[test]
fn a_heap_that_grows_without_end_is_stopped_even_inside_a_catch() {
    let rt = limited(32 * 1024 * 1024);
    let t = Instant::now();
    let stopped = rt.evaluate(
        "const kept = []; for (;;) { try { kept.push(new Array(100000).fill(1.5)); } catch (e) {} }",
        Duration::from_secs(60),
    );
    assert_eq!(stopped, Err(ScriptStop::OutOfMemory));
    assert!(t.elapsed() < Duration::from_secs(10), "{:?}", t.elapsed());
}

/// The refusal is caught and the call ends before the interpreter looks at
/// the run again: it still stops, at once and for that reason.
#[test]
fn a_call_that_catches_a_refused_allocation_is_still_stopped_for_memory() {
    let rt = limited(32 * 1024 * 1024);
    let stopped = rt.evaluate(
        "try { new ArrayBuffer(1e9) } catch (e) {}",
        Duration::from_secs(30),
    );
    assert_eq!(stopped, Err(ScriptStop::OutOfMemory));
}

/// A run refused memory is over: a later call, which fits in the memory
/// that is left, is refused too and never answers from what the run was
/// left with.
#[test]
fn a_run_refused_memory_answers_no_later_call() {
    let rt = limited(32 * 1024 * 1024);
    let budget = Duration::from_secs(30);
    let _ = rt.evaluate("try { new ArrayBuffer(1e9) } catch (e) {}", budget);
    assert_eq!(
        rt.call_text("eval", &["'after'"], budget),
        Err(ScriptStop::OutOfMemory)
    );
}

#[test]
fn deep_recursion_is_a_script_error_not_a_crash() {
    let rt = limited(64 * 1024 * 1024);
    let answer = rt.call_text(
        "eval",
        &["const f = (n) => f(n + 1) + 1; try { f(0); 'no' } catch (e) { e.name }"],
        Duration::from_secs(30),
    );
    assert_eq!(answer.unwrap(), "RangeError");
}

#[test]
fn a_script_error_is_reported_as_one() {
    let rt = limited(64 * 1024 * 1024);
    match rt.evaluate("null.x", Duration::from_secs(5)) {
        Err(ScriptStop::Failed(detail)) => assert!(detail.contains("null"), "{}", detail),
        other => panic!("{:?}", other),
    }
    // The runtime is still usable afterwards.
    assert_eq!(
        rt.call_text("eval", &["'still ' + 'here'"], Duration::from_secs(5)),
        Ok("still here".to_string())
    );
}

#[test]
fn every_sentence_names_the_strategy_and_says_nothing_further_was_sent() {
    let stops = [
        ScriptStop::OutOfMemory,
        ScriptStop::OverBudget {
            budget: Duration::from_secs(5),
            replaying: false,
        },
        ScriptStop::OverBudget {
            budget: Duration::from_secs(120),
            replaying: true,
        },
        ScriptStop::Ended,
        ScriptStop::Failed("detail for the log".into()),
    ];
    for stop in stops {
        let s = stop.sentence("Supertrend breakout").unwrap();
        assert!(
            s.starts_with("Supertrend breakout was stopped because"),
            "{}",
            s
        );
        assert!(s.contains("Nothing"), "{}", s);
        assert!(!s.contains("detail for the log"), "{}", s);
    }
    assert_eq!(ScriptStop::Stopped.sentence("x"), None);
}

/// The runner bundle and its engine, loaded as a run loads them, take a
/// small part of a run's memory and of its replay's time.
#[test]
fn the_runner_bundle_loads_in_a_small_part_of_a_runs_limits() {
    let limits = RunLimits::default();
    let rt = ScriptRuntime::new(&limits).unwrap();
    let empty = rt.heap_bytes();
    let bundle = runner_bundle();
    let t = Instant::now();
    rt.evaluate(&bundle, limits.replay_budget).unwrap();
    let took = t.elapsed();
    let loaded = rt.heap_bytes();
    eprintln!(
        "runner bundle: {} bytes; runtime {} KiB empty, {} KiB loaded; evaluated in {} ms",
        bundle.len(),
        empty / 1024,
        loaded / 1024,
        took.as_millis()
    );
    assert!(loaded < (limits.memory_bytes / 16) as i64, "{}", loaded);
    assert!(took < Duration::from_secs(5), "{:?}", took);
}
