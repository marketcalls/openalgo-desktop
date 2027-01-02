//! A connector's own page in the chat: what its policy may name
//! ([`policy`]), what is kept and for how long ([`store`]), which links it
//! may have opened ([`link`]), and the answer the trader gave to one call.
//! What a page reaches is tested over HTTP in `server::tests::agent_apps`,
//! and what an answer shows in `agent::mcp::tests::pages`.

mod link;
mod policy;
mod store;

use super::approvals::{Approvals, MAX_OPEN, OPEN_FOR};
use super::policy::Viewer;
use super::store::{origin_of, KeptPage};
use std::time::{Duration, Instant};

const URL: &str = "https://192.0.2.30/mcp";
/// What the app's own window is loaded from.
const WINDOW: &str = "127.0.0.1:5000";

/// The trader, on this computer or elsewhere, with OpenAlgo open at `at`.
fn viewer(here: bool, at: &str) -> Viewer {
    Viewer {
        user: "admin".into(),
        here,
        at: Some(at.into()),
    }
}

fn page(connect: &[&str], resources: &[&str]) -> KeptPage {
    let owned = |hosts: &[&str]| hosts.iter().map(|h| h.to_string()).collect();
    KeptPage {
        server: "draw".into(),
        origin: origin_of(URL),
        uri: "ui://draw/app.html".into(),
        html: "<!DOCTYPE html><p>board".into(),
        connect: owned(connect),
        resources: owned(resources),
        border: true,
    }
}

/// The web's `test_a_lapsed_approval_runs_nothing`, and its cap.
#[test]
fn an_approval_is_taken_once_for_its_call_and_in_time() {
    let approvals = Approvals::default();
    let now = Instant::now();
    let open = || approvals.open("call".into(), now);
    let late = now + OPEN_FOR + Duration::from_secs(1);

    let id = open();
    assert!(approvals.take(&id, "call", now + OPEN_FOR));
    assert!(!approvals.take(&id, "call", now), "a second time");
    assert!(!approvals.take(&open(), "call", late), "too late");
    let id = open();
    assert!(!approvals.take(&id, "another call", now));
    assert!(!approvals.take(&id, "call", now), "it was spent on another");

    let first = open();
    let rest: Vec<String> = (0..MAX_OPEN).map(|_| open()).collect();
    assert!(!approvals.take(&first, "call", now), "the oldest went");
    assert!(approvals.take(&rest[0], "call", now));
    approvals.clear();
    assert!(!approvals.take(&rest[1], "call", now));
}
