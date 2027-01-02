//! What is known of the engines on this computer: where each program is, its
//! version, and whether it is signed in. Looking starts the trader's shell and
//! each program, so what was found is kept until the page asks again, the
//! trader gives another path, or a question finds the program changed.

use super::approved;
use super::managed;
use super::programs::env::Surroundings;
use super::programs::find::{search_path, Around, Found, SearchPath};
use super::programs::Programs;
use super::sign_in::SignIn;
use super::spec::Spec;
use chrono::{DateTime, Utc};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

/// A program that does not say whether it is signed in by then has not said.
const SIGN_IN_SECONDS: u64 = 8;

/// What a look at one engine gave.
#[derive(Debug, Clone)]
pub struct Look {
    pub found: Found,
    pub sign_in: SignIn,
    /// What a passed test would hold for, of a program that is signed in.
    pub fingerprint: Option<String>,
    /// Why an administrator's rules keep it from being offered.
    pub managed: Option<String>,
    /// The folders it was looked for in, and is started with.
    pub path: SearchPath,
    pub at: DateTime<Utc>,
}

/// At most one look per engine there is, so it cannot grow.
#[derive(Default)]
struct Looks {
    of: HashMap<&'static str, Look>,
    /// How often they were forgotten: a look that began before that saw what
    /// is no longer so, and is not kept.
    forgotten: u64,
}

#[derive(Default)]
pub struct Known {
    looks: parking_lot::Mutex<Looks>,
    /// Held while a look is under way: two pages look once.
    looking: tokio::sync::Mutex<()>,
}

/// The paths the trader gave, by engine.
pub type ByHand = HashMap<&'static str, PathBuf>;

impl Known {
    pub fn of(&self, kind: &str) -> Option<Look> {
        self.looks.lock().of.get(kind).cloned()
    }

    /// Whether a look is under way.
    pub fn is_looking(&self) -> bool {
        self.looking.try_lock().is_err()
    }

    /// What [`Known::look`] is told of the time before what it is given was
    /// read.
    pub fn forgotten(&self) -> u64 {
        self.looks.lock().forgotten
    }

    /// Look for every one of `specs` again, unless somebody did while this
    /// waited. False where all was forgotten since `begun`, and nothing of
    /// this look is kept.
    pub async fn look(
        &self,
        begun: u64,
        programs: &Arc<Programs>,
        here: &Surroundings,
        specs: &[&'static Spec],
        by_hand: &ByHand,
        now: DateTime<Utc>,
    ) -> bool {
        let before = self.newest();
        let _only = self.looking.lock().await;
        if self.newest() != before {
            return self.forgotten() == begun;
        }
        let errand = programs.errand();
        let path = search_path(&errand, specs, here).await;
        let around = Around {
            errand: &errand,
            here,
            path: &path,
        };
        let mut found_now = HashMap::new();
        for spec in specs {
            let spec: &'static Spec = spec;
            let managed = tokio::task::spawn_blocking(move || managed::refusal(spec));
            let managed = managed
                .await
                .unwrap_or_else(|_| Some(managed::sentence(spec.title)));
            let found = match &managed {
                // Not even asked for its version: its rules can hold what
                // runs at every start.
                Some(_) => Found::Missing,
                None => {
                    around
                        .find(spec, by_hand.get(spec.kind).map(|p| p.as_path()))
                        .await
                }
            };
            let sign_in = match &found {
                Found::Ready(program) => sign_in(&around, spec, &program.starts).await,
                _ => SignIn::Unknown,
            };
            let fingerprint = match (&found, &sign_in) {
                (Found::Ready(program), SignIn::In(_)) => {
                    approved::of(spec, program, &sign_in).await.ok()
                }
                _ => None,
            };
            let look = Look {
                found,
                sign_in,
                fingerprint,
                managed,
                path: path.clone(),
                at: now,
            };
            found_now.insert(spec.kind, look);
        }
        let mut looks = self.looks.lock();
        let stands = looks.forgotten == begun;
        if stands {
            looks.of = found_now;
        }
        stands
    }

    fn newest(&self) -> Option<DateTime<Utc>> {
        self.looks.lock().of.values().map(|look| look.at).max()
    }

    /// Keep what the program of `look` is, and said of its sign-in, just now.
    pub fn seen(&self, kind: &str, look: &Look, sign_in: &SignIn, fingerprint: Option<&str>) {
        let mut looks = self.looks.lock();
        let kept = looks.of.get_mut(kind).filter(|kept| kept.at == look.at);
        if let Some(kept) = kept {
            kept.sign_in = sign_in.clone();
            kept.fingerprint = fingerprint.map(str::to_string);
        }
    }

    pub fn forget(&self) {
        let mut looks = self.looks.lock();
        looks.of.clear();
        looks.forgotten += 1;
    }
}

/// Ask the program whether it is signed in.
pub async fn sign_in(around: &Around<'_>, spec: &Spec, starts: &[std::ffi::OsString]) -> SignIn {
    match around
        .ask(spec, starts, spec.asks.args, SIGN_IN_SECONDS)
        .await
    {
        Ok(answered) => (spec.asks.read)(&answered.text),
        Err(_) => SignIn::Unknown,
    }
}

#[cfg(test)]
mod tests;
