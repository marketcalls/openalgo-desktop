//! Two-factor sign-in on the server's terminal (docs/server-build.md, W6):
//! the question `setup` and `reset` ask, the authenticator shown here, and
//! `openalgo-server two-factor on|off`.
//!
//! Off by default (maintainer, 2026-12-21). `on` asks for the account's
//! password (its keys encrypt the new seed), shows a new authenticator and
//! changes nothing until a code from it is right. `off` is the way back
//! for a lost phone: the account's password alone, on the server, as the
//! user that owns the data folder (`sudo openalgo-ctl two-factor off`).
//! The server is stopped meanwhile (the data folder's lock).

use super::account::{failed, finish, gave_up, with_app, TRIES};
use super::terminal::{Terminal, Tty};
use crate::security::{totp, Secret, SignInFrom, Unlocked};
use crate::services::auth_service::{AuthService, LoginOutcome};
use crate::services::two_factor_service::TWO_FACTOR_OFF;
use crate::state::AppState;
use std::path::Path;
use std::process::ExitCode;

/// The question `setup` and `reset` ask; no is the default.
const OFFER: &str = "Turn on two-factor sign-in with an authenticator app now? [y/N]: ";

/// `openalgo-server two-factor on|off --data <folder>`.
pub(super) fn run(data: &Path, on: bool) -> ExitCode {
    finish(Tty::open("two-factor").and_then(|mut t| {
        if on {
            switch_on(data, &mut t)
        } else {
            switch_off(data, &mut t)
        }
    }))
}

/// Whether the operator says yes to two-factor sign-in now.
pub(super) fn offer(term: &mut dyn Terminal) -> Result<bool, String> {
    let answer = term.line(OFFER)?;
    Ok(matches!(
        answer.trim().to_ascii_lowercase().as_str(),
        "y" | "yes"
    ))
}

fn switch_on(data: &Path, term: &mut dyn Terminal) -> Result<String, String> {
    with_app(data, "two-factor", |ctx| {
        let row = the_account(ctx, data)?;
        if row.totp_enabled {
            return Ok(already_on(&row.username));
        }
        turn_on(ctx, term, &row.username)
    })
}

fn switch_off(data: &Path, term: &mut dyn Terminal) -> Result<String, String> {
    with_app(data, "two-factor", |ctx| {
        let row = the_account(ctx, data)?;
        if !row.totp_enabled {
            return Ok(format!(
                "Two-factor sign-in is already off for {}. Nothing was changed.",
                row.username
            ));
        }
        term.tell(&format!(
            "This turns two-factor sign-in off for {}: sign-in then asks for the password only.",
            row.username
        ));
        password_proof(ctx, term, &row.username)?;
        AuthService::set_two_factor(ctx, row.id, TWO_FACTOR_OFF)
            .map_err(|e| failed("two-factor", e))?;
        Ok(format!(
            "Two-factor sign-in is off for {}. Start the server and sign in with the password. \
             Remove the old OpenAlgo entry from the authenticator app, and turn two-factor \
             sign-in on again on Profile, TOTP tab, with your new phone.",
            row.username
        ))
    })
}

/// An authenticator is replaced only by turning it off first, which on
/// Profile needs a code from it.
fn already_on(name: &str) -> String {
    format!(
        "Two-factor sign-in is already on for {}. Nothing was changed. To use another app or \
         phone, turn it off first (openalgo-ctl two-factor off), then on again.",
        name
    )
}

fn the_account(ctx: &AppState, data: &Path) -> Result<crate::db::sqlite::user::UserRow, String> {
    let conn = ctx.sqlite.conn().map_err(|e| failed("two-factor", e))?;
    crate::db::sqlite::user::find_first(&conn)
        .map_err(|e| failed("two-factor", e))?
        .ok_or_else(|| {
            format!(
                "There is no account in {} yet. Create it first (the site's setup page, \
                 or openalgo-server setup --data {}).",
                data.display(),
                data.display()
            )
        })
}

/// The account's password, asked up to [`TRIES`] times: the keys it opens.
fn password_proof(ctx: &AppState, term: &mut dyn Terminal, name: &str) -> Result<Unlocked, String> {
    for _ in 0..TRIES {
        let password = term.secret("The account's password (not shown): ")?;
        match AuthService::verify_credentials(ctx, name, password.expose(), SignInFrom::Elsewhere) {
            LoginOutcome::Success(_, k) | LoginOutcome::TotpRequired(_, k) => return Ok(k),
            LoginOutcome::Invalid => term.tell("That is not the account's password."),
            LoginOutcome::FailedAfterProof(e) | LoginOutcome::Unreadable(e) => {
                return Err(failed("two-factor", e))
            }
            LoginOutcome::MoveInAppWindow => {
                return Err(
                    "The account's keys could not be opened. Nothing was changed. Run \
                     openalgo-server reset to start fresh with a new password."
                        .into(),
                )
            }
        }
    }
    Err(gave_up())
}

/// Two-factor sign-in for the account `name`, which has none: its
/// password, then a new authenticator proven by a code, switched on for
/// every sign-in. Always a new secret: the stored seed may have been shown
/// before, so it is never reused.
pub(super) fn turn_on(
    ctx: &AppState,
    term: &mut dyn Terminal,
    name: &str,
) -> Result<String, String> {
    let keys = password_proof(ctx, term, name)?;
    let account = AuthService::authenticator_label(ctx, name)
        .map_err(|e| failed("two-factor", e))?
        .unwrap_or_else(|| name.to_string());
    let secret = enroll_new(ctx, term, &account)?;
    let added = AuthService::add_authenticator(ctx, name, secret.expose(), &keys.manager())
        .map_err(|e| failed("two-factor", e))?;
    if !added {
        return Ok(already_on(name));
    }
    Ok(format!(
        "Two-factor sign-in is on for {}. Start the server and sign in with the password and a \
         code from the authenticator app.",
        name
    ))
}

/// The prompt for an authenticator code.
const CODE_PROMPT: &str = "The 6-digit code the app shows: ";

const WRONG_CODE: &str = "That code is not right. Check that the app and the server show the \
same time, then enter the code the app shows now.";

/// A new authenticator for `account`: its secret shown as a QR code and as
/// text, and proven by a code the app then shows. Nothing is written.
pub(super) fn enroll_new(
    ctx: &AppState,
    term: &mut dyn Terminal,
    account: &str,
) -> Result<Secret, String> {
    let secret = Secret::new(totp::generate_secret());
    show_authenticator(term, account, secret.expose());
    for _ in 0..TRIES {
        let code = term.line(CODE_PROMPT)?;
        let now = ctx.now().timestamp().max(0) as u64;
        if totp::verify(secret.expose(), code.trim(), now).is_some() {
            return Ok(secret);
        }
        term.tell(WRONG_CODE);
    }
    Err(gave_up())
}

/// The authenticator's QR code, its key and its address, on the terminal.
fn show_authenticator(term: &mut dyn Terminal, account: &str, secret: &str) {
    let uri = totp::provisioning_uri(secret, account);
    term.tell(
        "Two-factor sign-in: scan this QR code with an authenticator app (Google \
         Authenticator, Microsoft Authenticator, Authy, 1Password and others).",
    );
    match totp::qr_terminal(&uri) {
        Ok(qr) => term.tell(&qr),
        Err(e) => tracing::debug!("The QR code could not be drawn: {}", e),
    }
    term.tell(&format!(
        "If the code cannot be scanned, add the account in the app by hand with this key: {}\n\
         (its setup address: {})",
        secret, uri
    ));
}

#[cfg(test)]
mod tests;
