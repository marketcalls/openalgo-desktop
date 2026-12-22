//! A run's event loop: the timers and the requests its script is waiting
//! on, on the run's own thread.
//!
//! The run's script sees `setTimeout`, `clearTimeout` and the host object
//! `embedded.ts` names (`request`, `live`, `bar`). A request is answered by a task
//! on the app's runtime, which sends the answer back over the run's channel;
//! the run's thread waits on that channel until the next timer is due, and
//! calls back into the script one event at a time.

use super::requests::{PageAnswer, PageCall, PageChannel};
use super::script::Watch;
use rquickjs::function::Opt;
use rquickjs::{Ctx, Exception, Function, Object, Persistent, Promise, Value};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::task::JoinHandle;

/// Timers a run may have waiting at once (its driver keeps one or two).
const MAX_TIMERS: usize = 256;
/// Requests a run may have in flight at once (its driver keeps one or two).
pub(super) const MAX_REQUESTS: usize = 16;
/// The run's channel holds every answer it can be owed, and wake-ups.
pub(super) const CHANNEL_SIZE: usize = MAX_REQUESTS * 4;
/// The longest timer: a browser runs a longer one at once.
const MAX_DELAY_MS: f64 = 2_147_483_647.0;

/// What reaches the run's thread from outside.
pub(super) enum Event {
    /// The answer to request `id`.
    Answer { id: u64, answer: PageAnswer },
    /// Look at the run again (it was asked to stop).
    Wake,
}

/// What the run's thread does next.
pub(super) enum Next {
    Event(Event),
    TimerDue,
    Idle,
}

struct Pending {
    resolve: Persistent<Function<'static>>,
    reject: Persistent<Function<'static>>,
    task: JoinHandle<()>,
}

#[derive(Default)]
struct LoopState {
    next_id: u64,
    timers: BTreeMap<(Instant, u64), Persistent<Function<'static>>>,
    timer_at: HashMap<u64, Instant>,
    requests: HashMap<u64, Pending>,
    live: bool,
}

impl LoopState {
    fn take_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }
}

/// One run's loop. Lives on the run's thread only.
pub(super) struct EventLoop {
    state: Rc<RefCell<LoopState>>,
    events: Receiver<Event>,
    sender: SyncSender<Event>,
    channel: PageChannel,
}

impl EventLoop {
    pub(super) fn new(
        channel: PageChannel,
        sender: SyncSender<Event>,
        events: Receiver<Event>,
    ) -> Self {
        Self {
            state: Rc::default(),
            events,
            sender,
            channel,
        }
    }

    /// Whether the run has replayed its history and runs live bars.
    pub(super) fn is_live(&self) -> bool {
        self.state.borrow().live
    }

    /// Install the timers as globals, and answer the host object the
    /// run's entry is handed. `bar_budget` is what each live bar may take,
    /// timed by `watch`.
    pub(super) fn install<'js>(
        &self,
        ctx: &Ctx<'js>,
        watch: Arc<Watch>,
        bar_budget: Duration,
    ) -> rquickjs::Result<Object<'js>> {
        let globals = ctx.globals();
        globals.set("setTimeout", self.set_timeout(ctx)?)?;
        globals.set("clearTimeout", self.clear_timeout(ctx)?)?;
        let host = Object::new(ctx.clone())?;
        host.set("request", self.request(ctx)?)?;
        let state = self.state.clone();
        host.set(
            "live",
            Function::new(ctx.clone(), move || state.borrow_mut().live = true)?,
        )?;
        // Bars that arrived together (an outage, a slow poll) are executed
        // in one call. Each has the budget to itself, or a run catching up
        // would be stopped for a bar that was never slow. The replay keeps
        // its one budget for all of its bars.
        let state = self.state.clone();
        host.set(
            "bar",
            Function::new(ctx.clone(), move || {
                if state.borrow().live {
                    watch.restart(bar_budget);
                }
            })?,
        )?;
        Ok(host)
    }

    fn set_timeout<'js>(&self, ctx: &Ctx<'js>) -> rquickjs::Result<Function<'js>> {
        let state = self.state.clone();
        Function::new(
            ctx.clone(),
            move |ctx: Ctx<'js>, callback: Function<'js>, delay: Opt<f64>| {
                let mut st = state.borrow_mut();
                if st.timers.len() >= MAX_TIMERS {
                    return Err(Exception::throw_range(&ctx, "Too many timers at once"));
                }
                let ms = delay.0.filter(|d| d.is_finite()).unwrap_or(0.0);
                let ms = if ms > MAX_DELAY_MS { 0.0 } else { ms.max(0.0) };
                let id = st.take_id();
                let at = Instant::now() + Duration::from_millis(ms as u64);
                st.timers.insert((at, id), Persistent::save(&ctx, callback));
                st.timer_at.insert(id, at);
                Ok(id as f64)
            },
        )
    }

    fn clear_timeout<'js>(&self, ctx: &Ctx<'js>) -> rquickjs::Result<Function<'js>> {
        let state = self.state.clone();
        Function::new(ctx.clone(), move |id: Opt<Value<'js>>| {
            let Some(id) = id.0.and_then(|v| v.as_number()) else {
                return;
            };
            let id = id as u64;
            let mut st = state.borrow_mut();
            if let Some(at) = st.timer_at.remove(&id) {
                st.timers.remove(&(at, id));
            }
        })
    }

    /// `request(method, path, token, body)`: a promise of `{status, body}`.
    fn request<'js>(&self, ctx: &Ctx<'js>) -> rquickjs::Result<Function<'js>> {
        let state = self.state.clone();
        let sender = self.sender.clone();
        let channel = self.channel.clone();
        Function::new(
            ctx.clone(),
            move |ctx: Ctx<'js>,
                  method: String,
                  path: String,
                  token: String,
                  body: Opt<Option<String>>|
                  -> rquickjs::Result<Promise<'js>> {
                let mut st = state.borrow_mut();
                if st.requests.len() >= MAX_REQUESTS {
                    return Err(Exception::throw_range(&ctx, "Too many requests at once"));
                }
                let (promise, resolve, reject) = ctx.promise()?;
                let id = st.take_id();
                let back = sender.clone();
                let call = PageCall {
                    method,
                    path,
                    token,
                    body: body.0.flatten(),
                };
                // The channel holds more than the run can be owed, so a
                // full channel cannot drop an answer; a closed one means
                // the run's thread has ended and wants nothing.
                let task = channel.send(call, move |answer| {
                    let _ = back.try_send(Event::Answer { id, answer });
                });
                st.requests.insert(
                    id,
                    Pending {
                        resolve: Persistent::save(&ctx, resolve),
                        reject: Persistent::save(&ctx, reject),
                        task,
                    },
                );
                Ok(promise)
            },
        )
    }

    /// The next event, a timer that is due, or nothing within `idle`.
    pub(super) fn next(&self, idle: Duration) -> Next {
        let due = self.state.borrow().timers.keys().next().map(|(at, _)| *at);
        let now = Instant::now();
        let wait = match due {
            Some(at) if at <= now => return Next::TimerDue,
            Some(at) => (at - now).min(idle),
            None => idle,
        };
        match self.events.recv_timeout(wait) {
            Ok(event) => Next::Event(event),
            Err(RecvTimeoutError::Timeout) => {
                if due.is_some_and(|at| at <= Instant::now()) {
                    Next::TimerDue
                } else {
                    Next::Idle
                }
            }
            // The loop holds a sender itself, so this does not happen.
            Err(RecvTimeoutError::Disconnected) => Next::Idle,
        }
    }

    /// Settle request `id`'s promise with its answer.
    pub(super) fn deliver(
        &self,
        ctx: &Ctx<'_>,
        id: u64,
        answer: PageAnswer,
    ) -> rquickjs::Result<()> {
        let Some(pending) = self.state.borrow_mut().requests.remove(&id) else {
            return Ok(());
        };
        let Pending {
            resolve, reject, ..
        } = pending;
        match answer {
            Some((status, body)) => {
                let reply = Object::new(ctx.clone())?;
                reply.set("status", status)?;
                reply.set("body", body)?;
                resolve.restore(ctx)?.call::<_, ()>((reply,))
            }
            None => {
                let error = Exception::from_message(ctx.clone(), "The app did not answer.")?;
                reject.restore(ctx)?.call::<_, ()>((error,))
            }
        }
    }

    /// Call the earliest timer that is due, if one is.
    pub(super) fn fire_due(&self, ctx: &Ctx<'_>) -> rquickjs::Result<()> {
        let callback = {
            let mut st = self.state.borrow_mut();
            let key = match st.timers.keys().next() {
                Some(key) if key.0 <= Instant::now() => *key,
                _ => return Ok(()),
            };
            st.timer_at.remove(&key.1);
            st.timers.remove(&key)
        };
        match callback {
            Some(f) => f.restore(ctx)?.call::<_, ()>(()),
            None => Ok(()),
        }
    }

    /// Abort the requests in flight and let go of every callback, before
    /// the runtime they belong to is freed.
    pub(super) fn clear(&self) {
        let mut st = self.state.borrow_mut();
        for (_, pending) in st.requests.drain() {
            pending.task.abort();
        }
        st.timers.clear();
        st.timer_at.clear();
    }
}
