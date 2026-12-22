//! One QuickJS runtime with its limits: the heap budget, the stack limit
//! and the interrupt handler that ends a call that runs too long or a run
//! that was closed. Live runs (`run.rs`) and the conformance tests build
//! their runtime here, so the cases check the runtime a run gets.

use super::budget::Budgeted;
use super::intl;
use super::limits::{RunLimits, ScriptStop};
use parking_lot::Mutex;
use rquickjs::function::Rest;
use rquickjs::{Context, Ctx, Function, Object, Runtime, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// What the interrupt handler reads; shared with whoever may close the run.
#[derive(Default)]
pub(super) struct Watch {
    stop: AtomicBool,
    memory_exhausted: Arc<AtomicBool>,
    deadline: Mutex<Option<Instant>>,
    overran: AtomicBool,
}

impl Watch {
    /// Ask the run to end: a call into it in progress is interrupted.
    pub(super) fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }

    pub(super) fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    /// Give the call in progress `budget` from now.
    pub(super) fn restart(&self, budget: Duration) {
        if let Some(deadline) = self.deadline.lock().as_mut() {
            *deadline = Instant::now() + budget;
        }
    }

    /// Whether a call into the run is in progress and within its time.
    pub(super) fn working(&self) -> bool {
        self.deadline.lock().is_some_and(|d| Instant::now() < d)
    }

    fn should_interrupt(&self) -> bool {
        if self.stopped() || self.memory_exhausted.load(Ordering::SeqCst) {
            return true;
        }
        let late = self.deadline.lock().is_some_and(|d| Instant::now() >= d);
        if late {
            self.overran.store(true, Ordering::SeqCst);
        }
        late
    }
}

/// One runtime and its one context.
pub struct ScriptRuntime {
    // The context before the runtime: fields drop in this order.
    context: Context,
    runtime: Runtime,
    watch: Arc<Watch>,
    /// The budget of the call in progress, for what a stop says.
    budget: Mutex<Duration>,
}

impl ScriptRuntime {
    /// A runtime with `limits`, the `Intl` the engine needs, and nothing of
    /// the host yet.
    pub fn new(limits: &RunLimits) -> Result<Self, ScriptStop> {
        Self::watched(limits, Arc::new(Watch::default()))
    }

    /// As [`ScriptRuntime::new`], stopped through `watch` by whoever holds it.
    pub(super) fn watched(limits: &RunLimits, watch: Arc<Watch>) -> Result<Self, ScriptStop> {
        let allocator = Budgeted::new(limits.memory_bytes, watch.memory_exhausted.clone());
        let runtime = Runtime::new_with_alloc(allocator).map_err(failed)?;
        runtime.set_max_stack_size(limits.stack_bytes);
        let seen = watch.clone();
        runtime.set_interrupt_handler(Some(Box::new(move || seen.should_interrupt())));
        let context = Context::full(&runtime).map_err(failed)?;
        let made = Self {
            context,
            runtime,
            watch,
            budget: Mutex::new(limits.replay_budget),
        };
        made.turn(limits.replay_budget, intl::install)?;
        Ok(made)
    }

    /// Bytes the runtime holds now, as QuickJS counts them.
    pub fn heap_bytes(&self) -> i64 {
        self.runtime.memory_usage().malloc_size
    }

    pub(super) fn watch(&self) -> Arc<Watch> {
        self.watch.clone()
    }

    /// Evaluate a classic script (a bundle) in the global scope.
    pub fn evaluate(&self, source: &str, budget: Duration) -> Result<(), ScriptStop> {
        self.turn(budget, |ctx| ctx.eval::<(), _>(source))
    }

    /// Call the global function at `path` (`a.b.c`) with text arguments and
    /// answer the text it returns, after the jobs it queued have run.
    pub fn call_text(
        &self,
        path: &str,
        args: &[&str],
        budget: Duration,
    ) -> Result<String, ScriptStop> {
        self.turn(budget, |ctx| {
            let function: Function = lookup(ctx, path)?;
            let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
            function.call::<_, String>((Rest(args),))
        })
    }

    /// Run `f` and every job it queued under one deadline: one call into
    /// the run. Any failure is classified by what the host saw, so a stop
    /// for memory or time is never reported as a script error. A call that
    /// was refused memory has failed even when it caught that itself and
    /// carried on: what it computed after that is not what its script says.
    pub(super) fn turn<R>(
        &self,
        budget: Duration,
        f: impl FnOnce(&Ctx<'_>) -> rquickjs::Result<R>,
    ) -> Result<R, ScriptStop> {
        if self.watch.stopped() {
            return Err(ScriptStop::Stopped);
        }
        *self.budget.lock() = budget;
        self.watch.overran.store(false, Ordering::SeqCst);
        *self.watch.deadline.lock() = Some(Instant::now() + budget);
        let out = self.context.with(|ctx| {
            let value = f(&ctx).map_err(|e| describe(&ctx, e))?;
            ctx.drain_jobs().map_err(|e| {
                e.into_value(&ctx)
                    .map(|v| text_of(&v))
                    .unwrap_or_else(|_| "a queued job failed".to_string())
            })?;
            Ok(value)
        });
        *self.watch.deadline.lock() = None;
        match out {
            Ok(_) if self.watch.memory_exhausted.load(Ordering::SeqCst) => {
                Err(ScriptStop::OutOfMemory)
            }
            out => out.map_err(|detail: String| self.classify(detail)),
        }
    }

    /// Run `f` with the context, outside any deadline (installing host
    /// functions, reading results).
    pub(super) fn with<R>(&self, f: impl FnOnce(&Ctx<'_>) -> R) -> R {
        self.context.with(|ctx| f(&ctx))
    }

    fn classify(&self, detail: String) -> ScriptStop {
        if self.watch.memory_exhausted.load(Ordering::SeqCst) {
            ScriptStop::OutOfMemory
        } else if self.watch.overran.load(Ordering::SeqCst) {
            ScriptStop::OverBudget {
                budget: *self.budget.lock(),
                replaying: false,
            }
        } else if self.watch.stopped() {
            ScriptStop::Stopped
        } else {
            ScriptStop::Failed(detail)
        }
    }
}

fn failed(e: rquickjs::Error) -> ScriptStop {
    ScriptStop::Failed(e.to_string())
}

/// The global value at a dotted path.
fn lookup<'js, T: rquickjs::FromJs<'js>>(ctx: &Ctx<'js>, path: &str) -> rquickjs::Result<T> {
    let mut at: Value<'js> = ctx.globals().into_value();
    for name in path.split('.') {
        let object: Object<'js> = Object::from_value(at)?;
        at = object.get(name)?;
    }
    T::from_js(ctx, at)
}

/// The exception behind an error, as text for the log.
fn describe(ctx: &Ctx<'_>, e: rquickjs::Error) -> String {
    if e.is_exception() {
        text_of(&ctx.catch())
    } else {
        e.to_string()
    }
}

fn text_of(v: &Value<'_>) -> String {
    if let Some(ex) = v.as_exception() {
        let message = ex.message().unwrap_or_default();
        let stack = ex.stack().unwrap_or_default();
        return format!("{} {}", message, stack).trim().to_string();
    }
    v.as_string()
        .and_then(|s| s.to_string().ok())
        .unwrap_or_else(|| format!("{:?}", v.type_of()))
}
