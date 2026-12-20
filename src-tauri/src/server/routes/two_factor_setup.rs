//! `/auth/login/totp-setup`: the authenticator a sign-in enrolls where
//! two-factor sign-in is required and the account has none yet (the
//! OpenAlgo server's rules, `security::account_rules`; docs/server-build.md
//! W6): after setup on the command line, and after a reset.
//!
//! The password step answers `totp_setup_required` and keeps the sign-in
//! pending, as for a code (`auth::ask_for_code`): no signed-in session, and
//! the keys its password opened are not installed, so no page, `/api/v1`
//! key, broker sign-in, feed or MCP opens meanwhile. Here the pending
//! sign-in reads its enrollment seed, then proves it with the first code,
//! which switches two-factor sign-in on and issues the session.

use super::auth::{finish_sign_in, foreign, pending_code_step};
use crate::security::{totp, Unlocked};
use crate::server::envelope::{error, json_response, EarlyReply};
use crate::server::form::FormData;
use crate::server::middleware::{claim_sign_in, login_limited, sign_in_refused, Sess, Src};
use crate::server::routes::webui::no_store;
use crate::services::auth_service::AuthService;
use crate::services::security_service::record_login;
use crate::session::web::WebSession;
use crate::state::AppState;
use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use serde_json::json;
use std::sync::Arc;

type Ctx = State<Arc<AppState>>;

/// What the password step and a code sent too early say.
pub const ENROLL_FIRST: &str = "Set up two-factor sign-in first: scan the code with an \
authenticator app, then enter the 6-digit code it shows.";

/// This session's pending sign-in, when it is one that enrolls.
fn pending_enrollment(
    ctx: &AppState,
    sess: Option<WebSession>,
) -> Result<(WebSession, String, Unlocked), EarlyReply> {
    let (s, user, keys) = pending_code_step(ctx, sess, ctx.now())?;
    if !s.pending_enrollment {
        return Err(Box::new(error(
            StatusCode::BAD_REQUEST,
            "Two-factor sign-in is already set up. Enter the code from your authenticator app.",
        )));
    }
    Ok((s, user, keys))
}

/// GET /auth/login/totp-setup -> the enrollment seed and its QR code, to
/// the pending sign-in only, never cached (as the Profile TOTP tab's).
pub async fn seed(State(ctx): Ctx, Sess(sess): Sess, headers: HeaderMap) -> Response {
    if foreign(&headers) {
        return error(StatusCode::FORBIDDEN, "Request blocked.");
    }
    let (_, user, keys) = match pending_enrollment(&ctx, sess) {
        Ok(p) => p,
        Err(r) => return *r,
    };
    match AuthService::enrollment_seed(&ctx, &user, &keys) {
        Ok(Some((account, secret))) => {
            let uri = totp::provisioning_uri(secret.expose(), &account);
            no_store(json_response(
                StatusCode::OK,
                json!({
                    "status": "success",
                    "qr_code": totp::qr_png_base64(&uri).ok(),
                    "totp_secret": secret.expose(),
                }),
            ))
        }
        Ok(None) => {
            tracing::error!("Two-factor setup: the account has no TOTP secret");
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Two-factor sign-in could not be set up. Sign in again.",
            )
        }
        Err(e) => e.into_response(),
    }
}

/// POST /auth/login/totp-setup (json or form: totp_code): the first code
/// of the new authenticator. Right, it switches two-factor sign-in on and
/// completes the sign-in; wrong, it spends the sign-in budget as a wrong
/// code does.
pub async fn confirm(
    State(ctx): Ctx,
    Sess(sess): Sess,
    Src(source): Src,
    headers: HeaderMap,
    form: FormData,
) -> Response {
    if let Some(r) = sign_in_refused(&ctx, &headers, source) {
        return r;
    }
    let ip = source.ip();
    if let Some(r) = login_limited(&ctx, ip) {
        return r;
    }
    let (s, user, keys) = match pending_enrollment(&ctx, sess) {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let code = form.non_empty("totp_code").unwrap_or_default();
    if code.is_empty() {
        return error(StatusCode::BAD_REQUEST, "TOTP code is required.");
    }
    let attempt = match claim_sign_in(&ctx, source) {
        Ok(a) => a,
        Err(r) => return *r,
    };
    match AuthService::enroll_totp_with(&ctx, &user, &code, &keys) {
        Ok(true) => {
            let proven = attempt.succeeded();
            let now = ctx.now();
            ctx.sessions
                .update(&s.id, |x| x.totp_verified_at = Some(now));
            record_login(&ctx, &user, ip, "success", "totp", None);
            let epoch = s.pending_epoch.unwrap_or(u64::MAX);
            finish_sign_in(&ctx, Some(&s.id), &user, (epoch, proven), keys).await
        }
        Ok(false) => {
            attempt.failed();
            record_login(&ctx, &user, ip, "failed", "totp", Some("invalid_totp"));
            error(StatusCode::UNAUTHORIZED, "Invalid TOTP code.")
        }
        Err(e) => {
            attempt.released();
            e.into_response()
        }
    }
}
