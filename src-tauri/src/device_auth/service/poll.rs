//! The device's side: polling with its device code until the request is
//! decided, and collecting its tokens once (RFC 8628 section 3.4; web
//! `poll`, `_redeem`, `_create_grant`).

use super::{CredentialWindow, DeviceFlowError, TokenResponse};
use crate::device_auth::network::Peer;
use crate::device_auth::store::{self, requests::RequestRow};
use crate::device_auth::{audit, catalogue, codes, tokens};
use crate::error::{AppError, Result};
use crate::state::AppState;
use rusqlite::Connection;
use serde_json::json;

const INCOMPLETE: &str = "The sign-in request is incomplete.";
const NOT_VALID: &str = "This sign-in is no longer valid. Start again.";
const DENIED: &str = concat!("The sign-in was denied on ", crate::product_name!(), ".");
const EXPIRED: &str = "The sign-in code expired. Start again.";
const PENDING: &str = "Waiting for approval.";
const SLOW_DOWN: &str = "Polling too often; wait longer between checks.";
const COULD_NOT_FINISH: &str = "The server could not finish the sign-in. Try again.";

fn invalid_grant() -> DeviceFlowError {
    DeviceFlowError::new("invalid_grant", NOT_VALID)
}

/// The device-code grant. `admit` charges a known device code's own window
/// (20 a minute) after it was found; an unknown code is answered
/// `invalid_grant` with `unknown_credential`, for the handler to count on
/// the caller's failure budget. Blocking.
pub fn poll(
    ctx: &AppState,
    device_code: &str,
    client_id: &str,
    peer: &Peer,
    admit: &mut dyn FnMut(CredentialWindow<'_>) -> bool,
) -> std::result::Result<TokenResponse, DeviceFlowError> {
    if device_code.is_empty() || device_code.len() > codes::MAX_PRESENTED_LENGTH {
        return Err(DeviceFlowError::new("invalid_request", INCOMPLETE));
    }
    let failed = |e: AppError| super::lookup_failed(ctx, &e, COULD_NOT_FINISH);
    let digest = codes::digest(ctx, device_code).map_err(failed)?;
    let row = ctx
        .sqlite
        .conn()
        .and_then(|c| store::requests::by_device_code(&c, &digest))
        .map_err(failed)?;
    let Some(row) = row else {
        let mut e = invalid_grant();
        e.unknown_credential = true;
        return Err(e);
    };
    if !admit(CredentialWindow {
        kind: "device_code",
        digest: &digest,
    }) {
        return Err(DeviceFlowError::busy(super::TOO_MANY_REQUESTS));
    }
    if row.client_id != client_id || row.status == store::requests::CONSUMED {
        return Err(invalid_grant());
    }
    if let Some(interval) = record_poll(ctx, &row).map_err(failed)? {
        let mut e = DeviceFlowError::new("slow_down", SLOW_DOWN);
        e.interval = Some(interval);
        return Err(e);
    }
    let now = ctx.now().timestamp();
    match row.status.as_str() {
        store::requests::DENIED => Err(DeviceFlowError::new("access_denied", DENIED)),
        _ if row.expires_at <= now || row.status == store::requests::EXPIRED => {
            Err(DeviceFlowError::new("expired_token", EXPIRED))
        }
        store::requests::PENDING => Err(DeviceFlowError::new("authorization_pending", PENDING)),
        store::requests::APPROVED => redeem(ctx, row.id, peer),
        _ => Err(invalid_grant()),
    }
}

/// Every poll writes `last_poll_at`; one sooner than the interval after the
/// last is `slow_down`: the interval grows by 5 s, to at most 60, and the
/// new interval is returned.
fn record_poll(ctx: &AppState, row: &RequestRow) -> Result<Option<i64>> {
    let now = ctx.now().timestamp();
    // The web's `row.interval_seconds or POLL_INTERVAL`: only a missing (0)
    // interval falls back.
    let interval = if row.interval_seconds != 0 {
        row.interval_seconds
    } else {
        super::POLL_INTERVAL
    };
    let too_soon = row.last_poll_at.is_some_and(|last| now - last < interval);
    let new_interval =
        too_soon.then(|| (interval + super::SLOW_DOWN_STEP).min(super::MAX_POLL_INTERVAL));
    let conn = ctx.sqlite.conn()?;
    store::requests::record_poll(&conn, row.id, now, new_interval)?;
    Ok(new_interval)
}

/// A device just created, with what its audit line names.
struct Created {
    response: TokenResponse,
    jti: String,
    client_id: String,
}

/// Claim an approved request once and create its device, in one commit:
/// `approved -> consumed` (one winner; a loser gets `invalid_grant`), the
/// device, its first refresh token, its first access token.
fn redeem(
    ctx: &AppState,
    request_id: i64,
    peer: &Peer,
) -> std::result::Result<TokenResponse, DeviceFlowError> {
    // The signing key first, outside the transaction: making one writes
    // its own row, which would wait on this transaction's lock.
    super::signing_key_ready(ctx, COULD_NOT_FINISH)?;
    let created = (|| -> Result<Option<Created>> {
        let conn = ctx.sqlite.conn()?;
        let tx = crate::db::sqlite::write_transaction(&conn)?;
        let now = ctx.now().timestamp();
        let won = store::claim(
            &tx,
            store::requests::TABLE,
            request_id,
            &[("status", Some(&store::requests::APPROVED))],
            &[
                ("status", &store::requests::CONSUMED),
                ("consumed_at", &now),
            ],
        )?;
        if !won {
            return Ok(None);
        }
        let Some(row) = store::requests::by_id(&tx, request_id)? else {
            return Ok(None);
        };
        let made = create_grant(ctx, &tx, &row, now)?;
        tx.commit()?;
        Ok(Some(made))
    })();
    let Created {
        response,
        jti,
        client_id,
    } = match created {
        Ok(Some(made)) => made,
        Ok(None) => return Err(invalid_grant()),
        Err(AppError::Locked) => return Err(DeviceFlowError::not_ready(super::NotReady::Locked)),
        Err(e) => {
            tracing::error!("Could not finish a device sign-in: {}", e);
            return Err(DeviceFlowError::server_error(COULD_NOT_FINISH));
        }
    };
    audit::audit(
        ctx,
        "token.issued",
        Some(&peer.address),
        audit::fields([
            ("device_id", json!(response.device_id)),
            ("client_id", json!(client_id)),
            (
                "scopes",
                json!(response.scope.split_whitespace().collect::<Vec<_>>()),
            ),
            ("jti", json!(jti)),
        ]),
    );
    Ok(response)
}

/// The device for a just-claimed request (inside the caller's
/// transaction): Trading gives it an absolute life of 90 days; the first
/// refresh token lives 30 days, never past that.
fn create_grant(ctx: &AppState, tx: &Connection, row: &RequestRow, now: i64) -> Result<Created> {
    let scopes = catalogue::scopes_of_text(row.granted_scopes.as_deref().unwrap_or(""));
    let absolute = scopes
        .contains(&catalogue::Scope::WriteOrders)
        .then_some(now + super::TRADING_GRANT_LIFETIME);
    let expires_at = absolute.map_or(now + super::REFRESH_TTL, |end| {
        end.min(now + super::REFRESH_TTL)
    });
    let public_id = codes::new_public_id();
    let username = row
        .approved_by
        .as_deref()
        .ok_or_else(|| AppError::Internal("an approved request without its approver".into()))?;
    let scope_text = catalogue::scope_text(&scopes);
    let grant_id = store::grants::insert(
        tx,
        &store::grants::NewGrant {
            public_id: &public_id,
            username,
            client_id: &row.client_id,
            device_name: &row.device_name,
            scopes: &scope_text,
            created_at: now,
            approved_ip: row.approver_ip.as_deref(),
            approved_network: row.approver_network.as_deref(),
            requested_ip: row.request_ip.as_deref(),
            requested_network: row.request_network.as_deref(),
            absolute_expires_at: absolute,
            expires_at,
        },
    )?;
    let refresh_token = codes::new_refresh_token();
    let digest = codes::digest(ctx, &refresh_token)?;
    store::refresh_tokens::insert(tx, grant_id, &digest, None, now, expires_at)?;
    store::requests::set_grant(tx, row.id, grant_id)?;
    let issued = tokens::issue(
        ctx,
        &tokens::TokenFor {
            username,
            client_id: &row.client_id,
            device_id: &public_id,
            scope: &scope_text,
            not_after: absolute,
        },
    )?;
    Ok(Created {
        response: TokenResponse {
            access_token: issued.token,
            token_type: "Bearer",
            expires_in: issued.expires_in,
            refresh_token,
            scope: scope_text,
            device_id: public_id,
        },
        jti: issued.jti,
        client_id: row.client_id.clone(),
    })
}
