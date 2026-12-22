//! What every check of the account's password or authenticator code passes
//! before it is made: the sign-in request limits ([`login_limited`]) and a
//! claim on the failure budgets ([`claim_sign_in`] for the sign-in page
//! and the setup form, [`claim_signed_in`] for a check from a signed-in
//! session), both for a [`SignInCaller`]: where the request comes from and
//! what it can show that strangers cannot. The same-origin check comes
//! first (`middleware::sign_in_refused`); the budgets themselves are
//! [`crate::server::ratelimit::LoginBackoff`] and
//! [`crate::server::session_checks`].

use crate::server::envelope::{error, EarlyReply};
use crate::server::middleware::{
    clear_session_cookie, cookie_value, sign_in_source, Source, KNOWN_BROWSER_COOKIE,
};
use crate::server::ratelimit::{Admission, Bucket, Claim, SignInSource};
use crate::server::session_checks::{self, SessionCheck};
use crate::server::sign_in_proofs::{saved, ProvenSource, Standing};
use crate::session::web::WebSession;
use crate::state::AppState;
use axum::{
    http::{header, HeaderMap, StatusCode},
    response::Response,
};
use std::sync::Arc;

/// Who asks for a check of the password or a code, or for a broker
/// sign-in: the source of the request and its standing.
#[derive(Clone, Copy, Debug)]
pub struct SignInCaller {
    source: Source,
    standing: Standing,
}

impl SignInCaller {
    /// Someone signing in: a browser is known by the cookie of an earlier
    /// complete sign-in ([`KNOWN_BROWSER_COOKIE`]), if it sends one.
    pub fn signing_in(ctx: &AppState, source: Source, headers: &HeaderMap) -> Self {
        let cookie = cookie_value(headers, KNOWN_BROWSER_COOKIE);
        let standing = ctx.limiter.backoff.proofs.standing(
            cookie.as_deref(),
            ctx.security.account_generation(),
            ctx.limiter.now(),
        );
        Self { source, standing }
    }

    /// The signed-in session `session_id`.
    pub fn signed_in(ctx: &AppState, source: Source, session_id: &str) -> Self {
        Self {
            source,
            standing: Standing::signed_in(ctx.security.account_generation(), session_id),
        }
    }

    /// Whoever holds the browser session `session`: the trader when it is
    /// signed in, anyone otherwise.
    pub fn of_session(ctx: &AppState, source: Source, session: Option<&WebSession>) -> Self {
        match session.filter(|s| s.user.is_some()) {
            Some(s) => Self::signed_in(ctx, source, &s.id),
            None => Self {
                source,
                standing: Standing::stranger(ctx.security.account_generation()),
            },
        }
    }

    /// Whoever opened the current setup link, whose `token` was checked.
    pub fn with_setup_link(ctx: &AppState, source: Source, token: &str) -> Self {
        Self {
            source,
            standing: Standing::with_setup_link(ctx.security.account_generation(), token),
        }
    }

    fn budget(&self) -> SignInSource {
        sign_in_source(self.source)
    }
}

/// Login-type limits (5 per minute and 25 per hour per address). Counted
/// per address only, never per name, state or other value that changes
/// with every attempt.
///
/// A window `caller` shares with strangers (the one new addresses are
/// counted in while the table is full, its network's aggregate, the
/// tunnel's one identity) does not refuse a proven caller: it has a window
/// of its own beside it, under the same limits, which strangers cannot
/// spend. Its own address's window holds it as anyone's (pre-release
/// review 2026-12-22, H1).
pub fn login_limited(ctx: &AppState, caller: &SignInCaller) -> Option<Response> {
    let now = ctx.limiter.now();
    let own = ctx
        .limiter
        .backoff
        .proofs
        .own_window(caller.budget(), caller.standing, now);
    let over = |bucket| match ctx.limiter.admit(bucket, caller.source.ip(), now) {
        Admission::Allowed => false,
        Admission::Over(_) if caller.source != Source::Tunnel => true,
        Admission::Over(_) | Admission::OverflowOver(_) => {
            own.is_none_or(|window| ctx.limiter.check(bucket, window, now).is_err())
        }
    };
    (over(Bucket::LoginMinute) || over(Bucket::LoginHour)).then(|| {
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

    /// The password or code was wrong (it is already counted): `answer` is
    /// the reply. A signed-in session that has now spent its own budget is
    /// ended, and told so instead: an answer about the password alone left
    /// the trader on a page whose every next click asked to sign in.
    pub fn failed(self, answer: Response) -> Response {
        let ended = self
            .session
            .as_ref()
            .is_some_and(|check| session_checks::end_if_spent(self.ctx, check.session_id()));
        if ended {
            session_spent()
        } else {
            answer
        }
    }

    fn give_back_session(&self) {
        if let Some(check) = &self.session {
            self.ctx.limiter.session_checks.give_back(check);
        }
    }
}

/// The reply to a session that spent its budget and was ended: signed out.
fn session_spent() -> Response {
    let mut resp = error(StatusCode::UNAUTHORIZED, session_checks::SESSION_SPENT);
    resp.headers_mut()
        .append(header::SET_COOKIE, clear_session_cookie());
    resp
}

/// Claim a check of the account's password or authenticator code from the
/// signed-in session `session_id` (a password change, two-factor
/// settings) before anything is checked: the refusal while its wait runs,
/// otherwise the attempt, already counted as a failure. The session stands
/// as a proven source does ([`Standing::signed_in`]): strangers spending
/// the account's remote budget never hold its owner up (security audit
/// 2026-12-21, M5). What bounds a stolen session instead is its own budget
/// ([`session_checks`]), which no number of addresses adds to: once spent,
/// the session is ended and its holder must sign in again. Each count is
/// taken under its lock before checking, so parallel requests cannot all
/// slip through. Call `middleware::sign_in_refused` first.
pub fn claim_signed_in<'a>(
    ctx: &'a AppState,
    source: Source,
    session_id: &str,
) -> Result<SignInAttempt<'a>, EarlyReply> {
    let Some(check) = session_checks::claim(ctx, session_id) else {
        return Err(Box::new(session_spent()));
    };
    match claim_sign_in(ctx, &SignInCaller::signed_in(ctx, source, session_id)) {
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

/// Claim a sign-in attempt (the password and code steps, and the setup
/// form), as [`claim_signed_in`] does, with one budget per caller whatever
/// name is typed, so the delays never tell which name is the account's.
pub fn claim_sign_in<'a>(
    ctx: &'a AppState,
    caller: &SignInCaller,
) -> Result<SignInAttempt<'a>, EarlyReply> {
    let claimed =
        ctx.limiter
            .backoff
            .claim_as(caller.budget(), Some(caller.standing), ctx.limiter.now());
    match claimed {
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

/// The browser whose signed-in session just changed the password stays
/// known under the new login, whose account generation is `generation`:
/// the value of its new known-browser cookie, kept across a restart like a
/// sign-in's. Every other browser and address has to sign in with the new
/// password first.
pub async fn keep_browser(ctx: &Arc<AppState>, generation: u64) -> String {
    let known = ctx
        .limiter
        .backoff
        .proofs
        .prove_browser(generation, ctx.limiter.now(), ctx.now());
    saved::save(ctx, generation).await;
    known
}
