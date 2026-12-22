//! What every check of the account's password or authenticator code passes
//! before it is made: the sign-in request limits of its address
//! ([`login_limited`]) and a claim on the failure budgets
//! ([`claim_sign_in_as`] for the sign-in page, [`claim_signed_in`] for a
//! check from a signed-in session). The same-origin check comes first
//! (`middleware::sign_in_refused`); the budgets themselves are
//! [`crate::server::ratelimit::LoginBackoff`] and
//! [`crate::server::session_checks`].

use crate::server::envelope::{error, EarlyReply};
use crate::server::middleware::{
    clear_session_cookie, cookie_value, sign_in_source, Source, KNOWN_BROWSER_COOKIE,
};
use crate::server::ratelimit::{Bucket, Claim};
use crate::server::session_checks::{self, SessionCheck};
use crate::server::sign_in_proofs::{ProvenSource, Standing};
use crate::state::AppState;
use axum::{
    http::{header, HeaderMap, StatusCode},
    response::Response,
};
use std::net::IpAddr;

/// Login-type limits (5 per minute and 25 per hour per address). Counted
/// per address only, never per name, state or other value that changes
/// with every attempt; the tunnel's shared identity is one address here.
pub fn login_limited(ctx: &AppState, ip: IpAddr) -> Option<Response> {
    let now = ctx.limiter.now();
    let over = ctx.limiter.check(Bucket::LoginMinute, ip, now).is_err()
        || ctx.limiter.check(Bucket::LoginHour, ip, now).is_err();
    over.then(|| {
        error(
            StatusCode::TOO_MANY_REQUESTS,
            "Too many login attempts. Please wait a minute and try again.",
        )
    })
}

/// A sign-in attempt claimed against its budget. Give it an outcome with
/// [`Self::succeeded`], [`Self::released`] or [`Self::failed`]; dropped
/// without one, it stays counted as a failure.
#[must_use]
pub struct SignInAttempt<'a> {
    ctx: &'a AppState,
    claim: Claim,
    /// A signed-in session's own check ([`claim_signed_in`]), counted
    /// against that session as well.
    session: Option<SessionCheck>,
}

impl SignInAttempt<'_> {
    /// The password and any code were right: the budget starts over. The
    /// source to prove once the session is issued (`finish_sign_in`).
    pub fn succeeded(self) -> ProvenSource {
        self.give_back_session();
        self.ctx.limiter.backoff.succeed(&self.claim)
    }

    /// Nothing was checked, or the password was right and a code is still
    /// due: the attempt is given back.
    pub fn released(self) {
        self.give_back_session();
        self.ctx.limiter.backoff.release(&self.claim);
    }

    /// The password or code was wrong (it is already counted). A signed-in
    /// session that has now spent its own budget is ended.
    pub fn failed(self) {
        if let Some(check) = &self.session {
            session_checks::end_if_spent(self.ctx, check.session_id());
        }
    }

    fn give_back_session(&self) {
        if let Some(check) = &self.session {
            self.ctx.limiter.session_checks.give_back(check);
        }
    }
}

/// Claim a check of the account's password or authenticator code from the
/// signed-in session `session_id` (a password change, two-factor
/// settings) before anything is checked: the refusal while that source's
/// wait runs, otherwise the attempt, already counted as a failure. The
/// session stands as a proven source does ([`Standing::signed_in`]):
/// strangers spending the account's remote budget never hold its owner up
/// (security audit 2026-12-21, M5). What bounds a stolen session instead
/// is its own budget ([`session_checks`]), which no number of addresses
/// adds to: once spent, the session is ended and its holder must sign in
/// again. The source's own budget still holds too. Each count is taken
/// under its lock before checking, so parallel requests cannot all slip
/// through. Call `middleware::sign_in_refused` first.
pub fn claim_signed_in<'a>(
    ctx: &'a AppState,
    source: Source,
    session_id: &str,
) -> Result<SignInAttempt<'a>, EarlyReply> {
    let Some(check) = session_checks::claim(ctx, session_id) else {
        let mut resp = error(StatusCode::UNAUTHORIZED, session_checks::SESSION_SPENT);
        resp.headers_mut()
            .append(header::SET_COOKIE, clear_session_cookie());
        return Err(Box::new(resp));
    };
    let generation = ctx.security.account_generation();
    match claim_with(ctx, source, Some(Standing::signed_in(generation))) {
        Ok(mut attempt) => {
            attempt.session = Some(check);
            Ok(attempt)
        }
        Err(refused) => {
            ctx.limiter.session_checks.give_back(&check);
            Err(refused)
        }
    }
}

/// Claim a sign-in attempt (the password and code steps) from `source`,
/// as [`claim_signed_in`] does, with one budget per source whatever name
/// is typed, so the delays never tell which name is the account's. A
/// browser holding a known-browser cookie of an earlier complete sign-in
/// ([`KNOWN_BROWSER_COOKIE`]) is not held by the account's remote budget.
pub fn claim_sign_in_as<'a>(
    ctx: &'a AppState,
    source: Source,
    headers: &HeaderMap,
) -> Result<SignInAttempt<'a>, EarlyReply> {
    let now = ctx.limiter.now();
    let generation = ctx.security.account_generation();
    let known_browser = cookie_value(headers, KNOWN_BROWSER_COOKIE).is_some_and(|t| {
        ctx.limiter
            .backoff
            .proofs
            .knows_browser(&t, generation, now)
    });
    claim_with(
        ctx,
        source,
        Some(Standing {
            generation,
            known_browser,
        }),
    )
}

fn claim_with(
    ctx: &AppState,
    source: Source,
    standing: Option<Standing>,
) -> Result<SignInAttempt<'_>, EarlyReply> {
    match ctx
        .limiter
        .backoff
        .claim_as(sign_in_source(source), standing, ctx.limiter.now())
    {
        Ok(claim) => Ok(SignInAttempt {
            ctx,
            claim,
            session: None,
        }),
        Err(wait) => Err(error(
            StatusCode::TOO_MANY_REQUESTS,
            format!(
                "Too many failed sign-in attempts. Wait {} seconds and try again.",
                wait.as_millis().div_ceil(1000).max(1)
            ),
        )
        .into()),
    }
}
