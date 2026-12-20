//! `openalgo-server setup` and `openalgo-server reset`: the account on the
//! server's command line (docs/server-build.md, W6). A browser never
//! creates or resets the server's account (`security::account_rules`), so
//! a fresh server cannot be claimed by whoever opens its page first.
//!
//! Both run with the server stopped (the data folder's lock refuses a
//! folder a running server has open), as the user that owns the data
//! folder (the service's user), so every file keeps its owner and its
//! owner-only mode (`security::fsperm`). Answers come from the terminal
//! only, passwords without echo ([`super::terminal`]).
//!
//! Two-factor sign-in is set up here too, never in a browser: both
//! commands show a new authenticator's QR code and change nothing until a
//! code from it is right, so the password alone never signs in and never
//! chooses the second factor (trust on first use). `setup` on an account
//! with no authenticator yet (a desktop data folder brought to the server)
//! enrolls one after its password.

use super::terminal::{Terminal, Tty};
use super::{refuse, say};
use crate::db::upgrade::{DataFolderLock, Refusal};
use crate::security::account_rules::SERVER_REQUIRES_TWO_FACTOR;
use crate::security::{totp, Secret, SignInFrom};
use crate::services::auth_service::{self, AuthService, LoginOutcome};
use crate::state::AppState;
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

/// Tries at each question before the command gives up.
const TRIES: usize = 3;

/// The word `reset` asks to be typed.
pub(super) const CONFIRM_WORD: &str = "RESET";

const PASSWORD_RULES: &str = "The password needs at least 8 characters, with an uppercase \
letter, a lowercase letter, a number and one of !@#$%^&*.";

/// `openalgo-server setup --data <folder>`.
pub(super) fn setup(data: &Path) -> ExitCode {
    finish(Tty::open("setup").and_then(|mut t| create(data, &mut t)))
}

/// `openalgo-server reset --data <folder>`.
pub(super) fn reset(data: &Path) -> ExitCode {
    finish(Tty::open("reset").and_then(|mut t| start_fresh(data, &mut t)))
}

fn finish(done: Result<String, String>) -> ExitCode {
    match done {
        Ok(text) => say(&text),
        Err(text) => {
            refuse(&text);
            ExitCode::FAILURE
        }
    }
}

/// Create the account of `data`, asking `term` for it, with its
/// authenticator; or enroll the authenticator of an account that has none.
pub(super) fn create(data: &Path, term: &mut dyn Terminal) -> Result<String, String> {
    with_app(data, "setup", |ctx| {
        if !AuthService::needs_setup(ctx).map_err(|e| failed("setup", e))? {
            let account = {
                let conn = ctx.sqlite.conn().map_err(|e| failed("setup", e))?;
                crate::db::sqlite::user::find_first(&conn).map_err(|e| failed("setup", e))?
            };
            return match account {
                Some(row) if SERVER_REQUIRES_TWO_FACTOR && !row.totp_enabled => {
                    enroll_existing(ctx, term, &row.username)
                }
                _ => Err(format!(
                    "An account already exists in {}. Nothing was changed. To set a new \
                     password, run openalgo-server reset --data {}.",
                    data.display(),
                    data.display()
                )),
            };
        }
        term.tell(&format!(
            "Create the OpenAlgo account for the data folder {}.",
            data.display()
        ));
        let username = ask(term, "User name: ", |v| {
            auth_service::valid_username(v)
                .then_some(())
                .ok_or("Enter a user name of up to 80 characters.")
        })?;
        let email = ask(term, "Email: ", |v| {
            auth_service::valid_email(v.trim())
                .then_some(())
                .ok_or("Enter a valid email address.")
        })?;
        let password = new_password(term, "Password")?;
        if !SERVER_REQUIRES_TWO_FACTOR {
            AuthService::setup(ctx, &username, &email, password.expose())
                .map_err(|e| failed("setup", e))?;
            return Ok(format!(
                "The account {} was created. Start the server, open its page and sign in.",
                username.trim()
            ));
        }
        let secret = enroll_new(ctx, term, email.trim())?;
        AuthService::setup_with_authenticator(
            ctx,
            &username,
            &email,
            password.expose(),
            secret.expose(),
        )
        .map_err(|e| failed("setup", e))?;
        Ok(format!(
            "The account {} was created with two-factor sign-in. Start the server, open its page \
             and sign in with the password and a code from the authenticator app.",
            username.trim()
        ))
    })
}

/// An account without an authenticator: its password, then a new
/// authenticator proven by a code, switched on for every sign-in.
fn enroll_existing(ctx: &AppState, term: &mut dyn Terminal, name: &str) -> Result<String, String> {
    term.tell(&format!(
        "The account {} has no two-factor sign-in yet, which the OpenAlgo server requires. Set \
         it up now with an authenticator app.",
        name
    ));
    let mut keys = None;
    for _ in 0..TRIES {
        let password = term.secret("The account's password (not shown): ")?;
        match AuthService::verify_credentials(ctx, name, password.expose(), SignInFrom::Elsewhere) {
            LoginOutcome::EnrollTotp(_, k) | LoginOutcome::Success(_, k) => {
                keys = Some(k);
                break;
            }
            LoginOutcome::Invalid => term.tell("That is not the account's password."),
            LoginOutcome::FailedAfterProof(e) | LoginOutcome::Unreadable(e) => {
                return Err(failed("setup", e))
            }
            other => {
                tracing::debug!("setup: the password step came to {:?}", other);
                return Err(
                    "The account's keys could not be opened. Nothing was changed. Run \
                     openalgo-server reset to start fresh with a new password."
                        .into(),
                );
            }
        }
    }
    let keys = keys.ok_or_else(gave_up)?;
    let (account, secret) = AuthService::enrollment_seed(ctx, name, &keys)
        .map_err(|e| failed("setup", e))?
        .ok_or_else(|| {
            failed(
                "setup",
                crate::error::AppError::Internal("no TOTP secret".into()),
            )
        })?;
    show_authenticator(term, &account, secret.expose());
    for _ in 0..TRIES {
        let code = term.line(CODE_PROMPT)?;
        match AuthService::enroll_totp_with(ctx, name, code.trim(), &keys) {
            Ok(true) => {
                return Ok(format!(
                    "Two-factor sign-in is set up for {}. Start the server and sign in with the \
                     password and a code from the authenticator app.",
                    name
                ))
            }
            Ok(false) => term.tell(WRONG_CODE),
            Err(e) => return Err(failed("setup", e)),
        }
    }
    Err(gave_up())
}

/// The prompt for an authenticator code.
const CODE_PROMPT: &str = "The 6-digit code the app shows: ";

const WRONG_CODE: &str = "That code is not right. Check that the app and the server show the \
same time, then enter the code the app shows now.";

/// A new authenticator for `account`: its secret shown as a QR code and as
/// text, and proven by a code the app then shows. Nothing is written.
fn enroll_new(ctx: &AppState, term: &mut dyn Terminal, account: &str) -> Result<Secret, String> {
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

/// Start the account of `data` fresh with a new password, as the
/// desktop's Start fresh does (`AuthService::start_fresh`): new keys; the
/// account, its settings and history kept; the broker keys, the API key
/// and two-factor sign-in set up again.
pub(super) fn start_fresh(data: &Path, term: &mut dyn Terminal) -> Result<String, String> {
    if !data.join("openalgo.db").exists() {
        return Err(format!(
            "There is no OpenAlgo data in {}. Check the folder, or create the account with \
             openalgo-server setup --data {}.",
            data.display(),
            data.display()
        ));
    }
    with_app(data, "reset", |ctx| {
        let Some(name) = AuthService::account_name(ctx).map_err(|e| failed("reset", e))? else {
            return Err(format!(
                "There is no account in {} yet. Create it with openalgo-server setup --data {}.",
                data.display(),
                data.display()
            ));
        };
        term.tell(&format!(
            "This starts OpenAlgo fresh in {} with a new password.\n\
             Kept: the account {}, its settings and its history.\n\
             Removed: the authenticator (a new one is set up now), the saved broker keys and \
             broker sessions, the API key, and the other saved secrets (Telegram, WhatsApp, AI \
             model keys), to be added again after you sign in. Every signed-in browser and \
             device is signed out.",
            data.display(),
            name
        ));
        let typed = term.line(&format!("Type {} to continue: ", CONFIRM_WORD))?;
        if typed.trim() != CONFIRM_WORD {
            return Err(format!(
                "Nothing was changed: {} was not typed.",
                CONFIRM_WORD
            ));
        }
        let password = new_password(term, "New password")?;
        if !SERVER_REQUIRES_TWO_FACTOR {
            AuthService::start_fresh(ctx, password.expose(), password.expose())
                .map_err(|e| failed("reset", e))?;
            return Ok(format!(
                "OpenAlgo started fresh with the new password. Start the server and sign in as \
                 {}, then add your broker keys and copy the new API key.",
                name
            ));
        }
        let account = {
            let conn = ctx.sqlite.conn().map_err(|e| failed("reset", e))?;
            crate::db::sqlite::user::find_first(&conn)
                .map_err(|e| failed("reset", e))?
                .and_then(|r| r.email)
                .unwrap_or_else(|| name.clone())
        };
        let secret = enroll_new(ctx, term, &account)?;
        AuthService::start_fresh_with_authenticator(ctx, password.expose(), secret.expose())
            .map_err(|e| failed("reset", e))?;
        Ok(format!(
            "OpenAlgo started fresh with the new password and the new authenticator. Start the \
             server and sign in as {} with a code from the app, then add your broker keys and \
             copy the new API key. Remove the old OpenAlgo entry from the authenticator app.",
            name
        ))
    })
}

/// A line from `term` that passes `check`, asked up to [`TRIES`] times.
fn ask(
    term: &mut dyn Terminal,
    prompt: &str,
    check: impl Fn(&str) -> Result<(), &'static str>,
) -> Result<String, String> {
    for _ in 0..TRIES {
        let v = term.line(prompt)?;
        match check(&v) {
            Ok(()) => return Ok(v.trim().to_string()),
            Err(why) => term.tell(why),
        }
    }
    Err(gave_up())
}

/// A password that passes the web's strength rules, typed twice the same.
fn new_password(term: &mut dyn Terminal, label: &str) -> Result<Secret, String> {
    term.tell(PASSWORD_RULES);
    for _ in 0..TRIES {
        let password = term.secret(&format!("{} (not shown): ", label))?;
        if let Err(why) = auth_service::validate_password_strength(password.expose()) {
            term.tell(&format!("{}.", why));
            continue;
        }
        let again = term.secret(&format!("{} again: ", label))?;
        match AuthService::check_new_password(password.expose(), again.expose()) {
            Ok(()) => return Ok(password),
            Err(e) => term.tell(&e.client_message()),
        }
    }
    Err(gave_up())
}

fn gave_up() -> String {
    "Nothing was changed. Run the command again when you have the answers ready.".into()
}

/// What failed, logged; the operator hears that nothing should be assumed.
fn failed(command: &str, e: crate::error::AppError) -> String {
    match e {
        crate::error::AppError::Validation(m) => format!("{} Nothing was changed.", m),
        other => {
            tracing::error!("openalgo-server {} failed: {}", command, other);
            format!(
                "openalgo-server {} could not finish. Check that the disk has free space and \
                 that this user may write to the data folder, then run it again.",
                command
            )
        }
    }
}

/// Run `work` with the app opened on `data` as the server opens it, the
/// folder locked and owned by this user; the app is closed after it.
fn with_app<T>(
    data: &Path,
    command: &str,
    work: impl FnOnce(&AppState) -> Result<T, String>,
) -> Result<T, String> {
    check_owner(data, command)?;
    let _lock = match DataFolderLock::acquire(data) {
        Ok(lock) => lock,
        Err(Refusal::InUse) => {
            return Err(format!(
                "An OpenAlgo server is running with the data folder {}. Stop it (for example \
                 sudo systemctl stop openalgo), run openalgo-server {} again, then start it.",
                data.display(),
                command
            ))
        }
        Err(other) => return Err(other.message()),
    };
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|e| format!("OpenAlgo could not start: {}", e))?;
    let ctx = runtime.block_on(async { super::settings::open(data) })?;
    let done = {
        let _in_runtime = runtime.enter();
        work(&ctx)
    };
    runtime.block_on(close(ctx));
    done
}

/// Close the app as the server does at a stop, and wait for its last
/// holder to let go (DuckDB keeps its file until then).
async fn close(ctx: Arc<AppState>) {
    ctx.shutdown().await;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while Arc::strong_count(&ctx) > 1 && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// The data folder belongs to the user running the command, or does not
/// exist yet: files written as another user (root) would lock the service
/// out of its own data.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn check_owner(data: &Path, command: &str) -> Result<(), String> {
    use std::os::unix::fs::MetadataExt;
    let Ok(meta) = std::fs::metadata(data) else {
        return Ok(());
    };
    // SAFETY: geteuid takes nothing and cannot fail.
    let me = unsafe { libc::geteuid() };
    if meta.uid() == me {
        return Ok(());
    }
    Err(format!(
        "The data folder {} belongs to another user. Run this as the user the OpenAlgo service \
         runs as, for example: sudo -u openalgo openalgo-server {} --data {}. Nothing was changed.",
        data.display(),
        command,
        data.display()
    ))
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn check_owner(_: &Path, _: &str) -> Result<(), String> {
    Ok(())
}

#[cfg(test)]
mod tests;
