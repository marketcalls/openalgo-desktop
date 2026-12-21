//! `POST /setup` on the OpenAlgo server: the account created in the
//! browser with the one-time setup link's token (`services::setup_link`,
//! docs/server-build.md W6), from any address, since every visitor of a
//! server comes through nginx.
//!
//! The token is a credential guessed like a password: a request from
//! another site is refused before anything counts, every request is under
//! the sign-in limits of its address, and a wrong, missing or expired token
//! spends the source's sign-in budget (`claim_sign_in_as`).

use super::auth::setup_answer;
use crate::security::account_rules::SETUP_NEEDS_LINK;
use crate::security::Secret;
use crate::server::envelope::error;
use crate::server::form::FormData;
use crate::server::middleware::{
    claim_sign_in_as, login_limited, sign_in_refused, SignInAttempt, Source,
};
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
    if let Some(r) = login_limited(ctx, source.ip()) {
        return r;
    }
    let attempt = match claim_sign_in_as(ctx, source, headers) {
        Ok(a) => a,
        Err(r) => return *r,
    };
    let token = Secret::new(form.get(TOKEN_FIELD).unwrap_or_default());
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

/// A wrong or expired link counts as a failed sign-in; anything else gives
/// the attempt back and answers as the desktop's setup page does.
fn answer(attempt: SignInAttempt<'_>, r: Result<Outcome, tokio::task::JoinError>) -> Response {
    let refused = match &r {
        Ok(Outcome::BadLink) => Some(SETUP_NEEDS_LINK),
        Ok(Outcome::Expired) => Some(LINK_EXPIRED),
        _ => None,
    };
    if let Some(message) = refused {
        attempt.failed();
        tracing::warn!("Account setup refused: no valid setup link");
        return error(StatusCode::FORBIDDEN, message);
    }
    attempt.released();
    setup_answer(match r {
        Ok(Outcome::NotCreated(e)) => Ok(Err(e)),
        Ok(_) => Ok(Ok(())),
        Err(_) => Err(()),
    })
}
