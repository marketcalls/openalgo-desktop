//! A password check within 10 minutes before a device approval (web
//! `utils/device_auth/freshness.py`).
//!
//! A copied session cookie must not be enough to sign a device in: Approve
//! needs a password check in the last [`FRESH_SECONDS`]. A completed
//! sign-in stamps the browser session (`WebSession::password_verified_at`,
//! not the password step of a two-factor sign-in), and so does the
//! approval page's "Confirm your password" ([`confirm_password`]), which
//! asks exactly what the sign-in asks.
//!
//! Five wrong confirmations in 15 minutes lock approvals for 15 minutes.
//! Desktop keys that lock by the source of the request (this computer, the
//! tunnel, each network address or /64) instead of the web's account, so a
//! device on the network can never lock the trader's own window out
//! (availability guarantee G5), and builds it like the sign-in budget
//! (`LoginBackoff`, design revision M5): an attempt is claimed, under the
//! lock that checks the budget, before the password is checked; an entry
//! still counting is never dropped; nothing clears it but its own success
//! or time. Each confirmation also spends the ordinary sign-in budget, so
//! this route is no faster a password oracle than the sign-in.

use crate::db::sqlite::user;
use crate::device_auth::audit;
use crate::error::Result;
use crate::server::ratelimit::{Claim, SignInSource};
use crate::server::session_checks::{self, SessionCheck};
use crate::server::source::Source;
use crate::session::web::WebSession;
use crate::state::AppState;
use chrono::{DateTime, Utc};
use parking_lot::Mutex;
use serde_json::json;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// How long a password check lets the trader approve devices (the life of
/// a device code).
pub const FRESH_SECONDS: i64 = 600;
/// A stamp this far in the future (a clock set back) still reads as fresh.
const CLOCK_SKEW_SECONDS: i64 = 60;
/// Wrong confirmations within [`FAILURE_WINDOW`] that lock approvals ...
pub const MAX_FAILURES: usize = 5;
pub const FAILURE_WINDOW: Duration = Duration::from_secs(900);
/// ... for this long.
pub const LOCK: Duration = Duration::from_secs(900);
/// Network sources tracked one by one; past this, new ones share
/// [`SignInSource::Overflow`].
const NETWORK_SOURCES: usize = 1024;

/// Whether this session's password was checked within the last 10 minutes.
/// A session never stamped (from before the upgrade) must confirm.
pub fn password_is_fresh(session: &WebSession, now: DateTime<Utc>) -> bool {
    session.password_verified_at.is_some_and(|at| {
        let age = (now - at).num_seconds();
        (-CLOCK_SKEW_SECONDS..=FRESH_SECONDS).contains(&age)
    })
}

#[derive(Debug, Default)]
struct Budget {
    /// Claims in the window (in flight or failed), with their ids.
    claims: Vec<(u64, Instant)>,
    locked_until: Option<Instant>,
}

impl Budget {
    fn locked(&self, now: Instant) -> bool {
        self.locked_until.is_some_and(|u| now < u)
    }

    fn forget_old(&mut self, now: Instant) {
        self.claims
            .retain(|(_, at)| now.saturating_duration_since(*at) < FAILURE_WINDOW);
    }

    fn idle(&self, now: Instant) -> bool {
        !self.locked(now)
            && self
                .claims
                .iter()
                .all(|(_, at)| now.saturating_duration_since(*at) >= FAILURE_WINDOW)
    }
}

/// One confirmation claimed against its source's approval budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ApprovalClaim {
    key: SignInSource,
    id: u64,
}

/// The approval lock per source.
#[derive(Default)]
pub struct ApprovalLocks {
    map: Mutex<(u64, HashMap<SignInSource, Budget>)>,
}

impl ApprovalLocks {
    fn slot(
        map: &mut HashMap<SignInSource, Budget>,
        source: SignInSource,
        now: Instant,
    ) -> SignInSource {
        if !matches!(source, SignInSource::Network(_)) || map.contains_key(&source) {
            return source;
        }
        let networks = |m: &HashMap<SignInSource, Budget>| {
            m.keys()
                .filter(|k| matches!(k, SignInSource::Network(_)))
                .count()
        };
        if networks(map) < NETWORK_SOURCES {
            return source;
        }
        // Drop only budgets that are neither locked nor counting.
        map.retain(|k, b| !matches!(k, SignInSource::Network(_)) || !b.idle(now));
        if networks(map) < NETWORK_SOURCES {
            source
        } else {
            SignInSource::Overflow
        }
    }

    /// Whether approvals from `source` are locked now.
    pub fn is_locked(&self, source: SignInSource, now: Instant) -> bool {
        let g = self.map.lock();
        g.1.get(&source).is_some_and(|b| b.locked(now))
    }

    /// Claim a confirmation before the password is checked: `None` while
    /// that source is locked, or while five claims are already counted in
    /// the window (so parallel wrong confirmations cannot all be checked).
    pub fn claim(&self, source: SignInSource, now: Instant) -> Option<ApprovalClaim> {
        let mut g = self.map.lock();
        let (next, map) = &mut *g;
        let key = Self::slot(map, source, now);
        let b = map.entry(key).or_default();
        b.forget_old(now);
        if b.locked(now) || b.claims.len() >= MAX_FAILURES {
            return None;
        }
        *next += 1;
        b.claims.push((*next, now));
        Some(ApprovalClaim { key, id: *next })
    }

    /// The claimed confirmation was wrong (it stays counted): the failures
    /// in the window, and whether approvals from the source are locked now.
    pub fn failed(&self, claim: &ApprovalClaim, now: Instant) -> (usize, bool) {
        let mut g = self.map.lock();
        let Some(b) = g.1.get_mut(&claim.key) else {
            return (0, false);
        };
        b.forget_old(now);
        let count = b.claims.len();
        if b.locked(now) {
            return (count, true);
        }
        if count >= MAX_FAILURES {
            b.locked_until = Some(now + LOCK);
            b.claims.clear();
            return (count, true);
        }
        (count, false)
    }

    /// The claimed confirmation was right: the count starts again. False
    /// when a lock landed meanwhile, which then stands.
    pub fn succeeded(&self, claim: &ApprovalClaim, now: Instant) -> bool {
        let mut g = self.map.lock();
        if g.1.get(&claim.key).is_some_and(|b| b.locked(now)) {
            return false;
        }
        g.1.remove(&claim.key);
        true
    }

    /// Nothing was checked: give the claim back.
    pub fn released(&self, claim: &ApprovalClaim) {
        let mut g = self.map.lock();
        if let Some(b) = g.1.get_mut(&claim.key) {
            b.claims.retain(|(id, _)| *id != claim.id);
        }
    }

    /// Sources held (bounded by the network cap plus the fixed sources).
    pub fn len(&self) -> usize {
        self.map.lock().1.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// What the approval page's "Confirm your password" sent.
pub struct Confirm<'a> {
    pub session_id: &'a str,
    pub username: &'a str,
    pub source: Source,
    /// The address for the audit log (`network::Peer::address`).
    pub address: &'a str,
    /// As typed; none was sent is a wrong password.
    pub password: Option<&'a str>,
    pub totp_code: Option<&'a str>,
}

/// Why a confirmation did not stamp the session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConfirmRefusal {
    /// Approvals from this source are locked; nothing was checked.
    Locked,
    /// The authenticator code is needed; nothing was checked or counted.
    TotpRequired,
    /// Wrong; counted. `with_code` when the account asks for the code.
    Wrong { with_code: bool },
    /// The sign-in budget of this source asks to wait (`reason: busy`).
    Busy(Duration),
    /// The session gave too many wrong answers and was ended
    /// (`server::session_checks`): sign in again.
    SignedOut,
}

/// The confirmation's sign-in budgets, claimed before anything is checked.
/// The session is signed in: strangers spending the account's remote
/// budget never hold its owner's confirmation up; this source's own budget
/// does, and the session's own, which no number of addresses adds to
/// (security audit 2026-12-21, M5).
fn claim_budgets(
    ctx: &AppState,
    session_id: &str,
    source: SignInSource,
) -> std::result::Result<(Claim, SessionCheck), ConfirmRefusal> {
    let session_check = session_checks::claim(ctx, session_id).ok_or(ConfirmRefusal::SignedOut)?;
    let standing = crate::server::sign_in_proofs::Standing::signed_in(
        ctx.security.account_generation(),
        session_id,
    );
    match ctx
        .limiter
        .backoff
        .claim_as(source, Some(standing), ctx.limiter.now())
    {
        Ok(attempt) => Ok((attempt, session_check)),
        Err(wait) => {
            ctx.limiter.session_checks.give_back(&session_check);
            Err(ConfirmRefusal::Busy(wait))
        }
    }
}

/// The approval page's "Confirm your password" (web `confirm_password`):
/// the password, plus the authenticator code only when the account asks
/// for it at sign-in. `Ok(())` after stamping the session. Blocking
/// (Argon2): call it on the blocking pool.
pub fn confirm_password(
    ctx: &AppState,
    c: &Confirm<'_>,
) -> Result<std::result::Result<(), ConfirmRefusal>> {
    let source = crate::server::middleware::sign_in_source(c.source);
    let now = Instant::now();
    let Some(claim) = ctx.device_auth.approvals.claim(source, now) else {
        reauth_audit(ctx, c, false, json!({"locked": true, "checked": false}));
        return Ok(Err(ConfirmRefusal::Locked));
    };
    let row = {
        let conn = match ctx.sqlite.conn() {
            Ok(c) => c,
            Err(e) => {
                ctx.device_auth.approvals.released(&claim);
                return Err(e);
            }
        };
        user::find_by_username(&conn, c.username)
    };
    let row = match row {
        Ok(Some(r)) => r,
        Ok(None) => {
            ctx.device_auth.approvals.released(&claim);
            return Ok(Err(ConfirmRefusal::Wrong { with_code: false }));
        }
        Err(e) => {
            ctx.device_auth.approvals.released(&claim);
            return Err(e);
        }
    };
    let needs_code = row.is_totp_required_for("login");
    let code = c.totp_code.map(str::trim).unwrap_or("");
    if needs_code && code.is_empty() {
        ctx.device_auth.approvals.released(&claim);
        return Ok(Err(ConfirmRefusal::TotpRequired));
    }
    let (attempt, session_check) = match claim_budgets(ctx, c.session_id, source) {
        Ok(claimed) => claimed,
        Err(refusal) => {
            ctx.device_auth.approvals.released(&claim);
            return Ok(Err(refusal));
        }
    };
    let checked = check(ctx, c, &row, needs_code, code);
    let right = match checked {
        Ok(right) => right,
        Err(e) => {
            ctx.device_auth.approvals.released(&claim);
            ctx.limiter.backoff.release(&attempt);
            ctx.limiter.session_checks.give_back(&session_check);
            return Err(e);
        }
    };
    if !right {
        let (count, locked) = ctx.device_auth.approvals.failed(&claim, Instant::now());
        reauth_audit(
            ctx,
            c,
            true,
            json!({"failures_in_window": count, "locked": locked}),
        );
        let signed_out = session_checks::end_if_spent(ctx, c.session_id);
        return Ok(Err(if locked {
            ConfirmRefusal::Locked
        } else if signed_out {
            ConfirmRefusal::SignedOut
        } else {
            ConfirmRefusal::Wrong {
                with_code: needs_code,
            }
        }));
    }
    // A password check of a signed-in session proves no new source.
    let _ = ctx.limiter.backoff.succeed(&attempt);
    ctx.limiter.session_checks.give_back(&session_check);
    if !ctx.device_auth.approvals.succeeded(&claim, Instant::now()) {
        return Ok(Err(ConfirmRefusal::Locked));
    }
    let stamped = ctx.now();
    ctx.sessions
        .update(c.session_id, |s| s.password_verified_at = Some(stamped));
    audit::audit(
        ctx,
        "reauth.ok",
        Some(c.address),
        audit::fields([
            ("user", json!(c.username)),
            ("failures_in_window", json!(0)),
        ]),
    );
    Ok(Ok(()))
}

/// The password against the stored hash, and the code when asked.
fn check(
    ctx: &AppState,
    c: &Confirm<'_>,
    row: &user::UserRow,
    needs_code: bool,
    code: &str,
) -> Result<bool> {
    let Some(password) = c.password.filter(|p| !p.is_empty()) else {
        return Ok(false);
    };
    if !ctx.security.verify_password(password, &row.password_hash)? {
        return Ok(false);
    }
    if !needs_code {
        return Ok(true);
    }
    crate::services::auth_service::AuthService::verify_totp_for(ctx, c.username, code)
}

fn reauth_audit(ctx: &AppState, c: &Confirm<'_>, checked: bool, extra: serde_json::Value) {
    let mut fields = audit::fields([("user", json!(c.username))]);
    if let serde_json::Value::Object(m) = extra {
        fields.extend(m);
    }
    if checked {
        audit::warn(ctx, "reauth.failed", Some(c.address), fields);
    } else {
        audit::audit(ctx, "reauth.failed", Some(c.address), fields);
    }
}

#[cfg(test)]
mod tests;
