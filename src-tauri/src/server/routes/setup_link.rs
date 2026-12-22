//! `POST /setup` on the OpenAlgo server: the account created in the
//! browser from any address, since every visitor of a server comes through
//! nginx (`services::setup_link`, docs/server-build.md W6): from the form
//! alone while no account exists, as on the web, or with the one-time
//! setup link's token on an instance that asks for one.
//!
//! A form sent with a wrong link, or after setup closed, is someone trying
//! to claim the server: a request from another site is refused before
//! anything counts, every request is under the sign-in limits of its
//! address, and a wrong, missing or expired token, or a form once the
//! account exists, spends the source's sign-in budget (`claim_sign_in`).
//! The link itself is 32 random bytes nobody can guess, so it is checked
//! first: its holder has a budget of its own, and strangers trying links
//! never keep the owner from the one the terminal printed (pre-release
//! review 2026-12-22, L1).

use super::auth::setup_answer;
use crate::security::account_rules::SETUP_NEEDS_LINK;
use crate::security::Secret;
use crate::server::envelope::error;
use crate::server::form::FormData;
use crate::server::middleware::{sign_in_refused, Source};
use crate::server::sign_in_guard::{claim_sign_in, login_limited, SignInAttempt, SignInCaller};
use crate::services::setup_link::{self, NewAccount, Outcome, LINK_EXPIRED};
use crate::state::AppState;
use axum::{
    http::{HeaderMap, StatusCode},
    response::Response,
};
use std::sync::Arc;

/// The form field the setup page sends the token in.
const TOKEN_FIELD: &str = "setup_token";

pub(super) async fn setup(
    ctx: &Arc<AppState>,
    source: Source,
    headers: &HeaderMap,
    form: FormData,
) -> Response {
    if let Some(r) = sign_in_refused(ctx, headers, source) {
        return r;
    }
    let token = Secret::new(form.get(TOKEN_FIELD).unwrap_or_default());
    let caller = caller(ctx, source, headers, &token).await;
    if let Some(r) = login_limited(ctx, &caller) {
        return r;
    }
    let attempt = match claim_sign_in(ctx, &caller) {
        Ok(a) => a,
        Err(r) => return *r,
    };
    let username = form.non_empty("username").unwrap_or_default();
    let email = form.non_empty("email").unwrap_or_default();
    let password = Secret::new(form.get("password").unwrap_or_default());
    if form
        .get("confirm_password")
        .is_some_and(|c| c != password.expose())
    {
        attempt.released();
        return error(StatusCode::BAD_REQUEST, "Passwords do not match.");
    }
    let r = ctx
        .off_runtime(move |c| {
            setup_link::create_account(
                c,
                token.expose(),
                NewAccount {
                    username: &username,
                    email: &email,
                    password: password.expose(),
                },
            )
        })
        .await;
    answer(attempt, r)
}

/// Who sent the form: the holder of the current setup link when `token` is
/// it, otherwise a visitor like any other.
async fn caller(
    ctx: &Arc<AppState>,
    source: Source,
    headers: &HeaderMap,
    token: &Secret,
) -> SignInCaller {
    let given = token.clone();
    let holds_link = ctx
        .off_runtime(move |c| setup_link::is_current(c, given.expose()))
        .await;
    if holds_link.unwrap_or(false) {
        SignInCaller::with_setup_link(ctx, source, token.expose())
    } else {
        SignInCaller::signing_in(ctx, source, headers)
    }
}

/// A wrong or expired link, or a form once setup is closed, counts as a
/// failed sign-in; anything else gives the attempt back and answers as the
/// desktop's setup page does.
fn answer(attempt: SignInAttempt<'_>, r: Result<Outcome, tokio::task::JoinError>) -> Response {
    let Ok(outcome) = r else {
        attempt.released();
        return setup_answer(Err(()));
    };
    match outcome {
        Outcome::BadLink | Outcome::Expired => {
            tracing::warn!("Account setup refused: no valid setup link");
            let message = if matches!(outcome, Outcome::Expired) {
                LINK_EXPIRED
            } else {
                SETUP_NEEDS_LINK
            };
            attempt.failed(error(StatusCode::FORBIDDEN, message))
        }
        Outcome::Closed(e) => {
            tracing::warn!("Account setup refused: the account already exists");
            attempt.failed(setup_answer(Ok(Err(e))))
        }
        Outcome::NotCreated(e) => {
            attempt.released();
            setup_answer(Ok(Err(e)))
        }
        Outcome::Created => {
            attempt.released();
            setup_answer(Ok(Ok(())))
        }
    }
}
