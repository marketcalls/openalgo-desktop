//! The OpenAlgo server's one-time setup link (docs/server-build.md, W6):
//! how the trader creates the account in the browser once the site is
//! live, as on the web's first run, without a stranger who reaches the
//! public page first claiming it.
//!
//! `openalgo-server setup-link` (behind `sudo openalgo-ctl setup-link`, and
//! printed at the end of every install) draws 32 random bytes and prints
//! `https://<domain>/setup#<token>`. The token rides in the URL fragment,
//! which a browser never sends, so it reaches no nginx or app log and no
//! Referer; the setup page moves it into the form's body. Only its SHA-256
//! is kept, with when it was issued, in [`FILE`] in the data folder
//! (owner-only), compared in constant time. It works until the account
//! exists, or for [`VALID_FOR_DAYS`]; a new link replaces the last one,
//! and creating the account (here or on the command line) deletes it.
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

/// What `POST /setup` with a setup link came to.
#[derive(Debug)]
pub enum Outcome {
    /// The account was created and the link deleted.
    Created,
    /// Not this server's current link: nothing was checked or created.
    BadLink,
    /// The right link, too old.
    Expired,
    /// The link was right; the account was not created (a field the rules
    /// refuse, an account that already exists, a failed write).
    NotCreated(AppError),
}

/// The account the setup page asks for.
pub struct NewAccount<'a> {
    pub username: &'a str,
    pub email: &'a str,
    pub password: &'a str,
}

/// Create the account with the setup link's `token`, as the desktop's
/// setup page does (`AuthService::setup`), and delete the link once the
/// account exists. Blocking (Argon2): call it on the blocking pool.
/// Creating the account is one transaction that refuses a second account,
/// so two requests with the same link create one.
pub fn create_account(state: &AppState, token: &str, account: NewAccount<'_>) -> Outcome {
    match check(&state.data_dir, token, state.now()) {
        Check::Invalid => return Outcome::BadLink,
        Check::Expired => return Outcome::Expired,
        Check::Valid => {}
    }
    let created = AuthService::setup(state, account.username, account.email, account.password);
    if created.is_ok() || !AuthService::needs_setup(state).unwrap_or(true) {
        forget(&state.data_dir);
    }
    match created {
        Ok(()) => {
            tracing::info!("Account created with the setup link");
            Outcome::Created
        }
        Err(e) => Outcome::NotCreated(e),
    }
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
