//! One run on its own thread: a runtime of its own, the runner bundle, the
//! run's session, and its end.
//!
//! The thread creates one QuickJS runtime with the run's limits, evaluates
//! the bundle and calls `openalgoRunner.startRun(run, token, host)`, then
//! drives the run's events until the session ends, the run is closed, or
//! the host stops it for memory or time. A run the host stopped ends as a
//! page that stopped ends: its channel's `/ended` with the trader's sentence.

use super::event_loop::{Event, EventLoop, Next};
use super::limits::{RunLimits, ScriptStop};
use super::requests::{PageCall, PageChannel};
use super::script::{ScriptRuntime, Watch};
use parking_lot::Mutex;
use rquickjs::promise::PromiseState;
use rquickjs::{Function, Object, Persistent, Promise};
use std::sync::mpsc::{Receiver, SyncSender};
use std::sync::Arc;
use std::time::Duration;
use tokio::task::JoinHandle;

/// How long the thread waits for an event before looking at the run again.
const IDLE: Duration = Duration::from_secs(30);

/// Everything a run's thread starts with.
pub(super) struct RunStart {
    pub run_id: String,
    pub token: String,
    /// The strategy's file, for what the trader is told.
    pub file: String,
    pub bundle: Arc<str>,
    pub limits: RunLimits,
    pub channel: PageChannel,
    pub watch: Arc<Watch>,
    pub sender: SyncSender<Event>,
    pub events: Receiver<Event>,
    /// The request that tells the runner a run the host stopped has ended;
    /// the host aborts it if the run is closed first.
    pub ending: Arc<Mutex<Option<JoinHandle<()>>>>,
}

/// The thread's body.
pub(super) fn run(start: RunStart) {
    let RunStart {
        run_id,
        token,
        file,
        bundle,
        limits,
        channel,
        watch,
        sender,
        events,
        ending,
    } = start;
    let lp = EventLoop::new(channel.clone(), sender, events);
    let outcome = ScriptRuntime::watched(&limits, watch).and_then(|script| {
        let result = session(&script, &lp, &limits, &bundle, (&run_id, &token));
        // Every callback the loop holds goes before the runtime it lives in.
        lp.clear();
        result
    });
    let Err(stop) = outcome else {
        return;
    };
    let Some(sentence) = stop.sentence(&file) else {
        return;
    };
    if let ScriptStop::Failed(detail) = &stop {
        tracing::error!("The strategy engine failed for {}: {}", run_id, detail);
    } else {
        tracing::warn!("{}", sentence);
    }
    let call = PageCall {
        method: "POST".into(),
        path: format!("{}ended", channel.prefix()),
        token,
        body: Some(serde_json::json!({ "message": sentence }).to_string()),
    };
    *ending.lock() = Some(channel.send(call, |_| {}));
}

/// Load the bundle, start the session, drive it to its end.
fn session(
    script: &ScriptRuntime,
    lp: &EventLoop,
    limits: &RunLimits,
    bundle: &str,
    (run_id, token): (&str, &str),
) -> Result<(), ScriptStop> {
    script
        .evaluate(bundle, limits.replay_budget)
        .map_err(while_replaying)?;
    let done = script
        .turn(limits.replay_budget, |ctx| {
            let host = lp.install(ctx)?;
            let runner: Object = ctx.globals().get("openalgoRunner")?;
            let start: Function = runner.get("startRun")?;
            let promise: Promise = start.call((run_id, token, host))?;
            Ok(Persistent::save(ctx, promise))
        })
        .map_err(while_replaying)?;
    drive(script, lp, limits, &done)
}

/// Deliver events and timers until the session's promise settles.
fn drive(
    script: &ScriptRuntime,
    lp: &EventLoop,
    limits: &RunLimits,
    done: &Persistent<Promise<'static>>,
) -> Result<(), ScriptStop> {
    loop {
        if script.watch().stopped() {
            return Err(ScriptStop::Stopped);
        }
        if settled(script, done) {
            return Ok(());
        }
        let replaying = !lp.is_live();
        let budget = if replaying {
            limits.replay_budget
        } else {
            limits.bar_budget
        };
        let step = match lp.next(IDLE) {
            Next::Event(Event::Answer { id, answer }) => {
                script.turn(budget, |ctx| lp.deliver(ctx, id, answer))
            }
            Next::Event(Event::Wake) | Next::Idle => Ok(()),
            Next::TimerDue => script.turn(budget, |ctx| lp.fire_due(ctx)),
        };
        match step {
            Ok(()) => {}
            // An error the script did not catch in a callback: a browser
            // logs it and the page carries on, and so does the run.
            Err(ScriptStop::Failed(detail)) => {
                tracing::warn!("A strategy's callback failed: {}", detail);
            }
            Err(ScriptStop::OverBudget { budget, .. }) => {
                return Err(ScriptStop::OverBudget { budget, replaying });
            }
            Err(other) => return Err(other),
        }
    }
}

/// A stop while the run loads is a stop of its replay.
fn while_replaying(stop: ScriptStop) -> ScriptStop {
    match stop {
        ScriptStop::OverBudget { budget, .. } => ScriptStop::OverBudget {
            budget,
            replaying: true,
        },
        other => other,
    }
}

fn settled(script: &ScriptRuntime, done: &Persistent<Promise<'static>>) -> bool {
    script.with(|ctx| {
        done.clone()
            .restore(ctx)
            .map(|p| !matches!(p.state(), PromiseState::Pending))
            .unwrap_or(true)
    })
}
