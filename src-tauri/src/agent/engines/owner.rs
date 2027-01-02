//! What the app holds of the engines.

use super::programs::env::Surroundings;
use super::programs::folder::Root;
use super::programs::Programs;
use crate::state::AppState;
use std::sync::{Arc, OnceLock};

/// The engines, owned by the Agent's module.
#[derive(Default)]
pub struct Engines {
    programs: OnceLock<Arc<Programs>>,
}

impl Engines {
    /// The programs started for the engines.
    pub fn programs(&self, app: &AppState) -> Arc<Programs> {
        let programs = self.programs.get_or_init(|| {
            let root = Root::of(&app.data_dir, &Surroundings::of_this_app(), super::ALL);
            // Without its own path the app cannot start its guard, and says
            // so when it is asked to.
            let own = std::env::current_exe().unwrap_or_default();
            Arc::new(Programs::new(own, root))
        });
        programs.clone()
    }

    /// End every engine's program now.
    pub fn stop_all(&self) {
        if let Some(programs) = self.programs.get() {
            programs.end_all();
        }
    }

    /// Wait until none runs.
    pub async fn none_runs(&self) {
        if let Some(programs) = self.programs.get() {
            programs.none_runs().await;
        }
    }
}

/// At the start of the app: end what a crash left running.
pub async fn start(app: &AppState) {
    app.agent.engines().programs(app).tidy().await;
}
