//! Running a script over its chart's bars, on the app's own engine.

use super::run::{Failed, Ran};
use super::Script;
use crate::state::AppState;

const NOT_HERE: &str = "This build of OpenAlgo cannot run the code of automations.";

/// Run `script` over the last bars of its chart.
pub(super) async fn run(app: &AppState, _script: &Script) -> Ran {
    let why = match app.signed_in_user() {
        None => Failed::Later(NOT_HERE.into()),
        Some(_) => Failed::Why(NOT_HERE.into()),
    };
    Ran {
        found: Err(why),
        took_ms: 0,
    }
}
