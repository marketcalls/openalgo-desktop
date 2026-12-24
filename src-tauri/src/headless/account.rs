//! `openalgo-server setup` and `openalgo-server reset`: the account on the
//! server's command line (docs/server-build.md, W6). On a live site the
//! trader usually creates it in the browser instead, on the setup page
//! (with the one-time setup link where the instance asks for one,
//! `setup-link`); `setup` is the terminal's way, and the scripted
//! installs' (`--user`, `--email`, `--password-stdin`).
//!
//! Both run with the server stopped (the data folder's lock refuses a
//! folder a running server has open), as the user that owns the data
//! folder (the service's user), so every file keeps its owner and its
//! owner-only mode (`security::fsperm`). Answers come from the terminal
//! only, passwords without echo ([`super::terminal`]), except a scripted
//! setup's password, read once from standard input.
//!
//! Two-factor sign-in is off unless the trader says yes (maintainer,
//! 2026-12-21): `setup` and `reset` ask, default no, and a yes shows a new
//! authenticator's QR code here and changes nothing until a code from it
//! is right ([`super::two_factor`]). `setup` on an account without it
//! offers it the same way.

use super::terminal::{Terminal, Tty};
use super::two_factor::{enroll_new, offer, turn_on};
use super::{refuse, say};
use crate::db::upgrade::{DataFolderLock, Refusal};
use crate::security::Secret;
use crate::services::auth_service::{self, AuthService};
use crate::services::setup_link;
use crate::state::AppState;
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

/// Tries at each question before the command gives up.
pub(super) const TRIES: usize = 3;

/// The word `reset` asks to be typed.
pub(super) const CONFIRM_WORD: &str = "RESET";

const PASSWORD_RULES: &str = "The password needs at least 8 characters, with an uppercase \
letter, a lowercase letter, a number and one of !@#$%^&*.";

/// `openalgo-server setup --data <folder> [--user .. --email .. --password-stdin]`.
pub(super) fn setup(data: &Path, scripted: Option<super::cli::ScriptedAccount>) -> ExitCode {
    match scripted {
        None => finish(Tty::open("setup").and_then(|mut t| create(data, &mut t))),
        Some(account) => finish(
            super::terminal::password_from_stdin()
                .and_then(|password| create_scripted(data, &account, &password)),
        ),
    }
}

/// `openalgo-server reset --data <folder>`.
pub(super) fn reset(data: &Path) -> ExitCode {
    finish(Tty::open("reset").and_then(|mut t| start_fresh(data, &mut t)))
}

pub(super) fn finish(done: Result<String, String>) -> ExitCode {
    match done {
        Ok(text) => say(&text),
        Err(text) => {
            refuse(&text);
            ExitCode::FAILURE
        }
    }
}

/// What `setup` says about an account that is already there.
fn already_there(data: &Path) -> String {
    format!(
        "An account already exists in {}. Nothing was changed. To set a new password, run \
         openalgo-server reset --data {}.",
        data.display(),
        data.display()
    )
}

/// Create the account of `data`, asking `term` for it and whether to turn
/// on two-factor sign-in; or offer two-factor sign-in to an account that
/// has none.
pub(super) fn create(data: &Path, term: &mut dyn Terminal) -> Result<String, String> {
    with_app(data, "setup", |ctx| {
        if !AuthService::needs_setup(ctx).map_err(|e| failed("setup", e))? {
            let account = {
                let conn = ctx.sqlite.conn().map_err(|e| failed("setup", e))?;
                crate::db::sqlite::user::find_first(&conn).map_err(|e| failed("setup", e))?
            };
            setup_link::forget(data);
            return match account {
                Some(row) if !row.totp_enabled => {
                    term.tell(&format!(
                        "The account {} already exists, without two-factor sign-in.",
                        row.username
                    ));
                    if offer(term)? {
                        turn_on(ctx, term, &row.username)
                    } else {
                        Err(already_there(data))
                    }
                }
                _ => Err(already_there(data)),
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
        if !offer(term)? {
            AuthService::setup(ctx, &username, &email, password.expose())
                .map_err(|e| failed("setup", e))?;
            setup_link::forget(data);
            return Ok(format!(
                "The account {} was created. Start the server, open its page and sign in. \
                 Two-factor sign-in is off; turn it on any time on Profile, TOTP tab.",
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
        setup_link::forget(data);
        Ok(format!(
            "The account {} was created with two-factor sign-in. Start the server, open its page \
             and sign in with the password and a code from the authenticator app.",
            username.trim()
        ))
    })
}

/// A scripted setup: the account from the flags and `password`, two-factor
/// sign-in off, nothing asked. An account already there is left as it is
/// and the command succeeds, so an installer run again changes nothing.
pub(super) fn create_scripted(
    data: &Path,
    account: &super::cli::ScriptedAccount,
    password: &Secret,
) -> Result<String, String> {
    with_app(data, "setup", |ctx| {
        if !AuthService::needs_setup(ctx).map_err(|e| failed("setup", e))? {
            setup_link::forget(data);
            return Ok(format!(
                "An account already exists in {}. Nothing was changed.",
                data.display()
            ));
        }
        AuthService::check_new_password(password.expose(), password.expose())
            .map_err(|e| failed("setup", e))?;
        AuthService::setup(ctx, &account.username, &account.email, password.expose())
            .map_err(|e| failed("setup", e))?;
        setup_link::forget(data);
        Ok(format!(
            "The account {} was created. Sign in with its password; two-factor sign-in is off \
             (turn it on any time on Profile, TOTP tab).",
            account.username.trim()
        ))
    })
}

/// Start the account of `data` fresh with a new password, as the
/// desktop's Start fresh does (`AuthService::start_fresh`): new keys; the
/// account, its settings and history kept; the broker keys, the API key
/// and two-factor sign-in set up again (asked, default no).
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
             Removed: two-factor sign-in (asked again below), the saved broker keys and broker \
             sessions, the API key, and the other saved secrets (Flow webhooks, Telegram, \
             WhatsApp, Slack, Discord, AI model keys), to be added again after you sign in. Every signed-in browser and device is \
             signed out.",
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
        if !offer(term)? {
            AuthService::start_fresh(ctx, password.expose(), password.expose())
                .map_err(|e| failed("reset", e))?;
            return Ok(format!(
                "OpenAlgo started fresh with the new password. Start the server and sign in as \
                 {}, then add your broker keys and copy the new API key. Two-factor sign-in is \
                 off; turn it on any time on Profile, TOTP tab.",
                name
            ));
        }
        let account = AuthService::authenticator_label(ctx, &name)
            .map_err(|e| failed("reset", e))?
            .unwrap_or_else(|| name.clone());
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

pub(super) fn gave_up() -> String {
    "Nothing was changed. Run the command again when you have the answers ready.".into()
}

/// What failed, logged; the operator hears that nothing should be assumed.
pub(super) fn failed(command: &str, e: crate::error::AppError) -> String {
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
pub(super) fn with_app<T>(
    data: &Path,
    command: &str,
    work: impl FnOnce(&AppState) -> Result<T, String>,
) -> Result<T, String> {
    check_owner(data, command)?;
    let _lock = match DataFolderLock::acquire_or_refuse(data) {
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
pub(super) fn check_owner(data: &Path, command: &str) -> Result<(), String> {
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
pub(super) fn check_owner(_: &Path, _: &str) -> Result<(), String> {
    Ok(())
}

#[cfg(test)]
pub(super) mod tests;
