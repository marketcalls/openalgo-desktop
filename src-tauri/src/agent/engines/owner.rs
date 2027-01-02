//! What the app holds of the engines.

use super::known::{ByHand, Known, Look};
use super::programs::env::Surroundings;
use super::programs::folder::Root;
use super::programs::Programs;
use super::spec::Spec;
use super::store;
use crate::state::AppState;
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tokio::time::{sleep_until, Instant};
use tokio_util::task::AbortOnDropHandle;

/// What the engines are started in: this app's own, or a test's.
pub(super) struct Setting {
    pub programs: Arc<Programs>,
    pub here: Surroundings,
    pub specs: &'static [&'static Spec],
}

impl Setting {
    fn of(app: &AppState) -> Self {
        let here = Surroundings::of_this_app();
        let root = Root::of(&app.data_dir, &here, super::ALL);
        // Without its own path the app cannot start its guard, and says so
        // when it is asked to.
        let own = std::env::current_exe().unwrap_or_default();
        Self {
            programs: Arc::new(Programs::new(own, root)),
            here,
            // A test that brings no engine of its own never looks for the
            // ones of the computer it runs on.
            specs: if cfg!(test) { &[] } else { super::ALL },
        }
    }
}

/// Between the end of one look and the next somebody presses for, whoever
/// that is: each starts the trader's shell and every engine's program.
const PAUSE: Duration = Duration::from_secs(5);
/// How often one look is begun again when what it was for changes meanwhile.
const LOOKS: u32 = 3;

fn given_by_hand(
    conn: &rusqlite::Connection,
    specs: &[&'static Spec],
) -> crate::error::Result<ByHand> {
    let mut given = ByHand::new();
    for spec in specs {
        let path = store::read(conn, spec.kind)?.by_hand.map(PathBuf::from);
        given.extend(path.map(|path| (spec.kind, path)));
    }
    Ok(given)
}

/// The engines that broke the rules since the app started.
#[derive(Default)]
pub(super) struct Trips {
    /// Until that is saved: one whose write failed answers no chat all the
    /// same.
    unsaved: HashMap<&'static str, String>,
    /// How often, so that a safety test can tell whether it happened while it
    /// ran. Held while a passed one is saved.
    times: HashMap<&'static str, u64>,
}

impl Trips {
    pub fn note(&mut self, kind: &'static str, reason: String) {
        self.unsaved.insert(kind, reason);
        *self.times.entry(kind).or_default() += 1;
    }

    pub fn unsaved(&self, kind: &str) -> Option<String> {
        self.unsaved.get(kind).cloned()
    }

    pub fn saved(&mut self, kind: &str) {
        self.unsaved.remove(kind);
    }

    pub fn times(&self, kind: &str) -> u64 {
        self.times.get(kind).copied().unwrap_or_default()
    }
}

/// The engines, owned by the Agent's module. Each of its maps has at most one
/// entry for each engine there is.
#[derive(Default)]
pub struct Engines {
    setting: OnceLock<Setting>,
    pub(super) known: Known,
    pub(super) trips: parking_lot::Mutex<Trips>,
    /// Engines whose safety test runs now.
    pub(super) testing: Arc<parking_lot::Mutex<HashSet<&'static str>>>,
    /// The page's look and its safety tests, one of each engine.
    looking: parking_lot::Mutex<Option<AbortOnDropHandle<()>>>,
    /// When the page's last look ended.
    looked: Arc<parking_lot::Mutex<Option<Instant>>>,
    tests: parking_lot::Mutex<HashMap<&'static str, AbortOnDropHandle<()>>>,
}

fn runs(task: Option<&AbortOnDropHandle<()>>) -> bool {
    task.is_some_and(|task| !task.is_finished())
}

impl Engines {
    pub(super) fn setting(&self, app: &AppState) -> &Setting {
        self.setting.get_or_init(|| Setting::of(app))
    }

    /// Start them in a test's own folders, before anything asks for them.
    #[cfg(test)]
    pub(super) fn set(&self, setting: Setting) {
        assert!(self.setting.set(setting).is_ok(), "they are in use");
    }

    /// The programs started for the engines.
    pub fn programs(&self, app: &AppState) -> Arc<Programs> {
        self.setting(app).programs.clone()
    }

    pub(super) fn spec(&self, app: &AppState, kind: &str) -> Option<&'static Spec> {
        let specs = self.setting(app).specs.iter();
        specs.copied().find(|spec| spec.kind == kind)
    }

    /// Look for every engine again.
    pub(super) async fn look(&self, app: &Arc<AppState>) -> crate::error::Result<()> {
        let setting = self.setting(app);
        let specs = setting.specs;
        let (programs, here) = (&setting.programs, &setting.here);
        for _ in 0..LOOKS {
            let begun = self.known.forgotten();
            let by_hand = app.blocking(move |c| given_by_hand(&*c.sqlite.conn()?, specs));
            let (by_hand, now) = (by_hand.await?, app.now());
            let looked = self.known.look(begun, programs, here, specs, &by_hand, now);
            if looked.await {
                break;
            }
        }
        Ok(())
    }

    /// What is known of one engine; looked for when nothing is.
    pub(super) async fn known_or_look(
        &self,
        app: &Arc<AppState>,
        spec: &Spec,
    ) -> crate::error::Result<Option<Look>> {
        if self.known.of(spec.kind).is_none() {
            self.look(app).await?;
        }
        Ok(self.known.of(spec.kind))
    }

    /// Look for the page, unless a look for it is under way: then it gets
    /// what that one finds. Not `at_once`, it waits until [`PAUSE`] has passed
    /// since the last one.
    pub(super) fn begin_look(
        &self,
        at_once: bool,
        look: impl Future<Output = ()> + Send + 'static,
    ) {
        let mut looking = self.looking.lock();
        if runs(looking.as_ref()) {
            return;
        }
        let looked = self.looked.clone();
        let last = *looked.lock();
        *looking = Some(AbortOnDropHandle::new(tokio::spawn(async move {
            if let Some(last) = last.filter(|_| !at_once) {
                sleep_until(last + PAUSE).await;
            }
            look.await;
            *looked.lock() = Some(Instant::now());
        })));
    }

    pub(super) fn is_looking(&self) -> bool {
        runs(self.looking.lock().as_ref()) || self.known.is_looking()
    }

    /// Test an engine for the page; false while it is being tested.
    pub(super) fn begin_test(
        &self,
        kind: &'static str,
        test: impl Future<Output = ()> + Send + 'static,
    ) -> bool {
        let mut tests = self.tests.lock();
        let free = !runs(tests.get(kind));
        if free {
            tests.insert(kind, AbortOnDropHandle::new(tokio::spawn(test)));
        }
        free
    }

    /// End every engine's program now, and what the page began.
    pub fn stop_all(&self) {
        *self.looking.lock() = None;
        self.tests.lock().clear();
        if let Some(setting) = self.setting.get() {
            setting.programs.end_all();
        }
    }

    /// Wait until none runs.
    pub async fn none_runs(&self) {
        if let Some(setting) = self.setting.get() {
            setting.programs.none_runs().await;
        }
    }
}

/// At the start of the app: end what a crash left running.
pub async fn start(app: &AppState) {
    app.agent.engines().programs(app).tidy().await;
}

#[cfg(test)]
mod tests;
