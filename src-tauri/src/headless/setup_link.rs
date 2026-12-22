//! `openalgo-server setup-link --data <folder> [--site <address>]`: the
//! one-time link that creates the account in the browser
//! (`services::setup_link`, docs/server-build.md W6). From then until the
//! account exists, the instance's setup page asks for the link (the link's
//! record is the mode). Installers run with `--setup-link` issue it before
//! the site goes live and print it at the end; `sudo openalgo-ctl
//! setup-link` turns it on later, or prints a new one.
//!
//! It runs whether the server runs or not: it takes no folder lock and
//! opens no app, only reads whether an account exists and writes the
//! link's hash, which the server reads at every check. The link itself is
//! printed once, on standard output, and kept nowhere.
//!
//! An account that already exists exits with [`ACCOUNT_EXISTS`], which the
//! installers read instead of the text: a container runtime's own messages
//! share standard error, so no text decides whether an instance may start.

use super::account::{check_owner, finish};
use crate::services::setup_link;
use std::path::Path;
use std::process::ExitCode;

/// Exit code of `setup-link` when the account already exists.
const ACCOUNT_EXISTS: u8 = 3;

/// Why no link was made.
#[derive(Debug)]
enum Refusal {
    AccountExists,
    Other(String),
}

impl From<String> for Refusal {
    fn from(text: String) -> Self {
        Refusal::Other(text)
    }
}

pub(super) fn run(data: &Path, site: Option<&str>) -> ExitCode {
    match issue(data, site) {
        Ok(text) => finish(Ok(text)),
        Err(Refusal::Other(text)) => finish(Err(text)),
        Err(Refusal::AccountExists) => {
            super::refuse(
                "The account already exists, so no setup link was made: sign in instead. For a \
                 forgotten password, run sudo openalgo-ctl reset.",
            );
            ExitCode::from(ACCOUNT_EXISTS)
        }
    }
}

fn issue(data: &Path, site: Option<&str>) -> Result<String, Refusal> {
    if !data.is_dir() {
        return Err(Refusal::Other(format!(
            "There is no data folder {}. Check the folder (the installers make it).",
            data.display()
        )));
    }
    check_owner(data, "setup-link")?;
    match setup_link::account_exists(data) {
        Ok(false) => {}
        Ok(true) => {
            setup_link::forget(data);
            return Err(Refusal::AccountExists);
        }
        Err(e) => {
            tracing::error!("setup-link could not read the account: {}", e);
            return Err(Refusal::Other(
                "OpenAlgo could not read whether the account exists. Check that this user may \
                 read the data folder, then run it again."
                    .into(),
            ));
        }
    }
    let token = setup_link::issue(data, chrono::Utc::now()).map_err(|e| {
        tracing::error!("setup-link could not be written: {}", e);
        Refusal::Other(
            "The setup link could not be saved. Check that the disk has free space and that \
             this user may write to the data folder, then run it again."
                .to_string(),
        )
    })?;
    let site = site.unwrap_or("https://<your domain>");
    Ok(format!(
        "Open this link in your browser to create your OpenAlgo account:\n\n  {}/setup#{}\n\n\
         Until the account exists, the setup page asks for this link. It works once, until \
         the account exists, for {} days. A new link (sudo openalgo-ctl setup-link) replaces \
         this one. Keep it to yourself: whoever opens it first creates the account.",
        site,
        token.expose(),
        setup_link::VALID_FOR_DAYS
    ))
}

#[cfg(test)]
mod tests;
