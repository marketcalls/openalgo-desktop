//! A device starts a sign-in (RFC 8628 section 3.1; web
//! `start_authorization`).

use super::{DeviceFlowError, INCOMPLETE, NOT_A_CLIENT, TOO_MANY_PENDING};
use crate::device_auth::network::Peer;
use crate::device_auth::{audit, catalogue, codes, settings, store};
use crate::state::AppState;
use serde_json::json;

/// What the device sent to `/oauth/device/code`, and from where.
pub struct StartRequest<'a> {
    pub client_id: Option<&'a str>,
    pub scope: Option<&'a str>,
    pub device_name: Option<&'a str>,
    pub peer: &'a Peer,
    /// The `Host` the device used (already checked by the server).
    pub host: &'a str,
    pub user_agent: Option<&'a str>,
}

/// What the device receives, minus the URLs the handler builds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthorizationStart {
    pub device_code: String,
    /// Shown as `XXXX-XXXX`.
    pub user_code: String,
    pub expires_in: i64,
    pub interval: i64,
}

/// Retries when a freshly drawn user code collides with a pending one.
const CODE_DRAWS: usize = 5;

const NOT_OFFERED: &str = "The app asked for a permission this server does not offer.";

fn first_chars(text: &str, n: usize) -> String {
    text.chars().take(n).collect()
}

/// Record a new sign-in request: the plain-HTTP rule, the client, the
/// scopes, retention, the caps (20 pending on the install, 3 from one
/// address, counted and inserted in one transaction), then digests only.
pub fn start_authorization(
    ctx: &AppState,
    r: &StartRequest<'_>,
) -> Result<AuthorizationStart, DeviceFlowError> {
    if let Some(why) = r.peer.plain_http_refusal() {
        return Err(DeviceFlowError::new("invalid_request", why));
    }
    let client_id = r.client_id.filter(|c| !c.is_empty());
    let Some(client_id) = client_id else {
        return Err(DeviceFlowError::new("invalid_request", INCOMPLETE));
    };
    let Some(client) = catalogue::client(client_id) else {
        return Err(DeviceFlowError::new("invalid_client", NOT_A_CLIENT));
    };
    let settings = settings::current(ctx);
    let scopes = catalogue::parse_requested(r.scope, client.default_scopes, &settings)
        .map_err(|_| DeviceFlowError::new("invalid_scope", NOT_OFFERED))?;
    if scopes.is_empty() {
        return Err(DeviceFlowError::new("invalid_scope", NOT_OFFERED));
    }
    let name = catalogue::clean_device_name(r.device_name, client);
    // Retention runs at preparation and on each new sign-in request.
    if let Err(e) = super::devices::purge_expired(ctx) {
        tracing::warn!(
            "Device sign-in: old sign-in requests could not be cleared: {}",
            e
        );
    }
    let now = ctx.now().timestamp();
    let scope_text = catalogue::scope_text(&scopes);
    let host = first_chars(r.host, 255);
    let user_agent = first_chars(r.user_agent.unwrap_or(""), 200);
    let failed = |e: crate::error::AppError| {
        super::lookup_failed(
            ctx,
            &e,
            "The server could not start the sign-in. Try again.",
        )
    };
    for _ in 0..CODE_DRAWS {
        let device_code = codes::new_device_code();
        let user_code = codes::new_user_code();
        let normalized = codes::normalize_user_code(&user_code).unwrap_or_default();
        let device_digest = codes::digest(ctx, &device_code).map_err(failed)?;
        let user_digest = codes::digest(ctx, &normalized).map_err(failed)?;
        let row = store::requests::NewRequest {
            device_code_digest: &device_digest,
            user_code_digest: &user_digest,
            client_id: client.client_id,
            device_name: &name,
            requested_scopes: &scope_text,
            interval_seconds: super::POLL_INTERVAL,
            request_ip: &r.peer.address,
            request_network: r.peer.network.as_str(),
            request_host: &host,
            user_agent: &user_agent,
            created_at: now,
            expires_at: now + super::DEVICE_CODE_TTL,
        };
        let id = match insert_within_caps(ctx, &row).map_err(failed)? {
            Inserted::Stored(id) => id,
            Inserted::Collision => continue,
            Inserted::Full => return Err(DeviceFlowError::busy(TOO_MANY_PENDING)),
        };
        audit::audit(
            ctx,
            "request.created",
            Some(&r.peer.address),
            audit::fields([
                ("request_id", json!(id)),
                ("client_id", json!(client.client_id)),
                ("device_name", json!(name)),
                ("host", json!(host)),
                ("network", json!(r.peer.network.as_str())),
                (
                    "scopes_requested",
                    json!(scopes.iter().map(|s| s.as_str()).collect::<Vec<_>>()),
                ),
            ]),
        );
        return Ok(AuthorizationStart {
            device_code,
            user_code,
            expires_in: super::DEVICE_CODE_TTL,
            interval: super::POLL_INTERVAL,
        });
    }
    tracing::error!("Could not draw a free device sign-in code");
    Err(DeviceFlowError::busy(TOO_MANY_PENDING))
}

/// What [`insert_within_caps`] did.
enum Inserted {
    Stored(i64),
    /// A pending request already has this user code: draw again.
    Collision,
    /// A cap is reached (20 pending on the install, 3 from the address).
    Full,
}

/// The caps and the insert, in one transaction, so parallel requests
/// cannot all pass the count.
fn insert_within_caps(
    ctx: &AppState,
    row: &store::requests::NewRequest<'_>,
) -> crate::error::Result<Inserted> {
    let conn = ctx.sqlite.conn()?;
    let tx = crate::db::sqlite::write_transaction(&conn)?;
    let (install, address) = store::requests::pending_counts(&tx, row.created_at, row.request_ip)?;
    if install >= super::MAX_PENDING_INSTALL || address >= super::MAX_PENDING_PER_ADDRESS {
        return Ok(Inserted::Full);
    }
    let Some(id) = store::requests::insert(&tx, row)? else {
        return Ok(Inserted::Collision);
    };
    tx.commit()?;
    Ok(Inserted::Stored(id))
}

#[cfg(test)]
mod tests;
