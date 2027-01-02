//! One run on its own thread: a runtime of its own, the runner bundle, the
//! run's session, and its end.
//!
//! The thread creates one QuickJS runtime with the run's limits, evaluates
//! the bundle and calls `openalgoRunner.startRun(run, token, host)`, then
//! drives the run's events until the session ends, the run is closed, or
//! the host stops it for memory or time. A run that was not closed ends as a
//! page that stopped ends: its channel's `/ended` with the trader's
//! sentence. That includes a session that settled by itself: nothing runs
//! its bars or its exits any more, so it must not go on being shown as
//! running. The runner answers a run it has ended already with a refusal, so
//! this word is never a second end.

use super::event_loop::{Event, EventLoop, Next};
use super::limits::{RunLimits, ScriptStop};
use super::requests::{PageCall, PageChannel};
use super::role::Role;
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
    pub role: &'static Role,
    /// The strategy's file, for what the trader is told.
    pub file: String,
    pub bundle: Arc<str>,
    pub limits: RunLimits,
    pub channel: PageChannel,
    pub watch: Arc<Watch>,
    pub sender: SyncSender<Event>,
    pub events: Receiver<Event>,
    /// The request that tells the runner a run nobody closed has ended; the
    /// host aborts it if the run is closed first.
    pub ending: Arc<Mutex<Option<JoinHandle<()>>>>,
}

/// The thread's body.
pub(super) fn run(start: RunStart) {
    let RunStart {
        run_id,
        token,
        role,
        file,
        bundle,
        limits,
        channel,
        watch,
        sender,
        events,
        ending,
    } = start;
    if role.gives_way {
        super::role::give_way();
    }
    let lp = EventLoop::new(channel.clone(), sender, events);
    let stop = match ScriptRuntime::watched(&limits, watch) {
        Ok(script) => {
            let stop = session(
                &script,
                &lp,
                &limits,
                &bundle,
                (role.entry, &run_id, &token),
            );
            // Every callback the loop holds goes before the runtime it
            // lives in.
            lp.clear();
            stop
        }
        Err(refused) => refused,
    };
    let Some((path, body)) = (role.last_word)(&stop, &file) else {
        return;
    };
    match &stop {
        ScriptStop::Failed(detail) => {
            tracing::error!("The strategy engine failed for {}: {}", run_id, detail);
        }
        // Usually a run that was closed a moment ago: the runner logs the
        // end if it was still running.
        ScriptStop::Ended => {}
        _ => tracing::warn!("{} was stopped by its limits: {:?}", run_id, stop),
    }
    let call = PageCall {
        method: "POST".into(),
        path: format!("{}{}", channel.prefix(), path),
        token,
        body: Some(body.to_string()),
    };
    *ending.lock() = Some(channel.send(call, |_| {}));
}

/// Load the bundle, start the session, drive it to its end; answers why it
/// ended.
fn session(
    script: &ScriptRuntime,
    lp: &EventLoop,
    limits: &RunLimits,
    bundle: &str,
    (entry, run_id, token): (&str, &str, &str),
) -> ScriptStop {
    let started = script
        .evaluate(bundle, limits.replay_budget)
        .and_then(|()| {
            script.turn(limits.replay_budget, |ctx| {
                let host = lp.install(ctx, script.watch(), limits.bar_budget)?;
                let runner: Object = ctx.globals().get("openalgoRunner")?;
                let start: Function = runner.get(entry)?;
                let promise: Promise = start.call((run_id, token, host))?;
                Ok(Persistent::save(ctx, promise))
            })
        });
    match started {
        Ok(done) => drive(script, lp, limits, &done),
        Err(stop) => while_replaying(stop),
    }
}

/// Deliver events and timers until the run is closed or stopped, or its
/// session's promise settles; answers which.
fn drive(
    script: &ScriptRuntime,
    lp: &EventLoop,
    limits: &RunLimits,
    done: &Persistent<Promise<'static>>,
) -> ScriptStop {
    loop {
        if script.watch().stopped() {
            return ScriptStop::Stopped;
        }
        if settled(script, done) {
            return ScriptStop::Ended;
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
                return ScriptStop::OverBudget { budget, replaying };
            }
            Err(other) => return other,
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
