//! The server build's embedded OpenScript runner (docs/server-build.md, W4):
//! the runtime it gives each run, held to Node's `Intl`, to the openscript
//! conformance cases and to its limits. The live runs themselves are in
//! `trading_runner/embedded.rs`, beside the runner's other tests.
//!
//! The scripts evaluated here are built, never committed:
//! `npm run build:runner-embedded` (the runner bundle, `dist/`) and
//! `node scripts/openscript-embedded/build-test-bundles.mjs <openscript
//! checkout>` (the compiler and the conformance adapter, `build/`). CI's
//! server-build job builds both before the tests.

mod conformance;
mod intl;
mod limits;

use openalgo_desktop_lib::trading::runner::embedded::{RunLimits, ScriptRuntime};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// A generous budget for a test's call into a script.
pub(crate) const TEST_BUDGET: Duration = Duration::from_secs(300);

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")
}

/// A script built for these tests, or a failure saying how to build it.
pub(crate) fn built(path: &str, how: &str) -> String {
    let at = repo().join(path);
    std::fs::read_to_string(&at).unwrap_or_else(|e| {
        panic!(
            "{} is not built ({}). Build it with: {}",
            at.display(),
            e,
            how
        )
    })
}

/// The runner bundle the server embeds.
pub(crate) fn runner_bundle() -> Arc<str> {
    Arc::from(built(
        "dist/runner-embedded.js",
        "npm run build:runner-embedded",
    ))
}

const TEST_BUNDLES: &str =
    "node scripts/openscript-embedded/build-test-bundles.mjs <openscript checkout>";

/// A runtime as a run gets one.
pub(crate) fn runtime() -> ScriptRuntime {
    ScriptRuntime::new(&RunLimits::default()).expect("a runtime")
}

/// The canonical compiled program of an OpenScript source, as the chart's
/// console saves it.
pub(crate) fn compile(name: &str, source: &str) -> String {
    let rt = runtime();
    rt.evaluate(
        &built("build/openscript-embedded/compile.js", TEST_BUNDLES),
        TEST_BUDGET,
    )
    .expect("the compiler loads");
    rt.call_text("compile.compile", &[name, source], TEST_BUDGET)
        .expect("the script compiles")
}
