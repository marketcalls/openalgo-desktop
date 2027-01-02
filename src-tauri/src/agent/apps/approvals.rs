//! The trader's answer to one call a page makes of a tool that asks first
//! (the web's `mcp_app_approvals.py`).
//!
//! SECURITY: an approval is opened for one call, named whole, and taken when
//! it is answered whether or not it fits. So it never runs a second call, nor
//! one it was not opened for. It lapses after [`OPEN_FOR`], goes when the
//! trader signs out, and is kept in memory alone. Its id goes to the chat and
//! never to the page, which could not send it either: the page reaches no
//! route of OpenAlgo's.

use parking_lot::Mutex;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// How long the trader has to answer.
pub const OPEN_FOR: Duration = Duration::from_secs(600);
/// The most that are open; the oldest goes first.
pub const MAX_OPEN: usize = 256;

struct Open {
    id: String,
    /// The call, whole (`lasting::mark`).
    mark: String,
    since: Instant,
}

/// The approvals that are open, oldest first.
#[derive(Default)]
pub struct Approvals(Mutex<VecDeque<Open>>);

impl Approvals {
    /// Ask for the call of `mark`; the id its answer names.
    pub fn open(&self, mark: String, now: Instant) -> String {
        let id = crate::agent::chatgpt::oauth::random_text(24);
        let id = id.expose().to_string();
        let mut open = self.0.lock();
        open.retain(|one| !lapsed(one, now));
        while open.len() >= MAX_OPEN {
            open.pop_front();
        }
        open.push_back(Open {
            id: id.clone(),
            mark,
            since: now,
        });
        id
    }

    /// Take the approval `id`; true when it was opened for exactly `mark` and
    /// has not lapsed.
    pub fn take(&self, id: &str, mark: &str, now: Instant) -> bool {
        let mut open = self.0.lock();
        let at = open.iter().position(|one| one.id == id);
        let Some(taken) = at.and_then(|at| open.remove(at)) else {
            return false;
        };
        taken.mark == mark && !lapsed(&taken, now)
    }

    pub fn clear(&self) {
        self.0.lock().clear();
    }
}

fn lapsed(one: &Open, now: Instant) -> bool {
    now.saturating_duration_since(one.since) > OPEN_FOR
}
