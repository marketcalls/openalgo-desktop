//! The refresh grant, rotating the refresh token every time (RFC 6749
//! section 6; web `refresh`, `_rotate`, `_reuse_detected`).
//!
//! A used refresh token is kept (`rotated`), so presenting it again is
//! caught: within 60 seconds, once, by the same client while its successor
//! is unused, it gets a fresh successor (a phone that lost the answer, M-4);
//! anything else is reuse, and the device is signed out. The decision and
//! the rotation are one `BEGIN IMMEDIATE` transaction, so two refreshes of
//! one token are decided one after the other on what the first wrote.

use super::{CredentialWindow, DeviceFlowError, TokenResponse, NO_LONGER_VALID};
use crate::device_auth::network::Peer;
use crate::device_auth::store::{self, grants::GrantRow, refresh_tokens::TokenRow};
use crate::device_auth::{audit, catalogue, codes, tokens};
use crate::error::{AppError, Result};
use crate::state::AppState;
use rusqlite::Transaction;
use serde_json::json;

const INCOMPLETE: &str = "The sign-in refresh is incomplete.";
const TRADING_ENDED: &str = concat!(
    "This device's Trading period ended. Approve it again on ",
    crate::product_name!(),
    "."
);
const ONLY_NARROW: &str = "A refresh can only keep or narrow permissions.";
const COULD_NOT_REFRESH: &str = "The server could not refresh the sign-in. Try again.";

/// What the device sent with `grant_type=refresh_token`.
pub struct Refresh<'a> {
    pub refresh_token: &'a str,
    pub client_id: &'a str,
    /// Optional: keep or narrow the permissions.
    pub scope: Option<&'a str>,
}

fn no_longer_valid() -> DeviceFlowError {
    DeviceFlowError::new("invalid_grant", NO_LONGER_VALID)
}

/// What the transaction decided.
enum Outcome {
    Rotated(Rotation),
    Refused(DeviceFlowError),
    /// Past its Trading period: signed out `trading_period_ended`.
    TradingEnded(String),
    /// A used token presented outside the grace: signed out.
    Reuse(String),
}

struct Rotation {
    response: TokenResponse,
    jti: String,
    grace: bool,
}

/// The refresh grant. `admit` charges a known refresh token's own window
/// (10 a minute) after it was found; an unknown token is answered
/// `invalid_grant` with `unknown_credential`. A lookup that failed is a
/// server error or "not ready", never `invalid_grant` (design revision
/// M3). Blocking.
pub fn refresh(
    ctx: &AppState,
    r: &Refresh<'_>,
    peer: &Peer,
    admit: &mut dyn FnMut(CredentialWindow<'_>) -> bool,
) -> std::result::Result<TokenResponse, DeviceFlowError> {
    if r.refresh_token.is_empty() || r.refresh_token.len() > codes::MAX_PRESENTED_LENGTH {
        return Err(DeviceFlowError::new("invalid_request", INCOMPLETE));
    }
    let failed = |e: AppError| super::lookup_failed(ctx, &e, COULD_NOT_REFRESH);
    let digest = codes::digest(ctx, r.refresh_token).map_err(failed)?;
    let known = ctx
        .sqlite
        .conn()
        .and_then(|c| store::refresh_tokens::by_digest(&c, &digest))
        .map_err(failed)?;
    if known.is_none() {
        let mut e = no_longer_valid();
        e.unknown_credential = true;
        return Err(e);
    }
    if !admit(CredentialWindow {
        kind: "refresh",
        digest: &digest,
    }) {
        return Err(DeviceFlowError::busy(super::TOO_MANY_REQUESTS));
    }
    super::signing_key_ready(ctx, COULD_NOT_REFRESH)?;
    match decide(ctx, &digest, r, peer).map_err(failed)? {
        Outcome::Rotated(rotation) => Ok(after_rotation(ctx, rotation, peer)),
        Outcome::Refused(e) => Err(e),
        Outcome::TradingEnded(public_id) => {
            sign_out_quietly(ctx, &public_id, "trading_period_ended");
            Err(DeviceFlowError::new("invalid_grant", TRADING_ENDED))
        }
        Outcome::Reuse(public_id) => {
            if sign_out_quietly(ctx, &public_id, "reuse_detected") {
                audit::warn(
                    ctx,
                    "refresh.reuse_detected",
                    Some(&peer.address),
                    audit::fields([("device_id", json!(public_id))]),
                );
            }
            Err(no_longer_valid())
        }
    }
}

/// Sign a device out on the refresh path; a failure is logged (the device
/// is refused either way).
fn sign_out_quietly(ctx: &AppState, public_id: &str, reason: &str) -> bool {
    super::sign_out::sign_out(ctx, public_id, reason).unwrap_or_else(|e| {
        tracing::error!("Could not sign a device out ({}): {}", reason, e);
        false
    })
}

/// A narrowed refresh changes what the device may do: the cached copy goes
/// after the commit.
fn after_rotation(ctx: &AppState, rotation: Rotation, peer: &Peer) -> TokenResponse {
    let r = rotation.response;
    ctx.device_auth.grants.invalidate(&r.device_id);
    audit::audit(
        ctx,
        "token.refreshed",
        Some(&peer.address),
        audit::fields([
            ("device_id", json!(r.device_id)),
            ("jti", json!(rotation.jti)),
            ("grace", json!(rotation.grace)),
        ]),
    );
    r
}

/// The permissions after this refresh: the device's own, or the narrower
/// set asked for; `None` when it asks for one it does not hold.
fn narrowed(granted: &str, asked: Option<&str>) -> Option<Vec<catalogue::Scope>> {
    let granted = catalogue::scopes_of_text(granted);
    let Some(asked) = asked.filter(|a| !a.trim().is_empty()) else {
        return Some(granted);
    };
    let mut scopes = Vec::new();
    for name in asked.split_whitespace() {
        let scope = catalogue::Scope::parse(name).filter(|s| granted.contains(s))?;
        scopes.push(scope);
    }
    Some(catalogue::sort_scopes(scopes))
}

/// Everything the refresh decides, in one transaction.
fn decide(ctx: &AppState, digest: &str, r: &Refresh<'_>, peer: &Peer) -> Result<Outcome> {
    let conn = ctx.sqlite.conn()?;
    let tx = crate::db::sqlite::write_transaction(&conn)?;
    let now = ctx.now().timestamp();
    let Some(mut token) = store::refresh_tokens::by_digest(&tx, digest)? else {
        return Ok(Outcome::Refused(no_longer_valid()));
    };
    let grant = store::grants::by_id(&tx, token.grant_id)?
        .filter(|g| g.revoked_at.is_none() && g.client_id == r.client_id);
    let Some(grant) = grant else {
        return Ok(Outcome::Refused(no_longer_valid()));
    };
    if super::devices::trading_period_ended(grant.absolute_expires_at, now) {
        return Ok(Outcome::TradingEnded(grant.public_id));
    }
    let Some(scopes) = narrowed(&grant.scopes, r.scope) else {
        return Ok(Outcome::Refused(DeviceFlowError::new(
            "invalid_scope",
            ONLY_NARROW,
        )));
    };
    let step = Step {
        ctx,
        grant: &grant,
        scopes: &scopes,
        now,
        peer,
    };
    if token.revoked_at.is_none() {
        if token.expires_at <= now {
            return Ok(Outcome::Refused(no_longer_valid()));
        }
        if store::claim(
            &tx,
            store::refresh_tokens::TABLE,
            token.id,
            &[("revoked_at", None)],
            &[
                ("revoked_at", &now),
                ("revoke_reason", &"rotated"),
                ("used_at", &now),
            ],
        )? {
            return step.rotate(tx, token.id, false).map(Outcome::Rotated);
        }
        // Another refresh rotated it first: decide on what it wrote.
        token = store::refresh_tokens::by_id(&tx, token.id)?
            .ok_or_else(|| AppError::Internal("a refresh token vanished".into()))?;
    }
    if claim_grace(&tx, &token, now)? {
        return step.rotate(tx, token.id, true).map(Outcome::Rotated);
    }
    Ok(Outcome::Reuse(grant.public_id))
}

/// The retry grace (M-4): a token rotated less than 60 s ago, never given
/// the grace before, whose newest successor is unused and live. Claims the
/// grace and supersedes that successor.
fn claim_grace(tx: &Transaction<'_>, token: &TokenRow, now: i64) -> Result<bool> {
    let recent = token.revoke_reason.as_deref() == Some("rotated")
        && token
            .revoked_at
            .is_some_and(|at| now - at < super::RETRY_GRACE)
        && token.grace_used_at.is_none();
    if !recent {
        return Ok(false);
    }
    let Some(successor) = store::refresh_tokens::newest_successor(tx, token.id)? else {
        return Ok(false);
    };
    if successor.used_at.is_some() || successor.revoked_at.is_some() {
        return Ok(false);
    }
    let table = store::refresh_tokens::TABLE;
    Ok(store::claim(
        tx,
        table,
        token.id,
        &[("grace_used_at", None)],
        &[("grace_used_at", &now)],
    )? && store::claim(
        tx,
        table,
        successor.id,
        &[("revoked_at", None), ("used_at", None)],
        &[("revoked_at", &now), ("revoke_reason", &"superseded")],
    )?)
}

/// What a rotation needs besides the transaction.
struct Step<'a> {
    ctx: &'a AppState,
    grant: &'a GrantRow,
    scopes: &'a [catalogue::Scope],
    now: i64,
    peer: &'a Peer,
}

impl Step<'_> {
    /// The successor of `parent_id` (30 days, never past the Trading
    /// period), the device's new permissions, lapse time and last use, and
    /// a new access token, committed together.
    fn rotate(&self, tx: Transaction<'_>, parent_id: i64, grace: bool) -> Result<Rotation> {
        let g = self.grant;
        let expires_at = g
            .absolute_expires_at
            .map_or(self.now + super::REFRESH_TTL, |end| {
                end.min(self.now + super::REFRESH_TTL)
            });
        let refresh_token = codes::new_refresh_token();
        let digest = codes::digest(self.ctx, &refresh_token)?;
        store::refresh_tokens::insert(&tx, g.id, &digest, Some(parent_id), self.now, expires_at)?;
        let scope_text = catalogue::scope_text(self.scopes);
        let ip: String = self.peer.address.chars().take(45).collect();
        store::grants::record_rotation(
            &tx,
            g.id,
            &store::grants::Rotated {
                scopes: &scope_text,
                expires_at,
                now: self.now,
                ip: &ip,
            },
        )?;
        let issued = tokens::issue(
            self.ctx,
            &tokens::TokenFor {
                username: &g.username,
                client_id: &g.client_id,
                device_id: &g.public_id,
                scope: &scope_text,
                not_after: g.absolute_expires_at,
            },
        )?;
        tx.commit()?;
        Ok(Rotation {
            response: TokenResponse {
                access_token: issued.token,
                token_type: "Bearer",
                expires_in: issued.expires_in,
                refresh_token,
                scope: scope_text,
                device_id: g.public_id.clone(),
            },
            jti: issued.jti,
            grace,
        })
    }
}
