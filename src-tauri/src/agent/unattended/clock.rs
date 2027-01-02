//! The Agent's clock: what has come due starts here (the web's
//! `services/agent/clock.py`).
//!
//! One task of the app's looks every [`LOOK_EVERY`], and sooner when the
//! [`Clock::ring`] bell says so: a slot was given back, something is due
//! before the next look, the computer woke. The times are the app's own
//! clock ([`AppState::now`]), and every look reads what is due *by now*, so a
//! sleep or a slow look makes nothing late twice and nothing lost: each
//! source says what its own rule is for what was missed.
//!
//! While nobody is signed in it looks for nothing.

use super::line::{Line, Work, DUE_AT_ONCE};
use super::{ties, Source, SOURCES};
use crate::state::AppState;
use parking_lot::RwLock;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{oneshot, Notify};

/// The longest between two looks.
pub const LOOK_EVERY: Duration = Duration::from_secs(15);

/// The shortest between two looks, however often it is rung for.
const REST: Duration = Duration::from_millis(250);

/// The clock's state, owned by the Agent module.
pub struct Clock {
    bell: Arc<Notify>,
    line: Line,
    sources: RwLock<&'static [&'static dyn Source]>,
    /// One look at a time.
    looking: tokio::sync::Mutex<()>,
    /// What the last quit left is tidied up (for a test that counts on it).
    #[cfg(test)]
    pub tidied: Notify,
}

impl Default for Clock {
    fn default() -> Self {
        let bell = Arc::new(Notify::new());
        Self {
            line: Line::new(bell.clone()),
            bell,
            sources: RwLock::new(SOURCES),
            looking: tokio::sync::Mutex::default(),
            #[cfg(test)]
            tidied: Notify::new(),
        }
    }
}

impl Clock {
    /// Look again now. A ring while it looks is not lost.
    pub fn ring(&self) {
        self.bell.notify_one();
    }

    pub fn line(&self) -> &Line {
        &self.line
    }

    pub(super) fn sources(&self) -> &'static [&'static dyn Source] {
        *self.sources.read()
    }

    /// Look at other work (a test's).
    #[cfg(test)]
    pub fn set_sources(&self, sources: &'static [&'static dyn Source]) {
        *self.sources.write() = sources;
    }

    /// The computer slept: nothing waited its ten minutes behind others
    /// while nothing ran.
    pub fn woke(&self) {
        self.line.forget();
        self.ring();
    }
}

/// Start the clock, once, at startup. Its first look waits for `tidied`: what
/// the last quit left open is closed before anything new starts. The task is
/// the app's and ends with it.
pub fn start(app: &Arc<AppState>, tidied: oneshot::Receiver<()>) {
    let me = Arc::downgrade(app);
    let (bell, quit) = (app.agent.unattended().bell.clone(), app.shutdown.clone());
    app.spawn(async move {
        // Also when it could not be done: each part has logged that.
        let _ = tidied.await;
        #[cfg(test)]
        if let Some(app) = me.upgrade() {
            app.agent.unattended().tidied.notify_one();
        }
        while !quit.is_cancelled() {
            let Some(app) = me.upgrade() else { return };
            look(&app).await;
            let line = app.agent.unattended().line();
            let wait = line.next_look(app.now(), LOOK_EVERY);
            drop(app);
            tokio::select! {
                _ = quit.cancelled() => return,
                _ = tokio::time::sleep(REST) => {}
            }
            tokio::select! {
                _ = quit.cancelled() => return,
                _ = bell.notified() => {}
                _ = tokio::time::sleep(wait) => {}
            }
        }
    });
}

/// Look once: end the approvals that hold no longer, then offer the line
/// everything that is due. A source that cannot be read is logged, and the
/// others go on.
pub async fn look(app: &Arc<AppState>) {
    let clock = app.agent.unattended();
    let _one_at_a_time = clock.looking.lock().await;
    ties::settle(app).await;
    let Some((_, user)) = crate::session::of_the_app(app) else {
        clock.line.forget();
        return;
    };
    let now = app.now();
    let (mut due, mut unread): (Vec<Work>, Vec<&'static str>) = Default::default();
    for source in clock.sources() {
        match source.due(app, &user, now).await {
            Ok(work) => due.extend(work.into_iter().take(DUE_AT_ONCE)),
            Err(e) => {
                tracing::warn!("What is due of {} could not be read: {}", source.name(), e);
                unread.push(source.name());
            }
        }
    }
    clock.line.offer(app, due, &unread, now).await;
}
