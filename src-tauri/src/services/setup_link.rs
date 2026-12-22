//! How the OpenAlgo server's account is created in the browser
//! (docs/server-build.md, W6), and its opt-in one-time setup link.
//!
//! By default the server behaves like the web's first run (maintainer,
//! 2026-12-22): while no account exists, whoever opens the site first
//! fills in the setup form. An instance can ask for a setup link instead,
//! so a stranger who reaches a fresh site first cannot claim it: the
//! installers' `--setup-link`, or `openalgo-server setup-link` (behind
//! `sudo openalgo-ctl setup-link`) at any time before the account exists.
//!
//! **The mode is the link's record.** An instance asks for its link while
//! its data folder holds [`FILE`] ([`required`]); a record that cannot be
//! read, or whose presence cannot be told, asks for it too (fail closed).
//! Creating the account (here or on the command line) deletes the record,
//! and from then on setup is closed whatever the mode was. Deleting the
//! file by hand before the account exists turns the link off again.
//!
//! `setup-link` draws 32 random bytes and prints
//! `https://<domain>/setup#<token>`. The token rides in the URL fragment,
//! which a browser never sends, so it reaches no nginx or app log and no
//! Referer; the setup page moves it into the form's body. Only its SHA-256
//! is kept, with when it was issued, owner-only, compared in constant
//! time. It works until the account exists, or for [`VALID_FOR_DAYS`]; a
//! new link replaces the last one. An expired link keeps the instance
//! asking for a link: a new one is the way on.
//!
//! The file is read again at every check, so a link issued while the
//! server runs works at once. It is not one of `db::upgrade::STORES`: an
//! update's backup never needs it, and the server's account checks hold
//! whatever it says.

use crate::error::{AppError, Result};
use crate::security::{fsperm, Secret};
use crate::services::auth_service::AuthService;
use crate::state::AppState;
use base64::Engine;
use chrono::{DateTime, Duration, Utc};
use rand::RngCore;
use sha2::{Digest, Sha256};
use std::path::Path;
use subtle::ConstantTimeEq;

/// The setup link's record in the data folder: `v1 <sha256 hex> <issued, unix seconds>`.
pub const FILE: &str = "setup-link";

/// How long a setup link works.
pub const VALID_FOR_DAYS: i64 = 7;

/// What a browser hears for a setup link that expired.
pub const LINK_EXPIRED: &str = "This setup link has expired. Connect to the server over SSH and \
run sudo openalgo-ctl setup-link (add the instance's name if the server runs more than one) for \
a new one.";

/// A token as the page sends it: base64url of 32 bytes or more.
fn well_formed(token: &str) -> bool {
    token.len() >= 43
        && token.len() <= 128
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn digest(token: &str) -> [u8; 32] {
    Sha256::digest(token.as_bytes()).into()
}

/// A new setup link's token for the data folder `data`, replacing any
/// earlier one; only its hash is written.
pub fn issue(data: &Path, now: DateTime<Utc>) -> Result<Secret> {
    let mut raw = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut raw);
    let token = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(raw);
    let record = format!("v1 {} {}\n", hex::encode(digest(&token)), now.timestamp());
    fsperm::write_private_file(&data.join(FILE), record.as_bytes())
        .map_err(|e| AppError::Internal(format!("the setup link could not be written: {}", e)))?;
    fsperm::sync_dir(data);
    Ok(Secret::new(token))
}

/// Whether the instance with the data folder `data` asks for its setup
/// link: its record is there, or its presence cannot be told.
pub fn required(data: &Path) -> bool {
    match std::fs::symlink_metadata(data.join(FILE)) {
        Ok(_) => true,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        Err(e) => {
            tracing::warn!("Could not tell whether a setup link was issued: {}", e);
            true
        }
    }
}

/// Delete the setup link of `data`, if there is one: the account exists.
pub fn forget(data: &Path) {
    match std::fs::remove_file(data.join(FILE)) {
        Ok(()) => fsperm::sync_dir(data),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => tracing::warn!("Could not delete the used setup link: {}", e),
    }
}

/// What a token from the setup page is.
#[derive(Debug, PartialEq, Eq)]
pub enum Check {
    /// The current link, not expired.
    Valid,
    /// The current link, issued more than [`VALID_FOR_DAYS`] ago.
    Expired,
    /// Missing, malformed, not the current link's, or no link is issued.
    Invalid,
}

/// Whether `token` is the setup link of `data` at `now`.
pub fn check(data: &Path, token: &str, now: DateTime<Utc>) -> Check {
    let Ok(record) = std::fs::read_to_string(data.join(FILE)) else {
        return Check::Invalid;
    };
    let mut parts = record.split_whitespace();
    let (Some("v1"), Some(hash), Some(issued)) = (parts.next(), parts.next(), parts.next()) else {
        tracing::warn!("The setup link's record cannot be read; issue a new link");
        return Check::Invalid;
    };
    let (Ok(stored), Ok(issued)) = (hex::decode(hash), issued.parse::<i64>()) else {
        tracing::warn!("The setup link's record cannot be read; issue a new link");
        return Check::Invalid;
    };
    // Hashed first, so the comparison takes the same time for any input.
    let given = digest(token);
    if !well_formed(token) || stored.len() != 32 || !bool::from(given.ct_eq(&stored[..])) {
        return Check::Invalid;
    }
    // In whole seconds, as the record keeps the time it was issued.
    if now.timestamp() - issued <= Duration::days(VALID_FOR_DAYS).num_seconds() {
        Check::Valid
    } else {
        Check::Expired
    }
}

/// Whether `token` is the instance's current setup link, not expired:
/// asked before anything counts against whoever sends it.
/// [`create_account`] checks it again.
pub fn is_current(state: &AppState, token: &str) -> bool {
    !token.is_empty() && check(&state.data_dir, token, state.now()) == Check::Valid
}

/// What `POST /setup` on the server came to.
#[derive(Debug)]
pub enum Outcome {
    /// The account was created (and a setup link deleted).
    Created,
    /// The instance asks for its link and this is not its current link:
    /// nothing was checked or created.
    BadLink,
    /// The right link, too old.
    Expired,
    /// The instance asks for no link and the account already exists:
    /// setup is closed.
    Closed(AppError),
    /// Not created: a field the rules refuse, a failed write, or (with the
    /// right link) an account that already exists.
    NotCreated(AppError),
}

/// The account the setup page asks for.
pub struct NewAccount<'a> {
    pub username: &'a str,
    pub email: &'a str,
    pub password: &'a str,
}

/// Create the account from the setup page, as the desktop's setup page
/// does (`AuthService::setup`): with the setup link's `token` when the
/// instance asks for one, from the form alone otherwise. Blocking
/// (Argon2): call it on the blocking pool. Creating the account is one
/// transaction that refuses a second account, so two first visitors (or
/// two requests with the same link) create one.
pub fn create_account(state: &AppState, token: &str, account: NewAccount<'_>) -> Outcome {
    let with_link = required(&state.data_dir);
    if with_link {
        match check(&state.data_dir, token, state.now()) {
            Check::Invalid => return Outcome::BadLink,
            Check::Expired => return Outcome::Expired,
            Check::Valid => {}
        }
    }
    let created = AuthService::setup(state, account.username, account.email, account.password);
    let exists = created.is_ok() || !AuthService::needs_setup(state).unwrap_or(true);
    if exists {
        forget(&state.data_dir);
    }
    match created {
        Ok(()) => {
            tracing::info!(
                "Account created from the setup page (setup link asked for: {})",
                with_link
            );
            Outcome::Created
        }
        Err(e) if exists && !with_link => Outcome::Closed(e),
        Err(e) => Outcome::NotCreated(e),
    }
}

/// What `GET /auth/check-setup` adds on the server: whether the setup page
/// needs the instance's link (never while an account exists).
pub fn page_needs_link(state: &AppState, needs_setup: bool) -> bool {
    needs_setup && required(&state.data_dir)
}

/// Whether the data folder `data` holds an account, read without opening
/// the app (a running server keeps the folder's lock): `setup-link`
/// refuses to issue a link nobody could use.
pub fn account_exists(data: &Path) -> Result<bool> {
    let db = data.join("openalgo.db");
    if !db.exists() {
        return Ok(false);
    }
    let conn = rusqlite::Connection::open_with_flags(
        &db,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    match crate::db::sqlite::user::has_user(&conn) {
        Ok(found) => Ok(found),
        // A folder whose database has no tables yet has no account.
        Err(AppError::Database(rusqlite::Error::SqliteFailure(_, Some(m))))
            if m.starts_with("no such table") =>
        {
            Ok(false)
        }
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests;
