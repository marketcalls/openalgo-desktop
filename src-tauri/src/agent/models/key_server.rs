//! Which server a provider's shared key belongs to (desktop only).
//!
//! One saved key serves every model of a provider. That is right for a
//! provider with one address. Ollama and OpenAI-compatible models go to
//! addresses the trader enters, so a second server got the first one's key.
//! For those kinds `ag_secret.server` holds the server the shared key was
//! entered for, and the key answers for the models at that server only. A
//! model at another server has a key of its own, or goes without one.

use super::secrets::{model_secret_name, provider_secret_name};
use crate::agent::mcp::address::same_server;
use crate::agent::providers::base_url::{host_class, HostClass};
use crate::agent::providers::BASE_URL_KINDS;
use crate::db::sqlite::migrations::{add_column, column_exists};
use crate::error::Result;
use rusqlite::{params, Connection};
use url::Url;

/// An address's server as it is stored and shown: scheme, host and port.
/// None for an address that is not one of a web server.
pub fn server_of(address: &str) -> Option<String> {
    let url = Url::parse(address).ok()?;
    matches!(url.scheme(), "http" | "https").then(|| url.origin().ascii_serialization())
}

/// Record the server a shared key was entered for, in the transaction that
/// stores the key.
pub fn bind(conn: &Connection, kind: &str, address: &str) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE ag_secret SET server = ?1 WHERE name = ?2",
        params![server_of(address), provider_secret_name(kind)],
    )?;
    Ok(())
}

/// A model of `kind` other than `model_id` that uses the shared key at
/// another server than `address`: its name, and that server. A new shared
/// key would take its key away.
pub fn used_elsewhere(
    conn: &Connection,
    kind: &str,
    model_id: i64,
    address: &str,
) -> rusqlite::Result<Option<(String, String)>> {
    let mut stmt = conn.prepare(
        "SELECT m.display_name, m.base_url, s.server
           FROM ag_provider_model m JOIN ag_secret s ON s.name = ?1
          WHERE m.provider_kind = ?2 AND m.id <> ?3 AND m.base_url IS NOT NULL
            AND s.server IS NOT NULL
            AND NOT EXISTS (SELECT 1 FROM ag_secret o WHERE o.name = 'model:' || m.id)
          ORDER BY m.id",
    )?;
    let found = stmt
        .query_map(params![provider_secret_name(kind), kind, model_id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?
        .collect::<rusqlite::Result<Vec<(String, String, String)>>>()?;
    Ok(found
        .into_iter()
        .find(|(_, at, server)| same_server(at, server) && !same_server(server, address))
        .map(|(name, _, server)| (name, server)))
}

/// Migration `124_agent_key_servers`. A shared key saved before belongs to
/// the one server all models of its kind are at. When they are at several,
/// nothing is guessed: the key is kept but sent nowhere, and each model
/// that used it asks for its key (`key_asked`) before its next request. A
/// model on this computer goes on without a key, as a local server needs
/// none.
pub fn migrate(conn: &Connection) -> Result<()> {
    if column_exists(conn, "ag_secret", "server")?
        && column_exists(conn, "ag_provider_model", "key_asked")?
    {
        return Ok(());
    }
    add_column(conn, "ag_secret", "server", "TEXT")?;
    add_column(
        conn,
        "ag_provider_model",
        "key_asked",
        "INTEGER NOT NULL DEFAULT 0",
    )?;
    for kind in BASE_URL_KINDS {
        settle(conn, kind)?;
    }
    Ok(())
}

fn has_key(conn: &Connection, name: &str) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM ag_secret WHERE name = ?1 AND ciphertext <> '')",
        params![name],
        |r| r.get(0),
    )
}

fn settle(conn: &Connection, kind: &str) -> Result<()> {
    if !has_key(conn, &provider_secret_name(kind))? {
        return Ok(());
    }
    let models = conn
        .prepare("SELECT id, base_url FROM ag_provider_model WHERE provider_kind = ?1")?
        .query_map(params![kind], |r| {
            Ok((
                r.get(0)?,
                r.get::<_, Option<String>>(1)?.unwrap_or_default(),
            ))
        })?
        .collect::<rusqlite::Result<Vec<(i64, String)>>>()?;
    let Some((_, first)) = models.first() else {
        return Ok(());
    };
    if models
        .iter()
        .all(|(_, address)| same_server(first, address))
    {
        bind(conn, kind, first)?;
        return Ok(());
    }
    for (id, address) in &models {
        if on_this_computer(address) || has_key(conn, &model_secret_name(*id))? {
            continue;
        }
        conn.execute(
            "UPDATE ag_provider_model SET key_asked = 1 WHERE id = ?1",
            params![id],
        )?;
    }
    Ok(())
}

fn on_this_computer(address: &str) -> bool {
    Url::parse(address)
        .ok()
        .and_then(|url| host_class(&url))
        .is_some_and(|class| class == HostClass::Loopback)
}

#[cfg(test)]
mod tests;
