//! `openalgo-server config`: the settings an installer writes before the
//! server starts, and shows. Only the public addresses traders reach the
//! server at (`host_server`, `websocket_url`, the in-app Server Settings
//! fields of the same names); never a secret. The server must be stopped:
//! the data folder's lock refuses a folder a running server has open, so
//! the two never write the settings at once.

use super::account::check_owner;
use super::cli::{ConfigChange, PublicAddress};
use super::{refuse, say};
use crate::config::{self, ServerConfig, ServerConfigUpdate};
use crate::db::upgrade::{DataFolderLock, OpenError, Refusal};
use crate::error::AppError;
use crate::state::AppState;
use std::path::Path;
use std::process::ExitCode;

pub(super) fn run(data: &Path, change: ConfigChange) -> ExitCode {
    match apply(data, change) {
        Ok(text) => say(&text),
        Err(message) => {
            refuse(&message);
            ExitCode::FAILURE
        }
    }
}

/// What `change` shows or did, or why it was refused.
pub(super) fn apply(data: &Path, change: ConfigChange) -> Result<String, String> {
    if let ConfigChange::Set { key, value } = &change {
        // Checked before the folder is opened: a refused value changes
        // nothing, not even a migration.
        check(*key, value)?;
    }
    check_owner(data, "config")?;
    let _lock = match DataFolderLock::acquire_or_refuse(data) {
        Ok(lock) => lock,
        Err(Refusal::InUse) => {
            return Err(format!(
                "An OpenAlgo server is running with the data folder {}. Stop it, then change the \
                 settings.",
                data.display()
            ))
        }
        Err(other) => return Err(other.message()),
    };
    // The app's background tasks start with the open, as in the server.
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|e| format!("OpenAlgo could not start: {}", e))?;
    runtime.block_on(async {
        let ctx = open(data)?;
        let done = match change {
            ConfigChange::Show => Ok(shown(&ctx.server_config())),
            ConfigChange::Set { key, value } => save(&ctx, key, &value),
        };
        ctx.shutdown().await;
        done
    })
}

/// The data folder opened as the server opens it (migrated if older).
pub(super) fn open(data: &Path) -> Result<std::sync::Arc<AppState>, String> {
    AppState::open_upgrading(
        data,
        crate::startup::server_open_options(),
        env!("CARGO_PKG_VERSION"),
    )
    .map_err(|e| match e {
        OpenError::Refused(r) => r.message(),
        OpenError::Open(e) => {
            tracing::error!("Could not open the data folder: {}", e);
            format!(
                "OpenAlgo could not open its data folder {}. Check that this user may write to it.",
                data.display()
            )
        }
    })
}

/// The address checks of the in-app Server Settings (CFG-01, CFG-02).
fn check(key: PublicAddress, value: &str) -> Result<(), String> {
    match key {
        PublicAddress::HostServer => config::check_addresses(Some(value), None),
        PublicAddress::WebsocketUrl => config::check_addresses(None, Some(value)),
    }
}

fn save(ctx: &AppState, key: PublicAddress, value: &str) -> Result<String, String> {
    let update = match key {
        PublicAddress::HostServer => ServerConfigUpdate {
            host_server: Some(value.to_string()),
            ..Default::default()
        },
        PublicAddress::WebsocketUrl => ServerConfigUpdate {
            websocket_url: Some(value.to_string()),
            ..Default::default()
        },
    };
    let saved = ctx
        .sqlite
        .conn()
        .and_then(|conn| config::save(&conn, &update))
        .and_then(|()| ctx.reload_config());
    match saved {
        Ok(c) => Ok(shown(&c)),
        Err(AppError::Validation(m)) => Err(m),
        Err(e) => {
            tracing::error!("Could not save {}: {}", key.name(), e);
            Err(format!("{} was not saved. Try again.", key.name()))
        }
    }
}

/// The settings as an installer or operator reads them. The listeners'
/// addresses are the command line's (`serve --http --ws`), not stored ones.
fn shown(c: &ServerConfig) -> String {
    let or_unset = |v: &Option<String>| v.clone().unwrap_or_else(|| "(not set)".into());
    format!(
        "host_server   {}\nwebsocket_url {}",
        or_unset(&c.host_server),
        or_unset(&c.websocket_url)
    )
}

#[cfg(test)]
mod tests;
