//! The server build's runner host: OpenScript live runs in QuickJS inside
//! this process, with no window (docs/server-build.md, W4).
//!
//! The desktop runs each live run in a hidden window (`window.rs`) loading
//! the runner page. The server has no window, so [`EmbeddedHost`] runs the
//! same `openalgo-script` engine, the same version from the same lockfile,
//! in QuickJS through `rquickjs`: the runner bundle (`src/runner/embedded.ts`
//! built into `dist/runner-embedded.js`) drives the same `Driver` over the
//! same transport as the page, and its requests reach the runner's channel
//! in process. The rest of the runner (bars, orders, Pause and Stop, logs)
//! is unchanged: it cannot tell the two hosts apart.
//!
//! One runtime and one thread per run (`openscript-<run>`): QuickJS sets the
//! memory limit, the collector and the interrupt handler per runtime, and a
//! runtime runs on one thread, so a run that loops or grows without end is
//! stopped without touching any other. An interpreter running a bar is CPU
//! work, kept off the async runtime that serves HTTP and judges ticks.
//!
//! Short script jobs (`trading::script_jobs`) run the same way in a second
//! [`EmbeddedHost`], [`EmbeddedHost::for_jobs`]: its own places and threads, of
//! a lower priority than a live run's, and its own channel (`role`).
//!
//! - `script`: one runtime with its limits ([`ScriptRuntime`]), shared with
//!   the conformance tests.
//! - `budget`: the allocator that counts a run's memory.
//! - `intl`: the `Intl.DateTimeFormat` the engine needs, from `chrono-tz`.
//! - `event_loop`: timers and requests on the run's thread.
//! - `requests`: a request to the run's channel, answered in process.
//! - `run`: the thread's body.
//! - `limits`: what a run may use, and what the trader is told.
//! - `files`: read-only files for the conformance adapter (test support).

mod budget;
mod event_loop;
#[cfg(feature = "test-support")]
mod files;
mod intl;
mod limits;
mod requests;
mod role;
mod run;
mod script;

pub use limits::{RunLimits, ScriptStop};
pub use script::ScriptRuntime;

use super::host::{fragment_of, Launch, RunnerHost};
use crate::state::AppState;
use event_loop::{Event, CHANNEL_SIZE};
use parking_lot::Mutex;
use requests::PageChannel;
use role::Role;
use run::RunStart;
use script::Watch;
use std::collections::HashMap;
use std::sync::mpsc;
use std::sync::{Arc, Weak};
use tokio::runtime::{Handle, RuntimeFlavor};
use tokio::task::JoinHandle;

/// The runner bundle's name in the built interface (`dist/`).
pub const BUNDLE: &str = "runner-embedded.js";

/// Native stack above what the interpreter may use, for the host's own
/// frames on the run's thread.
const THREAD_STACK_MARGIN: usize = 4 * 1024 * 1024;

/// What a start is told when this build holds no runner bundle.
const NO_BUNDLE: &str = "The strategy could not be started because this copy of the OpenAlgo server was built without its strategy engine. Install a release build of the OpenAlgo server.";

/// One open run.
struct RunSlot {
    watch: Arc<Watch>,
    wake: mpsc::SyncSender<Event>,
    thread: std::thread::JoinHandle<()>,
    /// Disconnected once the thread has ended.
    ended: mpsc::Receiver<()>,
    ending: Arc<Mutex<Option<JoinHandle<()>>>>,
}

/// Runs each live run's engine on a thread of its own.
pub struct EmbeddedHost {
    app: Weak<AppState>,
    runtime: Handle,
    limits: RunLimits,
    bundle: Option<Arc<str>>,
    role: &'static Role,
    runs: Mutex<HashMap<String, RunSlot>>,
}

/// The bundle built into this binary.
fn built_in() -> Option<Arc<str>> {
    crate::server::spa::asset(BUNDLE)
        .and_then(|bytes| String::from_utf8(bytes.into_owned()).ok())
        .map(Arc::from)
}

impl EmbeddedHost {
    /// The server's host: the default limits and the bundle built into
    /// this binary. `runtime` answers the runs' requests.
    pub fn new(app: &Arc<AppState>, runtime: Handle) -> Self {
        Self::with(app, runtime, RunLimits::default(), built_in())
    }

    /// A host with these limits and this bundle (`None`: starts refused).
    pub fn with(
        app: &Arc<AppState>,
        runtime: Handle,
        limits: RunLimits,
        bundle: Option<Arc<str>>,
    ) -> Self {
        Self::of_role(&role::LIVE, app, runtime, limits, bundle)
    }

    /// The server's host of short script jobs, apart from its live runs.
    pub fn for_jobs(app: &Arc<AppState>, runtime: Handle) -> Self {
        Self::for_jobs_with(app, runtime, RunLimits::of_a_job(), built_in())
    }

    /// As [`EmbeddedHost::for_jobs`], with these limits and this bundle.
    pub fn for_jobs_with(
        app: &Arc<AppState>,
        runtime: Handle,
        limits: RunLimits,
        bundle: Option<Arc<str>>,
    ) -> Self {
        Self::of_role(&role::JOBS, app, runtime, limits, bundle)
    }

    fn of_role(
        role: &'static Role,
        app: &Arc<AppState>,
        runtime: Handle,
        limits: RunLimits,
        bundle: Option<Arc<str>>,
    ) -> Self {
        Self {
            app: Arc::downgrade(app),
            runtime,
            limits,
            bundle,
            role,
            runs: Mutex::new(HashMap::new()),
        }
    }

    fn start(&self, launch: &Launch) -> Result<RunSlot, String> {
        let Some((run_id, token)) = fragment_of(&launch.page) else {
            return Err(
                "The strategy could not be started because its page address is not valid."
                    .to_string(),
            );
        };
        let bundle = self.bundle.clone().ok_or_else(|| NO_BUNDLE.to_string())?;
        let app = self.app.upgrade().ok_or_else(|| {
            "The strategy could not be started because OpenAlgo is shutting down.".to_string()
        })?;
        let channel = PageChannel::new(
            (self.role.router)(app),
            self.runtime.clone(),
            self.role.prefix(&run_id),
        );
        let (sender, events) = mpsc::sync_channel(CHANNEL_SIZE);
        let (ended_tx, ended) = mpsc::channel::<()>();
        let watch = Arc::new(Watch::default());
        let ending = Arc::new(Mutex::new(None));
        let start = RunStart {
            run_id: run_id.clone(),
            token,
            role: self.role,
            file: launch.script.clone(),
            bundle,
            limits: self.limits.clone(),
            channel,
            watch: watch.clone(),
            sender: sender.clone(),
            events,
            ending: ending.clone(),
        };
        let thread = std::thread::Builder::new()
            .name(format!("openscript-{}", run_id))
            .stack_size(self.limits.stack_bytes + THREAD_STACK_MARGIN)
            .spawn(move || {
                let _ended = ended_tx;
                run::run(start);
            })
            .map_err(|e| {
                tracing::error!("Could not start the thread for {}: {}", run_id, e);
                "The strategy could not be started because the server could not start a thread for it. Check the server's free memory and try again.".to_string()
            })?;
        Ok(RunSlot {
            watch,
            wake: sender,
            thread,
            ended,
            ending,
        })
    }

    /// Stop a run and wait, within the bound, for its thread to end.
    fn finish(&self, run_id: &str, slot: RunSlot) {
        slot.watch.stop();
        let _ = slot.wake.try_send(Event::Wake);
        match slot.ended.recv_timeout(self.limits.close_within) {
            Err(mpsc::RecvTimeoutError::Timeout) => {
                tracing::warn!(
                    "The strategy engine for {} did not stop within {} s; it stops on its own",
                    run_id,
                    self.limits.close_within.as_secs()
                );
            }
            _ => {
                if slot.thread.join().is_err() {
                    tracing::error!("The strategy engine for {} failed as it stopped", run_id);
                }
            }
        }
        // The run's last word to the runner, if it is still on its way. Not
        // when this close is that word's own end of the run: aborting it
        // would cut the runner's teardown short.
        if let Some(task) = slot.ending.lock().take() {
            if tokio::task::try_id() != Some(task.id()) {
                task.abort();
            }
        }
    }

    /// Forget runs whose threads ended on their own and nobody closed.
    fn reap(&self) {
        let ended: Vec<(String, RunSlot)> = {
            let mut runs = self.runs.lock();
            let ids: Vec<String> = runs
                .iter()
                .filter(|(_, s)| s.thread.is_finished())
                .map(|(id, _)| id.clone())
                .collect();
            ids.into_iter()
                .filter_map(|id| runs.remove(&id).map(|s| (id, s)))
                .collect()
        };
        for (id, slot) in ended {
            self.finish(&id, slot);
        }
    }
}

/// Do `work`, which waits for a run's thread to end, without holding up the
/// app: the runner closes a run from an async worker, and on a server with
/// one CPU that worker also serves every request and judges every tick. A
/// runtime of one thread (the tests') has no other worker to hand over to.
fn off_the_worker<R>(work: impl FnOnce() -> R) -> R {
    let several = Handle::try_current()
        .is_ok_and(|runtime| runtime.runtime_flavor() == RuntimeFlavor::MultiThread);
    if several {
        tokio::task::block_in_place(work)
    } else {
        work()
    }
}

impl RunnerHost for EmbeddedHost {
    fn open(&self, launch: &Launch) -> Result<(), String> {
        off_the_worker(|| self.reap());
        // Counted and taken under one hold, so starts at the same time
        // cannot pass the cap together. A run opened again takes its own
        // place.
        let replaced = {
            let mut runs = self.runs.lock();
            let others = runs
                .iter()
                .filter(|(id, s)| **id != launch.run_id && !s.thread.is_finished())
                .count();
            if others >= self.limits.max_runs {
                return Err(limits::too_many_runs(self.limits.max_runs));
            }
            let slot = self.start(launch)?;
            runs.insert(launch.run_id.clone(), slot)
        };
        if let Some(old) = replaced {
            off_the_worker(|| self.finish(&launch.run_id, old));
        }
        Ok(())
    }

    fn close(&self, run_id: &str) {
        let slot = self.runs.lock().remove(run_id);
        if let Some(slot) = slot {
            off_the_worker(|| self.finish(run_id, slot));
        }
    }

    fn open_count(&self) -> usize {
        self.runs
            .lock()
            .values()
            .filter(|s| !s.thread.is_finished())
            .count()
    }

    fn busy(&self, run_id: &str) -> bool {
        self.runs
            .lock()
            .get(run_id)
            .is_some_and(|s| s.watch.working())
    }
}

impl Drop for EmbeddedHost {
    fn drop(&mut self) {
        let runs: Vec<(String, RunSlot)> = self.runs.lock().drain().collect();
        for (id, slot) in runs {
            self.finish(&id, slot);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    /// A run whose thread takes `needs` to end once it is asked to.
    fn slow_run(needs: Duration) -> RunSlot {
        let watch = Arc::new(Watch::default());
        let (wake, events) = mpsc::sync_channel(CHANNEL_SIZE);
        let (ended_tx, ended) = mpsc::channel::<()>();
        let seen = watch.clone();
        let thread = std::thread::spawn(move || {
            let _ended = ended_tx;
            while !seen.stopped() {
                let _ = events.recv();
            }
            std::thread::sleep(needs);
        });
        RunSlot {
            watch,
            wake,
            thread,
            ended,
            ending: Arc::default(),
        }
    }

    /// One worker, as on a server with one CPU: while a run is closing,
    /// the rest of the app goes on, and the close still waits for the run.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn closing_a_run_does_not_hold_up_the_app() {
        let host = Arc::new(EmbeddedHost {
            app: Weak::new(),
            runtime: Handle::current(),
            limits: RunLimits::default(),
            bundle: None,
            role: &role::LIVE,
            runs: Mutex::new(HashMap::new()),
        });
        let needs = Duration::from_millis(600);
        host.runs.lock().insert("slow".into(), slow_run(needs));
        let begun = Arc::new(AtomicBool::new(false));
        let over = Arc::new(AtomicBool::new(false));
        let closing = tokio::spawn({
            let (host, begun, over) = (host.clone(), begun.clone(), over.clone());
            async move {
                let asked = Instant::now();
                begun.store(true, Ordering::SeqCst);
                host.close("slow");
                over.store(true, Ordering::SeqCst);
                asked.elapsed()
            }
        });
        let rest_of_the_app = tokio::spawn(async move {
            while !begun.load(Ordering::SeqCst) {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            for _ in 0..10 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            !over.load(Ordering::SeqCst)
        });
        assert!(rest_of_the_app.await.unwrap(), "it waited for the close");
        assert!(closing.await.unwrap() >= needs);
        assert_eq!(host.open_count(), 0);
    }
}
