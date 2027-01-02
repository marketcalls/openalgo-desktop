//! One app's connection, kept open by one task (the web's
//! `services/agent/chat_app_socket.py`).
//!
//! - **The task owns everything of it**: the socket, and the messages that
//!   arrived and were not read yet. Stopped, it is waited for, so nothing that
//!   came over it is read after it.
//! - **What arrives is read one after another**, apart from the socket, which
//!   goes on answering what the app wants answered at once.
//! - **One that drops is opened again** after a wait that grows, and one the app
//!   refuses for good is not.
//! - A new one takes the place of the one before, which ends first: there are
//!   never two.

use super::line::{Ended, Line};
use super::saved::{Identity, Tokens};
use super::Outside;
use crate::agent::chat_apps::{discord, slack};
use crate::agent::events;
use crate::messaging::channels::ChannelName;
use crate::state::AppState;
use futures_util::future::BoxFuture;
use futures_util::FutureExt;
use parking_lot::Mutex;
use std::collections::VecDeque;
use std::panic::AssertUnwindSafe;
use std::sync::{Arc, Weak};
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::{timeout, Instant};
use tokio_util::sync::CancellationToken;

/// The longest wait before it is opened again.
const LONGEST_WAIT: Duration = Duration::from_secs(120);
/// One that was up this long starts from the first wait.
const STEADY: Duration = Duration::from_secs(60);
/// How long one that was told to stop may take.
const STOP_WITHIN: Duration = Duration::from_secs(10);
/// Messages that wait to be read; one too many is not.
const WAITING: usize = 64;
/// Events remembered, so that none is read twice.
const SEEN: usize = 512;
/// The longest id of an event that is remembered whole.
const ID_CHARS: usize = 64;

const LOST: &str = "The connection dropped. OpenAlgo connects again by itself.";
const STOPPED_UNEXPECTEDLY: &str = "The connection stopped unexpectedly. Disconnect, then connect \
     again; OpenAlgo's log says why.";

/// What a connection was started with.
#[derive(Debug)]
pub(in crate::agent::chat_apps) struct Live {
    pub app: ChannelName,
    pub tokens: Tokens,
    pub whose: Identity,
}

/// How it stands, for the page.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Standing {
    pub running: bool,
    pub connected: bool,
    pub problem: Option<&'static str>,
}

struct Running {
    cancel: CancellationToken,
    task: JoinHandle<()>,
}

impl Running {
    async fn end(mut self) {
        self.cancel.cancel();
        if timeout(STOP_WITHIN, &mut self.task).await.is_err() {
            tracing::warn!("A chat app's connection did not stop in time; it was cut off");
            self.task.abort();
            let _ = (&mut self.task).await;
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

#[derive(Default)]
struct Now {
    /// Counts what was started and stopped, so that an older one that comes
    /// late changes nothing.
    number: u64,
    live: Option<Arc<Live>>,
    connected: bool,
    problem: Option<&'static str>,
    running: Option<Running>,
    /// Those before it, until they were waited for.
    over: Vec<Running>,
}

impl Now {
    /// Begin anew, with `live` or with nothing: what ran until now is over.
    /// The number it has from here on.
    fn anew(&mut self, live: Option<Arc<Live>>) -> u64 {
        let mut over = std::mem::take(&mut self.over);
        over.extend(self.running.take());
        *self = Now {
            number: self.number + 1,
            live,
            over,
            ..Now::default()
        };
        self.number
    }
}

#[derive(Default)]
struct Shared {
    now: Mutex<Now>,
    /// Held by whoever waits for what is over.
    waiting: tokio::sync::Mutex<()>,
    seen: Mutex<VecDeque<String>>,
}

#[derive(Default)]
pub(super) struct Connection(Arc<Shared>);

/// The task holds what is shared as well, so it is told to stop here.
impl Drop for Connection {
    fn drop(&mut self) {
        let mut now = self.0.now.lock();
        now.anew(None);
        now.over.clear();
    }
}

impl Connection {
    /// What the connection that runs was started with; none while it is off.
    pub(super) fn live(&self) -> Option<Arc<Live>> {
        self.0.now.lock().live.clone()
    }

    pub(super) fn standing(&self) -> Standing {
        let now = self.0.now.lock();
        let alive = now.running.as_ref().is_some_and(|r| !r.task.is_finished());
        let broke = now.live.is_some() && now.running.is_some() && !alive;
        Standing {
            running: now.live.is_some() && !broke,
            connected: now.connected && alive,
            problem: match broke {
                true => Some(STOPPED_UNEXPECTEDLY),
                false => now.problem,
            },
        }
    }

    /// Connect with `live`, once the one before is over; false when nobody is
    /// signed in, or something else took its place meanwhile.
    pub(super) async fn start(&self, app: &Arc<AppState>, outside: Outside, live: Live) -> bool {
        let live = Arc::new(live);
        let number = {
            let mut now = self.0.now.lock();
            // SECURITY: a sign-out and a quit lock the keys, or end the app,
            // and then close what runs, here. Started after that, it would
            // answer with nobody signed in.
            if app.shutdown.is_cancelled() || !app.security.is_unlocked() {
                return false;
            }
            now.anew(Some(live.clone()))
        };
        self.wait_for_the_others().await;
        let mut now = self.0.now.lock();
        if now.number != number {
            return false;
        }
        let cancel = app.shutdown.child_token();
        let (work, waiting) = mpsc::channel(WAITING);
        let session = Session {
            app: Arc::downgrade(app),
            http: app.http.clone(),
            outside,
            live,
            work,
            shared: self.0.clone(),
            number,
            cancel: cancel.clone(),
            up_since: Mutex::default(),
        };
        let reading = read_on(Arc::downgrade(app), waiting, cancel.clone());
        let task = tokio::spawn(async move {
            tokio::join!(keep_open(session), reading);
        });
        now.running = Some(Running { cancel, task });
        true
    }

    /// Close it and wait until it is over, and each one before it.
    pub(super) async fn close(&self) {
        self.0.now.lock().anew(None);
        self.wait_for_the_others().await;
    }

    async fn wait_for_the_others(&self) {
        let _one_at_a_time = self.0.waiting.lock().await;
        loop {
            let before = self.0.now.lock().over.pop();
            let Some(before) = before else {
                return;
            };
            before.end().await;
        }
    }
}

type Job = Box<dyn FnOnce(Arc<AppState>) -> BoxFuture<'static, ()> + Send>;

/// Read what arrives, one after another, until the connection is over.
async fn read_on(app: Weak<AppState>, mut waiting: mpsc::Receiver<Job>, over: CancellationToken) {
    let reading = async {
        while let Some(job) = waiting.recv().await {
            let Some(app) = app.upgrade() else { return };
            if AssertUnwindSafe(job(app)).catch_unwind().await.is_err() {
                tracing::error!("A message from a chat app could not be read");
            }
        }
    };
    tokio::select! {
        _ = over.cancelled() => {}
        _ = reading => {}
    }
}

/// What one connection is served with.
pub(in crate::agent::chat_apps) struct Session {
    app: Weak<AppState>,
    pub http: reqwest::Client,
    pub outside: Outside,
    pub live: Arc<Live>,
    work: mpsc::Sender<Job>,
    shared: Arc<Shared>,
    number: u64,
    cancel: CancellationToken,
    up_since: Mutex<Option<Instant>>,
}

impl Session {
    /// The app said that the connection stands.
    pub(in crate::agent::chat_apps) fn connected(&self) {
        *self.up_since.lock() = Some(Instant::now());
        self.stands(|now| {
            now.connected = true;
            now.problem = None;
        });
    }

    /// Whether the event `id` did not come before, on this socket or an
    /// earlier one.
    pub(in crate::agent::chat_apps) fn first_time(&self, id: &str) -> bool {
        let id: String = id.chars().take(ID_CHARS).collect();
        let mut seen = self.shared.seen.lock();
        if seen.contains(&id) {
            return false;
        }
        if seen.len() >= SEEN {
            seen.pop_front();
        }
        seen.push_back(id);
        true
    }

    /// Read a message once those before it are read.
    pub(in crate::agent::chat_apps) fn hand<F, Fut>(&self, job: F)
    where
        F: FnOnce(Arc<AppState>, Arc<Live>) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = ()> + Send + 'static,
    {
        let live = self.live.clone();
        let job: Job = Box::new(move |app| job(app, live).boxed());
        if self.work.try_send(job).is_err() {
            let name = self.live.app.label();
            tracing::warn!("Too many messages from {} wait, so one was not read", name);
        }
    }

    /// Do something the others do not wait for, such as a pressed button, in a
    /// task of the app's: what it has begun does not break off with the
    /// connection.
    pub(in crate::agent::chat_apps) fn apart<F, Fut>(&self, job: F)
    where
        F: FnOnce(Arc<AppState>, Arc<Live>) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = ()> + Send + 'static,
    {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        let places = app.agent.chat_apps().connections().places();
        let Ok(place) = places.try_acquire_owned() else {
            let name = self.live.app.label();
            tracing::warn!(
                "Too many presses from {} at once, so one was not taken",
                name
            );
            return;
        };
        let (me, live) = (app.clone(), self.live.clone());
        app.spawn(async move {
            job(me, live).await;
            drop(place);
        });
    }

    /// Change how the connection stands, unless another took its place, and
    /// tell the page.
    fn stands(&self, change: impl FnOnce(&mut Now)) {
        {
            let mut now = self.shared.now.lock();
            if now.number != self.number {
                return;
            }
            change(&mut now);
        }
        if let Some(app) = self.app.upgrade() {
            events::channels_changed(&app);
        }
    }

    async fn open(&self) -> Result<Line, Ended> {
        match self.live.app {
            ChannelName::Slack => slack::socket::open(self).await,
            _ => discord::gateway::open(self).await,
        }
    }

    async fn follow(&self, line: &mut Line) -> Ended {
        match self.live.app {
            ChannelName::Slack => slack::socket::follow(self, line).await,
            _ => discord::gateway::follow(self, line).await,
        }
    }

    /// Open the connection and serve it to its end; none when it was told to
    /// stop.
    async fn once(&self) -> Option<Ended> {
        *self.up_since.lock() = None;
        let opened = tokio::select! {
            _ = self.cancel.cancelled() => return None,
            opened = self.open() => opened,
        };
        let mut line = match opened {
            Ok(line) => line,
            Err(ended) => return Some(ended),
        };
        let ended = tokio::select! {
            _ = self.cancel.cancelled() => None,
            ended = self.follow(&mut line) => Some(ended),
        };
        line.close().await;
        ended
    }
}

/// Keep the connection open until it is told to stop or the app refuses it.
async fn keep_open(session: Session) {
    let name = session.live.app.label();
    let first = session.outside.first_wait;
    let mut wait = first;
    while let Some(ended) = session.once().await {
        let problem = match ended {
            Ended::Refused(why) => {
                tracing::warn!("{} refused the chat app's connection", name);
                session.stands(|now| {
                    now.live = None;
                    now.connected = false;
                    now.problem = Some(why);
                });
                return;
            }
            Ended::Asked => None,
            Ended::Closed(code) => {
                tracing::warn!("{} closed the chat app's connection ({:?})", name, code);
                Some(LOST)
            }
            Ended::Lost(why) => {
                tracing::warn!("The chat app's connection to {} ended: {}", name, why);
                Some(LOST)
            }
        };
        session.stands(|now| {
            now.connected = false;
            now.problem = problem;
        });
        let up = session
            .up_since
            .lock()
            .is_some_and(|at| at.elapsed() >= STEADY);
        if up {
            wait = first;
        }
        tokio::select! {
            _ = session.cancel.cancelled() => return,
            _ = tokio::time::sleep(wait) => {}
        }
        wait = (wait * 2).min(LONGEST_WAIT);
    }
}
