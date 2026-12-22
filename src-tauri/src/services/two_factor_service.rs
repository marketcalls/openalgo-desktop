//! Two-factor sign-in turned on and off from Profile where the
//! authenticator is kept behind the password (the OpenAlgo server,
//! `AccountRules::authenticator_behind_password`; docs/server-build.md).
//!
//! Off by default, as on the web and the desktop. The desktop's Profile
//! shows the seed stored at setup to any signed-in session; the server's
//! never does (security audit 2026-12-21, M3), so a stolen session cannot
//! copy the second factor or choose one:
//!
//! - [`start`]: the current password, proven again in that request, draws
//!   a new secret every time (an abandoned enrollment's is never reused)
//!   and keeps it in the session only, for [`ENROLLMENT_SECS`];
//! - [`confirm`]: a code from the app proves that secret; only then is it
//!   stored, encrypted, and asked at every sign-in;
//! - [`turn_off`]: the password and a current code.
//!
//! Each is one check of the password or a code from a signed-in session:
//! the routes claim it against the session's own budget and the sign-in
//! budgets first (`sign_in_guard::claim_signed_in`), and every check here is
//! blocking (Argon2), for the blocking pool.

use crate::db::sqlite::user::{self, TwoFactorFlags};
use crate::error::{AppError, Result};
use crate::security::{totp, Secret};
use crate::services::auth_service::AuthService;
use crate::session::web::PendingAuthenticator;
use crate::state::AppState;
use chrono::Duration;

/// What `/auth/2fa/configure` answers where the authenticator is kept
/// behind the password: the page's buttons ask for it.
pub const USE_PROFILE_BUTTONS: &str = "On the OpenAlgo server two-factor sign-in is turned on \
and off with your password. Reload Profile and use the buttons on its TOTP tab.";

/// How long an enrollment waits for the app's first code.
pub const ENROLLMENT_SECS: i64 = 600;

/// The new authenticator a page shows once.
pub struct Enrollment {
    pub secret: Secret,
    /// The QR code as a base64 PNG; `None` when it could not be drawn (the
    /// key still works by hand).
    pub qr_png_base64: Option<String>,
}

/// What [`start`] came to.
pub enum Start {
    WrongPassword,
    /// Two-factor sign-in is already on: turn it off first, which needs a
    /// code, so a session cannot swap the authenticator with the password
    /// alone.
    AlreadyOn,
    Started(Enrollment),
}

/// What [`confirm`] came to.
#[derive(Debug, PartialEq, Eq)]
pub enum Confirm {
    /// No enrollment is waiting in this session (none started, or it
    /// expired).
    NotStarted,
    WrongCode,
    /// Two-factor sign-in was turned on meanwhile (another session, or the
    /// terminal): this enrollment is dropped and the authenticator stays.
    AlreadyOn,
    On,
}

/// What [`turn_off`] came to.
#[derive(Debug, PartialEq, Eq)]
pub enum Off {
    WrongPassword,
    WrongCode,
    AlreadyOff,
    Off,
}

fn account(state: &AppState, username: &str) -> Result<Option<user::UserRow>> {
    let conn = state.sqlite.conn()?;
    user::find_by_username(&conn, username)
}

fn password_right(state: &AppState, row: &user::UserRow, password: &str) -> Result<bool> {
    state.security.verify_password(password, &row.password_hash)
}

/// Start an enrollment for the signed-in `username` in `session_id`.
pub fn start(state: &AppState, session_id: &str, username: &str, password: &str) -> Result<Start> {
    let Some(row) = account(state, username)? else {
        return Ok(Start::WrongPassword);
    };
    if !password_right(state, &row, password)? {
        return Ok(Start::WrongPassword);
    }
    // An authenticator stored at all, whatever sign-in asks of it: one is
    // replaced only by turning it off first, which needs a code from it.
    if row.totp_enabled {
        return Ok(Start::AlreadyOn);
    }
    let secret = Secret::new(totp::generate_secret());
    let pending = PendingAuthenticator {
        secret: secret.clone(),
        started: state.now(),
    };
    if !state
        .sessions
        .update(session_id, |s| s.pending_authenticator = Some(pending))
    {
        return Err(AppError::Internal(
            "the session ended while two-factor sign-in was being set up".into(),
        ));
    }
    let label = row.email.clone().unwrap_or_else(|| row.username.clone());
    let qr_png_base64 = totp::qr_png_base64(&totp::provisioning_uri(secret.expose(), &label))
        .map_err(|e| tracing::debug!("The QR code could not be drawn: {}", e))
        .ok();
    Ok(Start::Started(Enrollment {
        secret,
        qr_png_base64,
    }))
}

/// Prove the enrollment waiting in `session_id` with `code` and switch
/// two-factor sign-in on. A right code spends its time step, as at a
/// sign-in.
pub fn confirm(state: &AppState, session_id: &str, username: &str, code: &str) -> Result<Confirm> {
    let now = state.now();
    let pending = state
        .sessions
        .get(session_id, now)
        .and_then(|s| s.pending_authenticator)
        .filter(|p| now - p.started <= Duration::seconds(ENROLLMENT_SECS));
    let Some(pending) = pending else {
        return Ok(Confirm::NotStarted);
    };
    let step = totp::verify(
        pending.secret.expose(),
        code.trim(),
        now.timestamp().max(0) as u64,
    );
    if !step.is_some_and(|step| state.totp_steps.spend(username, step)) {
        return Ok(Confirm::WrongCode);
    }
    let added =
        AuthService::add_authenticator(state, username, pending.secret.expose(), &state.security)?;
    state.sessions.forget_pending_authenticators();
    if !added {
        return Ok(Confirm::AlreadyOn);
    }
    state
        .sessions
        .update(session_id, |s| s.totp_verified_at = Some(now));
    tracing::info!("Two-factor sign-in turned on from Profile");
    Ok(Confirm::On)
}

/// Switch two-factor sign-in off for `username` with its password and a
/// current code.
pub fn turn_off(state: &AppState, username: &str, password: &str, code: &str) -> Result<Off> {
    let Some(row) = account(state, username)? else {
        return Ok(Off::WrongPassword);
    };
    if !password_right(state, &row, password)? {
        return Ok(Off::WrongPassword);
    }
    if !row.totp_enabled {
        return Ok(Off::AlreadyOff);
    }
    if !AuthService::verify_totp_for(state, username, code.trim())? {
        return Ok(Off::WrongCode);
    }
    AuthService::set_two_factor(state, row.id, TWO_FACTOR_OFF)?;
    state.sessions.forget_pending_authenticators();
    tracing::info!("Two-factor sign-in turned off from Profile");
    Ok(Off::Off)
}

/// Two-factor sign-in off, with every requirement that needs it.
pub const TWO_FACTOR_OFF: TwoFactorFlags = TwoFactorFlags {
    enabled: false,
    login: false,
    password_reset: false,
    mcp: false,
};
