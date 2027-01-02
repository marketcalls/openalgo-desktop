//! What an [`EmbeddedHost`](super::EmbeddedHost)'s runs are: live runs, or short
//! script jobs. Everything else about a run in this process is the same.

use super::limits::ScriptStop;
use crate::state::AppState;
use axum::Router;
use serde_json::{json, Value};
use std::sync::Arc;

pub(super) struct Role {
    /// The bundle's function that runs one (`src/runner/embedded.ts`).
    pub entry: &'static str,
    /// Where the paths of one begin, before its id.
    paths: &'static str,
    pub router: fn(Arc<AppState>) -> Router,
    /// What the app is told of a run its host stopped: the path after the run's
    /// own, and the body. `None` for one that was closed.
    pub last_word: fn(&ScriptStop, &str) -> Option<(&'static str, Value)>,
    /// Whether its thread gives way to the rest of the app.
    pub gives_way: bool,
}

impl Role {
    pub fn prefix(&self, run_id: &str) -> String {
        format!("{}{}/", self.paths, urlencoding::encode(run_id))
    }
}

pub(super) static LIVE: Role = Role {
    entry: "startRun",
    paths: "/openscript/runner/host/",
    router: crate::server::routes::openscript_runner::page_router,
    last_word: |stop, file| {
        let sentence = stop.sentence(file)?;
        Some(("ended", json!({ "message": sentence })))
    },
    gives_way: false,
};

pub(super) static JOBS: Role = Role {
    entry: "startJob",
    paths: "/openscript/job/host/",
    router: crate::server::routes::openscript_runner::jobs::page_router,
    last_word: |stop, _| {
        let why = match stop {
            ScriptStop::Stopped => return None,
            ScriptStop::OutOfMemory => "memory",
            ScriptStop::OverBudget { .. } | ScriptStop::Ended | ScriptStop::Failed(_) => "failed",
        };
        Some(("result", json!({ "stopped": why })))
    },
    gives_way: true,
};

/// Lower the priority of the calling thread: on a server with one processor a
/// live run's bar, an order and a page are served before a job's next step.
#[cfg(target_os = "linux")]
pub(super) fn give_way() {
    // SAFETY: setpriority takes three numbers and touches no memory of ours.
    // On Linux the priority belongs to the thread, and 0 is the calling one.
    let refused = unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, 10) } != 0;
    if refused {
        tracing::warn!(
            "A script job runs at the same priority as the rest of the server: {}",
            std::io::Error::last_os_error()
        );
    }
}

/// The server build is made for Linux; elsewhere it is only tested.
#[cfg(not(target_os = "linux"))]
pub(super) fn give_way() {}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_job_says_why_it_has_no_answer_on_its_own_channel() {
        let late = ScriptStop::OverBudget {
            budget: Duration::from_secs(1),
            replaying: true,
        };
        for (stop, why) in [
            (ScriptStop::OutOfMemory, "memory"),
            (late, "failed"),
            (ScriptStop::Ended, "failed"),
            (ScriptStop::Failed("x".into()), "failed"),
        ] {
            let word = (JOBS.last_word)(&stop, "backtest");
            assert_eq!(word, Some(("result", json!({ "stopped": why }))));
        }
        assert_eq!((JOBS.last_word)(&ScriptStop::Stopped, "backtest"), None);
        assert_eq!(JOBS.prefix("a b"), "/openscript/job/host/a%20b/");
        assert_eq!(LIVE.prefix("a"), "/openscript/runner/host/a/");
    }

    /// On its own thread: the priority is the thread's.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_job_gives_way_and_the_rest_of_the_app_does_not() {
        // SAFETY: getpriority takes two numbers and touches no memory of ours.
        let mine = || unsafe { libc::getpriority(libc::PRIO_PROCESS, 0) };
        let before = mine();
        let job = std::thread::spawn(move || {
            give_way();
            mine()
        });
        assert_eq!(job.join().unwrap(), before.max(10));
        assert_eq!(mine(), before);
    }
}
