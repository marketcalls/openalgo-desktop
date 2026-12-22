//! `/auth/2fa/enroll`, `/auth/2fa/enroll/confirm` and `/auth/2fa/off`: the
//! OpenAlgo server's Profile turns two-factor sign-in on and off with the
//! password (`services::two_factor_service`). The desktop's Profile uses
//! `/auth/2fa/configure`, as the web's does, and these answer 404 there.
//!
//! Each request is one check of the password or a code from a signed-in
//! session: refused from another site before anything counts, then
//! claimed against the session's own budget (5 wrong answers an hour, then
//! signed out) and the sign-in limits and budgets (`auth::claim_limited`).

use super::auth::claim_limited;
use crate::server::envelope::{error, EarlyReply};
use crate::server::form::FormData;
use crate::server::middleware::{clear_session_cookie, sign_in_refused, AuthedUser, Src, User};
use crate::server::routes::webui::no_store;
use crate::server::session_checks::SESSION_SPENT;
use crate::server::sign_in_guard::SignInAttempt;
use crate::services::two_factor_service::{self as two_factor, Confirm, Off, Start};
use crate::state::AppState;
use axum::{
    extract::State,
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;
use std::sync::Arc;

type Ctx = State<Arc<AppState>>;

/// Profile's two-factor routes on the server (all three answer 404 on the
/// desktop, whose Profile uses `/auth/2fa/configure`).
pub fn table() -> Vec<super::RouteSpec> {
    vec![
        r!(POST, "/auth/2fa/enroll", User, enroll),
        r!(POST, "/auth/2fa/enroll/confirm", User, enroll_confirm),
        r!(POST, "/auth/2fa/off", User, off),
    ]
}

const WRONG_PASSWORD: &str = "That is not your current password.";
const WRONG_CODE: &str = "That code is not right. Enter the code the app shows now.";
const ALREADY_ON: &str =
    "Two-factor sign-in is already on. To use another app or phone, turn it off first.";

/// The checks every request here passes before its own: the server's
/// rules, the same-origin check and the budgets.
fn admit<'a>(
    ctx: &'a AppState,
    source: crate::server::middleware::Source,
    headers: &HeaderMap,
    user: &AuthedUser,
) -> Result<SignInAttempt<'a>, EarlyReply> {
    if !ctx.account_rules.authenticator_behind_password() {
        return Err(Box::new(error(StatusCode::NOT_FOUND, "Not found")));
    }
    if let Some(r) = sign_in_refused(ctx, headers, source) {
        return Err(Box::new(r));
    }
    claim_limited(ctx, source, &user.session_id)
}

/// A wrong answer counts and is told as `wrong` (a 400, so the page stays
/// to show it), or, when it spent the session's budget and so ended the
/// session, as signed out; anything else gives the attempt back.
fn settle(
    ctx: &AppState,
    attempt: SignInAttempt<'_>,
    session_id: &str,
    wrong: Option<&str>,
) -> Option<Response> {
    let Some(message) = wrong else {
        attempt.released();
        return None;
    };
    attempt.failed();
    if ctx.sessions.get(session_id, ctx.now()).is_none() {
        let mut resp = error(StatusCode::UNAUTHORIZED, SESSION_SPENT);
        resp.headers_mut()
            .append(header::SET_COOKIE, clear_session_cookie());
        return Some(resp);
    }
    Some(error(StatusCode::BAD_REQUEST, message))
}

fn failed(e: crate::error::AppError) -> Response {
    tracing::error!("Two-factor sign-in could not be changed: {}", e);
    error(
        StatusCode::INTERNAL_SERVER_ERROR,
        "Two-factor sign-in could not be changed. Try again.",
    )
}

/// POST /auth/2fa/enroll (password): a new authenticator's key and QR
/// code, after the password, never cached.
pub async fn enroll(
    State(ctx): Ctx,
    User(u): User,
    Src(source): Src,
    headers: HeaderMap,
    form: FormData,
) -> Response {
    let attempt = match admit(&ctx, source, &headers, &u) {
        Ok(a) => a,
        Err(r) => return *r,
    };
    let password = crate::security::Secret::new(form.get("password").unwrap_or_default());
    let (sid, name) = (u.session_id.clone(), u.username.clone());
    let r = ctx
        .blocking(move |c| two_factor::start(c, &sid, &name, password.expose()))
        .await;
    let wrong = matches!(r, Ok(Start::WrongPassword)).then_some(WRONG_PASSWORD);
    if let Some(answer) = settle(&ctx, attempt, &u.session_id, wrong) {
        return answer;
    }
    match r {
        Ok(Start::Started(e)) => no_store(
            Json(json!({
                "status": "success",
                "totp_secret": e.secret.expose(),
                "qr_code": e.qr_png_base64,
            }))
            .into_response(),
        ),
        Ok(Start::AlreadyOn) => error(StatusCode::BAD_REQUEST, ALREADY_ON),
        // Answered by `settle`.
        Ok(Start::WrongPassword) => error(StatusCode::BAD_REQUEST, WRONG_PASSWORD),
        Err(e) => failed(e),
    }
}

/// POST /auth/2fa/enroll/confirm (totp_code): the app's first code turns
/// two-factor sign-in on.
pub async fn enroll_confirm(
    State(ctx): Ctx,
    User(u): User,
    Src(source): Src,
    headers: HeaderMap,
    form: FormData,
) -> Response {
    let attempt = match admit(&ctx, source, &headers, &u) {
        Ok(a) => a,
        Err(r) => return *r,
    };
    let code = form.get("totp_code").unwrap_or_default().to_string();
    let (sid, name) = (u.session_id.clone(), u.username.clone());
    let r = ctx
        .blocking(move |c| two_factor::confirm(c, &sid, &name, &code))
        .await;
    let wrong = matches!(r, Ok(Confirm::WrongCode)).then_some(WRONG_CODE);
    if let Some(answer) = settle(&ctx, attempt, &u.session_id, wrong) {
        return answer;
    }
    match r {
        Ok(Confirm::On) => Json(json!({
            "status": "success",
            "message": "Two-factor sign-in is on. Every sign-in now asks for a code from the app.",
        }))
        .into_response(),
        Ok(Confirm::NotStarted) => error(
            StatusCode::BAD_REQUEST,
            "Setting up two-factor sign-in took too long, or was not started. Start again.",
        ),
        Ok(Confirm::AlreadyOn) => error(StatusCode::BAD_REQUEST, ALREADY_ON),
        Ok(Confirm::WrongCode) => error(StatusCode::BAD_REQUEST, WRONG_CODE),
        Err(e) => failed(e),
    }
}

/// POST /auth/2fa/off (password, totp_code)
pub async fn off(
    State(ctx): Ctx,
    User(u): User,
    Src(source): Src,
    headers: HeaderMap,
    form: FormData,
) -> Response {
    let attempt = match admit(&ctx, source, &headers, &u) {
        Ok(a) => a,
        Err(r) => return *r,
    };
    let password = crate::security::Secret::new(form.get("password").unwrap_or_default());
    let code = form.get("totp_code").unwrap_or_default().to_string();
    let name = u.username.clone();
    let r = ctx
        .blocking(move |c| two_factor::turn_off(c, &name, password.expose(), &code))
        .await;
    let wrong = match r {
        Ok(Off::WrongPassword) => Some(WRONG_PASSWORD),
        Ok(Off::WrongCode) => Some(WRONG_CODE),
        _ => None,
    };
    if let Some(answer) = settle(&ctx, attempt, &u.session_id, wrong) {
        return answer;
    }
    match r {
        Ok(Off::Off) => Json(json!({
            "status": "success",
            "message": "Two-factor sign-in is off. Sign-in asks for your password only.",
        }))
        .into_response(),
        Ok(Off::AlreadyOff) => Json(json!({
            "status": "success",
            "message": "Two-factor sign-in is already off.",
        }))
        .into_response(),
        Ok(Off::WrongPassword) => error(StatusCode::BAD_REQUEST, WRONG_PASSWORD),
        Ok(Off::WrongCode) => error(StatusCode::BAD_REQUEST, WRONG_CODE),
        Err(e) => failed(e),
    }
}
