//! Signing devices out (web `sign_out`, `sign_out_all`,
//! `sign_out_by_refresh`), and what follows every sign-out.
//!
//! The order is the web's (I-5): commit, then invalidate the grant cache,
//! then tell the open device sockets (`DeviceAuth::announce`), then audit.
//! A cache filled by a read that overlapped the commit is never stored
//! (`TtlCache` generations), so no request after the commit sees the
//! device signed in.

use crate::device_auth::service::CredentialWindow;
use crate::device_auth::{audit, codes, signing_key, store};
use crate::error::Result;
use crate::state::AppState;
use serde_json::json;

/// What follows a commit that signed devices out: the cache, the sockets,
/// the audit lines. `devices` are their public ids.
pub(crate) fn after_signed_out(ctx: &AppState, devices: &[String], reason: &str) {
    if devices.is_empty() {
        return;
    }
    for id in devices {
        ctx.device_auth.grants.invalidate(id);
    }
    ctx.device_auth.announce();
    for id in devices {
        audit::warn(
            ctx,
            "device.signed_out",
            None,
            audit::fields([("device_id", json!(id)), ("reason", json!(reason))]),
        );
    }
}

/// Sign one device out: the device and every refresh token of it, in one
/// transaction. True when this call signed a live device out. Blocking.
pub fn sign_out(ctx: &AppState, public_id: &str, reason: &str) -> Result<bool> {
    if public_id.is_empty() {
        return Ok(false);
    }
    let now = ctx.now().timestamp();
    let won = {
        let conn = ctx.sqlite.conn()?;
        let tx = crate::db::sqlite::write_transaction(&conn)?;
        let Some(grant) = store::grants::by_public_id(&tx, public_id)? else {
            return Ok(false);
        };
        let won = store::grants::revoke(&tx, grant.id, now, &first(reason, 32))?;
        tx.commit()?;
        won
    };
    if won {
        after_signed_out(ctx, &[public_id.to_string()], reason);
    }
    Ok(won)
}

fn first(text: &str, n: usize) -> String {
    text.chars().take(n).collect()
}

/// What "Sign out all devices" did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SignedOutAll {
    pub signed_out: usize,
    pub signing_key_replaced: bool,
}

/// Sign every device of `username` out, and refuse every sign-in request
/// not collected yet (web `sign_out_all`), in one transaction; then, when
/// asked, replace the signing key at once (M-9), which ends every access
/// token already issued. Blocking.
pub fn sign_out_all(
    ctx: &AppState,
    username: &str,
    reason: &str,
    replace_signing_key: bool,
) -> Result<SignedOutAll> {
    let now = ctx.now().timestamp();
    let reason = first(reason, 32);
    let ended = {
        let conn = ctx.sqlite.conn()?;
        let tx = crate::db::sqlite::write_transaction(&conn)?;
        let ended = store::grants::sign_out_all_in(&tx, Some(username), &reason, now)?;
        tx.commit()?;
        ended
    };
    // Every entry, not only these: a device created meanwhile is covered.
    ctx.device_auth.grants.clear();
    after_requests_denied(ctx, &ended.requests, &reason);
    after_signed_out(ctx, &ended.devices, &reason);
    let mut out = SignedOutAll {
        signed_out: ended.devices.len(),
        signing_key_replaced: false,
    };
    if replace_signing_key {
        signing_key::replace_now(ctx)?;
        audit::warn(
            ctx,
            "signing_key.replaced",
            None,
            audit::fields([("by", json!(username))]),
        );
        out.signing_key_replaced = true;
    }
    Ok(out)
}

pub(crate) fn after_requests_denied(ctx: &AppState, requests: &[i64], reason: &str) {
    for id in requests {
        audit::audit(
            ctx,
            "request.denied",
            None,
            audit::fields([("request_id", json!(id)), ("reason", json!(reason))]),
        );
    }
}

/// What an RFC 7009 revocation did (`POST /oauth/device/revoke`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Revoked {
    /// A refresh token of that client: its device is signed out (or was).
    Known,
    /// Not a refresh token this server issued: the handler counts a failure
    /// on the caller's budget.
    Unknown,
    /// Nothing to look up (empty or too long), or the lookup failed
    /// (logged): nothing counted, nothing changed.
    Ignored,
    /// OpenAlgo is locked: the digest cannot be computed (404
    /// `server_not_ready`).
    Locked,
    /// A known token whose own request window is spent: nothing changed
    /// (429; the app tries again).
    Busy,
}

/// The app's own sign-out with its refresh token (web
/// `sign_out_by_refresh`): signs that device out, whether the token is the
/// current one or already rotated. A known token is charged to its own
/// request window (`admit`, kind `revoke`) only once it was found, so
/// strangers sharing the caller's address can never spend it. Never fails
/// its caller. Blocking.
pub fn sign_out_by_refresh(
    ctx: &AppState,
    refresh_token: &str,
    client_id: &str,
    admit: &mut dyn FnMut(CredentialWindow<'_>) -> bool,
) -> Revoked {
    if refresh_token.is_empty() || refresh_token.len() > codes::MAX_PRESENTED_LENGTH {
        return Revoked::Ignored;
    }
    let digest = match codes::digest(ctx, refresh_token) {
        Ok(d) => d,
        Err(crate::error::AppError::Locked) => return Revoked::Locked,
        Err(e) => {
            tracing::error!("Could not check a device's sign-out request: {}", e);
            return Revoked::Ignored;
        }
    };
    let found = ctx.sqlite.conn().and_then(|c| {
        let Some(token) = store::refresh_tokens::by_digest(&c, &digest)? else {
            return Ok(None);
        };
        Ok(Some(store::grants::by_id(&c, token.grant_id)?))
    });
    let grant = match found {
        Ok(None) => return Revoked::Unknown,
        Ok(Some(g)) => g,
        Err(e) => {
            tracing::error!(
                "Could not sign a device out from its revocation request: {}",
                e
            );
            return Revoked::Ignored;
        }
    };
    // Found: charged to this token's own window, nobody else's.
    let window = CredentialWindow {
        kind: "revoke",
        digest: &digest,
    };
    if !admit(window) {
        return Revoked::Busy;
    }
    if let Some(g) = grant.filter(|g| g.client_id == client_id) {
        if let Err(e) = sign_out(ctx, &g.public_id, "device_signed_out") {
            tracing::error!(
                "Could not sign a device out from its revocation request: {}",
                e
            );
        }
    }
    Revoked::Known
}

/// A password change's part, inside its transaction (design revision R4
/// M3): every device signed out `password_changed`, every request not yet
/// collected denied. One account per install, so every device.
pub(crate) fn password_changed_in(
    ctx: &AppState,
    conn: &rusqlite::Connection,
) -> Result<store::grants::SignedOutAll> {
    store::grants::sign_out_all_in(conn, None, "password_changed", ctx.now().timestamp())
}

/// After a password change, a fresh start or an account reset committed:
/// the caches, the sockets, the audit lines.
pub(crate) fn after_account_event(
    ctx: &AppState,
    ended: &store::grants::SignedOutAll,
    reason: &str,
) {
    ctx.device_auth.grants.clear();
    after_requests_denied(ctx, &ended.requests, reason);
    after_signed_out(ctx, &ended.devices, reason);
    ctx.device_auth.announce();
}

/// The devices not signed out now, read before a fresh start or an account
/// reset ends them, for the audit lines after the commit. A read that
/// failed is logged and lists none (the event still ends them all).
pub(crate) fn signed_in_now(ctx: &AppState) -> store::grants::SignedOutAll {
    let read = ctx
        .sqlite
        .conn()
        .and_then(|c| store::grants::not_signed_out(&c));
    match read {
        Ok(devices) => store::grants::SignedOutAll {
            requests: Vec::new(),
            devices,
        },
        Err(e) => {
            tracing::warn!(
                "Could not list the signed-in devices before signing them out: {}",
                e
            );
            Default::default()
        }
    }
}
