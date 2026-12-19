//! The openscript conformance suite through the embedded runtime
//! (docs/server-build.md, W4 and W12): every case of the checkout the test
//! bundles were built from, one runtime per case as section 9 of
//! `spec/conformance.md` invokes an adapter once per case, through the
//! adapter's own libraries on this repository's copy of the engine.
//!
//! The cases are not in the npm package. CI checks out
//! `marketcalls/openscript` at the tag of the pinned engine version and
//! builds `build/openscript-embedded/conformance.js` from it.

use super::{built, runtime, TEST_BUDGET, TEST_BUNDLES};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Instant;

/// Cases the embedded runtime is allowed to answer other than `pass`, with
/// the reason. Empty: it passes every case the engine passes on Node.
const KNOWN_DIFFERENCES: &[(&str, &str)] = &[];

struct Suite {
    root: PathBuf,
    version: String,
    adapter: String,
}

fn suite() -> Suite {
    let about: Value = serde_json::from_str(&built(
        "build/openscript-embedded/conformance.json",
        TEST_BUNDLES,
    ))
    .unwrap();
    Suite {
        root: PathBuf::from(about["root"].as_str().unwrap()),
        version: about["version"].as_str().unwrap().to_string(),
        adapter: built("build/openscript-embedded/conformance.js", TEST_BUNDLES),
    }
}

/// Every case directory under `cases/`, relative to the checkout.
fn cases(root: &Path) -> Vec<String> {
    fn walk(root: &Path, rel: &str, out: &mut Vec<String>) {
        let mut entries: Vec<_> = std::fs::read_dir(root.join(rel))
            .unwrap()
            .map(|e| e.unwrap())
            .filter(|e| e.file_type().unwrap().is_dir())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        entries.sort();
        for name in entries {
            let path = format!("{}/{}", rel, name);
            if root.join(&path).join("case.json").exists() {
                out.push(path);
            } else {
                walk(root, &path, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(root, "cases", &mut out);
    out
}

/// What one case answered, and how long its runtime took.
struct Answered {
    case: String,
    result: Value,
    ms: u128,
}

/// One case in a fresh runtime, as the adapter is invoked once per case.
fn run_case(suite: &Suite, case: &str) -> Answered {
    let t = Instant::now();
    let rt = runtime();
    rt.read_only_files(&suite.root).unwrap();
    rt.evaluate(&suite.adapter, TEST_BUDGET).unwrap();
    let result = match rt.call_text("conformance.result", &[case], TEST_BUDGET) {
        Ok(text) => serde_json::from_str(&text).unwrap(),
        Err(e) => serde_json::json!({"id": case, "outcome": "error", "detail": format!("{:?}", e)}),
    };
    Answered {
        case: case.to_string(),
        result,
        ms: t.elapsed().as_millis(),
    }
}

/// A worker's stack: the runtime's limit and room for the test's frames,
/// as a run's thread has.
const WORKER_STACK: usize = 8 * 1024 * 1024;

/// Every case, on a few threads (a runtime per case, each on the thread
/// that made it), so the suite fits a test's time on a CI runner.
fn run_all(suite: &Suite, cases: &[String]) -> Vec<Answered> {
    let next = AtomicUsize::new(0);
    let answered = Mutex::new(Vec::new());
    let workers = std::thread::available_parallelism().map_or(2, |n| n.get().clamp(1, 4));
    std::thread::scope(|scope| {
        for _ in 0..workers {
            std::thread::Builder::new()
                .stack_size(WORKER_STACK)
                .spawn_scoped(scope, || loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    let Some(case) = cases.get(i) else { return };
                    let one = run_case(suite, case);
                    answered.lock().unwrap().push(one);
                })
                .unwrap();
        }
    });
    let mut all = answered.into_inner().unwrap();
    all.sort_by(|a, b| a.case.cmp(&b.case));
    all
}

#[test]
fn every_conformance_case_passes_in_the_embedded_runtime() {
    let suite = suite();
    let cases = cases(&suite.root);
    assert!(cases.len() >= 127, "the suite holds {} cases", cases.len());
    let started = Instant::now();
    let answered = run_all(&suite, &cases);
    let mut outcomes: BTreeMap<String, usize> = BTreeMap::new();
    let mut wrong = Vec::new();
    for a in &answered {
        let outcome = a.result["outcome"].as_str().unwrap_or("error").to_string();
        *outcomes.entry(outcome.clone()).or_default() += 1;
        let known = KNOWN_DIFFERENCES.iter().any(|(id, _)| *id == a.case);
        if outcome != "pass" && !known {
            wrong.push(a.result.to_string());
        }
    }
    let slowest = answered.iter().max_by_key(|a| a.ms).unwrap();
    eprintln!(
        "openscript {} conformance in the embedded runtime: {:?}, {} cases in {} ms, slowest {} at {} ms",
        suite.version,
        outcomes,
        answered.len(),
        started.elapsed().as_millis(),
        slowest.case,
        slowest.ms
    );
    assert_eq!(answered.len(), cases.len());
    assert!(
        wrong.is_empty(),
        "{} cases did not pass:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

#[test]
fn the_adapter_describes_the_engine_the_desktop_pins() {
    let suite = suite();
    let rt = runtime();
    rt.read_only_files(&suite.root).unwrap();
    rt.evaluate(&suite.adapter, TEST_BUDGET).unwrap();
    let described: Value = serde_json::from_str(
        &rt.call_text("conformance.describe", &[], TEST_BUDGET)
            .unwrap(),
    )
    .unwrap();
    let lock: Value = serde_json::from_str(
        &std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../package-lock.json"))
            .unwrap(),
    )
    .unwrap();
    let pinned = &lock["packages"]["node_modules/openalgo-script"]["version"];
    assert_eq!(&described["version"], pinned);
    assert_eq!(described["version"], suite.version.as_str());
    assert_eq!(described["profile"], "strategy");
}
