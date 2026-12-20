//! The budget of a signed-in session's own checks of the account's
//! password or authenticator code: a password change, two-factor settings,
//! a device approval's "Confirm your password".
//!
//! Those checks are not held up by the account's remote sign-in budget
//! ([`crate::server::sign_in_proofs::Standing::signed_in`]), which strangers
//! can keep full, so the owner is never locked out of them (security audit
//! 2026-12-21, M5). What bounds a stolen session cookie instead is this
//! budget, tied to the session itself: no number of addresses adds to it.
//! [`SESSION_CHECK_FAILURES`] wrong answers in [`SESSION_CHECK_WINDOW`] end
//! the session, so whoever holds the cookie must sign in again with the
//! password and the code, under the sign-in budgets.
//!
//! Why 5 an hour: the owner mistypes a current password or a code a few
//! times at most (the sign-in page allows 5 a minute per address); after 5
//! they sign in again, which costs a minute. A thief gets 5 guesses per
//! stolen cookie: against a 6-digit code (with the step before and after,
//! 3 valid codes in 10^6) that is about 1 in 67,000, and against a password
//! nothing worth having.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Wrong password or code answers a session may give in
/// [`SESSION_CHECK_WINDOW`]; the last of them ends the session.
pub const SESSION_CHECK_FAILURES: u32 = 5;

/// The window [`SESSION_CHECK_FAILURES`] counts in, from a session's first
/// counted check.
pub const SESSION_CHECK_WINDOW: Duration = Duration::from_secs(60 * 60);

/// The window of one session's checks.
struct Window {
    started: Instant,
    /// Checks counted in it: a claim counts at once (so parallel requests
    /// cannot all slip through), and one given back stops counting.
    counted: u32,
}

/// Every signed-in session's checks, by session id. In memory, as the
/// sessions are: a restart ends them all.
#[derive(Default)]
pub struct SessionChecks {
    windows: Mutex<HashMap<String, Window>>,
}

/// A check claimed against its session's budget, already counted as a
/// wrong answer until it is given back ([`SessionChecks::give_back`]).
#[derive(Debug, PartialEq, Eq)]
pub struct SessionCheck {
    session_id: String,
}

impl SessionChecks {
    /// Claims a check for `session_id` at `now`: `None` once the session
    /// has spent its budget (end the session then: [`Self::spent`] says it
    /// stays spent). The count and the refusal are one step under one lock.
    pub fn claim(&self, session_id: &str, now: Instant) -> Option<SessionCheck> {
        let mut windows = self.windows.lock().unwrap_or_else(|p| p.into_inner());
        windows.retain(|_, w| now.saturating_duration_since(w.started) < SESSION_CHECK_WINDOW);
        let w = windows.entry(session_id.to_string()).or_insert(Window {
            started: now,
            counted: 0,
        });
        if w.counted >= SESSION_CHECK_FAILURES {
            return None;
        }
        w.counted += 1;
        Some(SessionCheck {
            session_id: session_id.to_string(),
        })
    }

    /// The check was right, or nothing was checked: it stops counting.
    pub fn give_back(&self, check: &SessionCheck) {
        let mut windows = self.windows.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(w) = windows.get_mut(&check.session_id) {
            w.counted = w.counted.saturating_sub(1);
        }
    }

    /// Whether `session_id` has spent its budget: its holder must sign in
    /// again.
    pub fn spent(&self, session_id: &str, now: Instant) -> bool {
        let windows = self.windows.lock().unwrap_or_else(|p| p.into_inner());
        windows.get(session_id).is_some_and(|w| {
            now.saturating_duration_since(w.started) < SESSION_CHECK_WINDOW
                && w.counted >= SESSION_CHECK_FAILURES
        })
    }
}

impl SessionCheck {
    /// The session the check is counted against.
    pub fn session_id(&self) -> &str {
        &self.session_id
    }
}

/// What a session that spent its budget is told: it is signed out.
pub const SESSION_SPENT: &str =
    "Too many wrong passwords or codes were entered in this session, so it \
     was signed out. Sign in again.";

/// Claims a check for the signed-in session `session_id`: `None` when it
/// has spent its budget, in which case it has been ended.
pub(crate) fn claim(ctx: &crate::state::AppState, session_id: &str) -> Option<SessionCheck> {
    let check = ctx
        .limiter
        .session_checks
        .claim(session_id, ctx.limiter.now());
    if check.is_none() {
        end(ctx, session_id);
    }
    check
}

/// After a wrong answer: ends the session once it has spent its budget,
/// so whoever holds its cookie must sign in again. Whether it ended.
pub(crate) fn end_if_spent(ctx: &crate::state::AppState, session_id: &str) -> bool {
    let spent = ctx
        .limiter
        .session_checks
        .spent(session_id, ctx.limiter.now());
    if spent {
        end(ctx, session_id);
    }
    spent
}

fn end(ctx: &crate::state::AppState, session_id: &str) {
    ctx.sessions.remove(session_id);
    tracing::warn!(
        "A signed-in session gave {} wrong passwords or codes within an hour and was signed out",
        SESSION_CHECK_FAILURES
    );
}

#[cfg(test)]
mod tests;
