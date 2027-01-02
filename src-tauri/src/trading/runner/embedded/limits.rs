//! What one run may use, and what the trader is told when it uses more.
//!
//! The host's limits are backstops sized above any script that runs on the
//! chart, never a second, stricter language: the engine's own limits (a
//! million array elements and the rest of its `DEFAULT_LIMITS`) are what a
//! script meets first.

use std::time::Duration;

/// One run's limits.
#[derive(Debug, Clone)]
pub struct RunLimits {
    /// Bytes the run's heap may hold at once.
    pub memory_bytes: usize,
    /// Bytes of native stack the interpreter may use (deep expressions):
    /// past it a script gets a `RangeError`, as in a browser. The thread
    /// running the runtime needs this much and room for its own frames
    /// (a run's thread is made with both).
    pub stack_bytes: usize,
    /// How long one call into the run may take while it loads the program
    /// and replays history.
    pub replay_budget: Duration,
    /// How long one bar may take once the run is live, and one call into it
    /// for anything else (an answer from the app, a timer). Bars that
    /// arrive together are timed one by one.
    pub bar_budget: Duration,
    /// How long closing a run waits for its thread to end.
    pub close_within: Duration,
    /// Runs open at once on this host: each may hold [`Self::memory_bytes`],
    /// so this many at their ceiling still fit the container's 2 GB and
    /// the unit's `MemoryMax=` with the app beside them (security audit
    /// 2026-12-21, L10).
    pub max_runs: usize,
}

impl Default for RunLimits {
    fn default() -> Self {
        Self {
            // About 30 times what the heaviest conformance case holds; a
            // run of a sample strategy over five days of minute bars holds
            // a few megabytes (docs/server-build.md, W4 measurements).
            memory_bytes: 256 * 1024 * 1024,
            // QuickJS's own default; a test thread's 2 MiB holds it too.
            stack_bytes: 1024 * 1024,
            replay_budget: Duration::from_secs(120),
            // Half the bar poll (`RunnerOptions::bar_poll`, 10 s).
            bar_budget: Duration::from_secs(5),
            close_within: Duration::from_secs(5),
            max_runs: 5,
        }
    }
}

impl RunLimits {
    /// A short script job's. Its own time limit is the job's
    /// (`trading::script_jobs`), which closes it; these end one whose job could
    /// not, a minute after the longest a job may take.
    pub fn of_a_job() -> Self {
        let longest = crate::trading::script_jobs::MAX_TIME + Duration::from_secs(60);
        Self {
            replay_budget: longest,
            bar_budget: longest,
            max_runs: crate::trading::script_jobs::IN_PROCESS_AT_ONCE,
            ..Self::default()
        }
    }
}

/// What a start is told when [`RunLimits::max_runs`] runs are already open.
pub(super) fn too_many_runs(max: usize) -> String {
    format!(
        "The strategy could not be started because {} strategies are already running on this \
         server, the most it runs at once. Stop one of them, then start this one.",
        max
    )
}

/// Why a run's engine was stopped by the host rather than by its script.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScriptStop {
    /// The run was closed (Pause, Stop, logout, shutdown).
    Stopped,
    /// It needed more memory than [`RunLimits::memory_bytes`].
    OutOfMemory,
    /// It ran past its budget, while it loaded and replayed history
    /// (`replaying`) or on one live bar.
    OverBudget { budget: Duration, replaying: bool },
    /// Its session settled without having been asked to end. The session
    /// tells the app itself why its script stopped, and the run is closed
    /// by then, so this is what is left when that word did not arrive.
    Ended,
    /// The script, the bundle or the engine failed; the detail is for the
    /// log, never for the trader.
    Failed(String),
}

impl ScriptStop {
    /// What the trader reads in the run's log and status, naming the
    /// strategy (`file`); `None` for a run the trader stopped.
    pub fn sentence(&self, file: &str) -> Option<String> {
        match self {
            Self::Stopped => None,
            Self::OutOfMemory => Some(format!(
                "{} was stopped because it needed more memory than one strategy may use on this server. Nothing further was sent for it. Shorten its history or simplify the script, then start it again.",
                file
            )),
            Self::OverBudget {
                budget,
                replaying: true,
            } => Some(format!(
                "{} was stopped because loading it and replaying its history took longer than {} seconds. Nothing was sent for it. Shorten its history or simplify the script, then start it again.",
                file,
                budget.as_secs()
            )),
            Self::OverBudget {
                budget,
                replaying: false,
            } => Some(format!(
                "{} was stopped because one bar took longer than {} seconds to run. Nothing further was sent for it. Simplify the script, then start it again.",
                file,
                budget.as_secs()
            )),
            Self::Ended => Some(format!(
                "{} was stopped because its run ended without a reason OpenAlgo could read. Nothing further was sent for it. Check what it holds, then start it again; if it stops again, send the server's log to support.",
                file
            )),
            Self::Failed(_) => Some(format!(
                "{} was stopped because the strategy engine on this server failed while running it. Nothing further was sent for it. Start it again; if it stops again, send the server's log to support.",
                file
            )),
        }
    }
}
