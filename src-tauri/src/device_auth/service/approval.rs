//! The trader's side of a sign-in (web `lookup_request`, `approve_request`,
//! `deny_request`): the approval page reads the request, then approves it
//! for the permissions ticked, or denies it.
//!
//! Five rules protect an approval without an authenticator code (web
//! design): a password check within ten minutes, Trading never ticked for
//! the trader (granted only when posted), the code typed from the device's
//! own screen when the request came from a different network (three wrong
//! codes deny it), a warning, and the Connected devices list. Desktop adds
//! the approval lock per source (`freshness`). Every decision is a
//! compare-and-set from `pending`, so an approval and a deny at once cannot
//! both win.

use crate::device_auth::network::{network_class, same_network, Peer};
use crate::device_auth::store::{self, requests::RequestRow};
use crate::device_auth::{audit, catalogue, codes, settings, Readiness};
use crate::error::Result;
use crate::state::AppState;
use serde::Serialize;
use serde_json::{json, Value};
use std::time::Instant;
use subtle::ConstantTimeEq;

/// Why the approval page's request was refused (the `reason` of the
/// session API's error body; the handler adds the web's sentence and
/// status).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Unknown, expired or already decided.
    Gone,
    /// No password check in the last ten minutes.
    NotFresh,
    /// Approvals from this source are locked (five wrong confirmations).
    Locked,
    /// The account has no API key for the devices to use on the server.
    NoApiKey,
    InvalidScope,
    /// A different network: the code from the device's screen is needed.
    CodeRequired,
    CodeMismatch,
    /// The third wrong code denied the request.
    Denied,
    TurnedOff,
    ServerNotReady,
}

impl Refusal {
    pub fn reason(self) -> &'static str {
        match self {
            Refusal::Gone => "gone",
            Refusal::NotFresh => "not_fresh",
            Refusal::Locked => "locked",
            Refusal::NoApiKey => "no_api_key",
            Refusal::InvalidScope => "invalid_scope",
            Refusal::CodeRequired => "code_required",
            Refusal::CodeMismatch => "code_mismatch",
            Refusal::Denied => "denied",
            Refusal::TurnedOff => "turned_off",
            Refusal::ServerNotReady => "server_not_ready",
        }
    }
}

/// Lookup and approval are refused while device sign-in is off or not
/// ready; deny works whatever the switch says.
fn ready(ctx: &AppState) -> std::result::Result<(), Refusal> {
    match crate::device_auth::readiness(ctx) {
        Readiness::On => Ok(()),
        Readiness::TurnedOff => Err(Refusal::TurnedOff),
        Readiness::NotReady(_) => Err(Refusal::ServerNotReady),
    }
}

/// The pending, unexpired request a typed or linked code names.
fn pending(ctx: &AppState, user_code: &str) -> Result<Option<RequestRow>> {
    let Some(normalized) = codes::normalize_user_code(user_code) else {
        return Ok(None);
    };
    let digest = codes::digest(ctx, &normalized)?;
    let conn = ctx.sqlite.conn()?;
    store::requests::pending_by_user_code(&conn, &digest, ctx.now().timestamp())
}

/// One permission as the approval page shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PageScope {
    pub description: &'static str,
    pub label: &'static str,
    pub name: &'static str,
    pub ticked: bool,
}

/// The approval page's data for a pending request (web `lookup_request`).
/// The fields are in name order (here and in [`PageScope`]), so it
/// serializes with sorted keys, as the web's `jsonify` sends it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RequestPage {
    pub age_seconds: i64,
    pub client_id: String,
    pub client_name: String,
    pub device_name: String,
    pub expires_in: i64,
    pub host_recognised: bool,
    /// The `Host` the device used, only when it is an address of this
    /// server.
    pub request_host: Option<String>,
    pub request_ip: Option<String>,
    pub request_network: Option<String>,
    pub same_network: bool,
    pub scopes: Vec<PageScope>,
    /// On a different network the trader types the code from the device.
    pub show_code: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_code: Option<String>,
    pub viewer_ip: String,
    pub viewer_network: &'static str,
}

/// The approval page's data for a pending request, or `Ok(Err(Gone))` for
/// an unknown, expired or decided code (web `lookup_request`). Audited as
/// `request.viewed`. Blocking.
pub fn lookup_request(
    ctx: &AppState,
    user_code: &str,
    viewer: &str,
    peer: &Peer,
) -> Result<std::result::Result<RequestPage, Refusal>> {
    if let Err(r) = ready(ctx) {
        return Ok(Err(r));
    }
    let Some(row) = pending(ctx, user_code)? else {
        return Ok(Err(Refusal::Gone));
    };
    let settings = settings::current(ctx);
    let same = same_network(row.request_ip.as_deref().unwrap_or(""), &peer.address);
    let host = row.request_host.as_deref().unwrap_or("");
    let recognised = !host.is_empty() && crate::device_auth::network::host_is_recognised(ctx, host);
    let scopes = catalogue::scopes_of_text(&row.requested_scopes)
        .into_iter()
        .filter(|s| catalogue::grantable(*s, &settings))
        .map(|s| PageScope {
            name: s.as_str(),
            label: s.label(),
            description: s.description(),
            ticked: s.default_ticked(),
        })
        .collect();
    let now = ctx.now().timestamp();
    let page = RequestPage {
        client_name: catalogue::client(&row.client_id)
            .map(|c| c.display_name.to_string())
            .unwrap_or_else(|| row.client_id.clone()),
        client_id: row.client_id.clone(),
        device_name: row.device_name.clone(),
        scopes,
        request_ip: row.request_ip.clone(),
        request_network: row.request_network.clone(),
        request_host: recognised.then(|| host.to_string()),
        host_recognised: recognised,
        age_seconds: (now - row.created_at).max(0),
        expires_in: (row.expires_at - now).max(0),
        same_network: same,
        show_code: same,
        viewer_ip: peer.address.clone(),
        viewer_network: network_class(&peer.address).as_str(),
        user_code: same
            .then(|| codes::normalize_user_code(user_code).map(|c| codes::format_user_code(&c)))
            .flatten(),
    };
    audit::audit(
        ctx,
        "request.viewed",
        Some(&peer.address),
        audit::fields([
            ("request_id", json!(row.id)),
            ("viewer", json!(viewer)),
            ("same_network", json!(same)),
        ]),
    );
    Ok(Ok(page))
}

/// What the approval page posted.
pub struct Approve<'a> {
    pub user_code: &'a str,
    /// The ticked permissions, as posted (must be a list of names).
    pub scopes: &'a Value,
    /// The code the trader typed, required on a different network.
    pub typed_code: Option<&'a str>,
    /// The signed-in OpenAlgo username.
    pub username: &'a str,
    /// The approving browser.
    pub peer: &'a Peer,
    /// Whether the session's password was checked in the last ten minutes
    /// (`freshness::password_is_fresh`).
    pub password_fresh: bool,
}

/// The ticked permissions, checked: a non-empty list of names, every one
/// requested by the device and grantable now.
fn granted(scopes: &Value, row: &RequestRow, ctx: &AppState) -> Option<Vec<catalogue::Scope>> {
    let list = scopes.as_array().filter(|l| !l.is_empty())?;
    let requested = catalogue::scopes_of_text(&row.requested_scopes);
    let settings = settings::current(ctx);
    let mut wanted = Vec::with_capacity(list.len());
    for v in list {
        let scope = catalogue::Scope::parse(v.as_str()?)?;
        if !requested.contains(&scope) || !catalogue::grantable(scope, &settings) {
            return None;
        }
        wanted.push(scope);
    }
    Some(catalogue::sort_scopes(wanted))
}

/// Approve a pending request for the permissions ticked (web
/// `approve_request`), in the design's order: the approval lock, the
/// request, the password check, the API key, the permissions, the typed
/// code on a different network, then the claim. Blocking.
pub fn approve_request(
    ctx: &AppState,
    a: &Approve<'_>,
) -> Result<std::result::Result<(), Refusal>> {
    if let Err(r) = ready(ctx) {
        return Ok(Err(r));
    }
    let source = crate::server::middleware::sign_in_source(a.peer.source);
    if ctx.device_auth.approvals.is_locked(source, Instant::now()) {
        return Ok(Err(Refusal::Locked));
    }
    let Some(row) = pending(ctx, a.user_code)? else {
        return Ok(Err(Refusal::Gone));
    };
    if !a.password_fresh {
        return Ok(Err(Refusal::NotFresh));
    }
    let has_key = {
        let conn = ctx.sqlite.conn()?;
        crate::db::sqlite::api_keys::has_key(&conn)?
    };
    if !has_key {
        return Ok(Err(Refusal::NoApiKey));
    }
    let Some(scopes) = granted(a.scopes, &row, ctx) else {
        return Ok(Err(Refusal::InvalidScope));
    };
    let same = same_network(row.request_ip.as_deref().unwrap_or(""), &a.peer.address);
    if !same {
        if let Err(r) = check_typed_code(ctx, a, &row)? {
            return Ok(Err(r));
        }
    }
    claim_approval(ctx, a, &row, &scopes, same)
}

/// On a different network: the code typed from the device's own screen,
/// compared in constant time; a wrong one is counted, the third denies.
fn check_typed_code(
    ctx: &AppState,
    a: &Approve<'_>,
    row: &RequestRow,
) -> Result<std::result::Result<(), Refusal>> {
    let Some(typed) = a.typed_code.and_then(codes::normalize_user_code) else {
        return Ok(Err(Refusal::CodeRequired));
    };
    let expected = codes::normalize_user_code(a.user_code).unwrap_or_default();
    if bool::from(typed.as_bytes().ct_eq(expected.as_bytes())) {
        return Ok(Ok(()));
    }
    let attempt = {
        let conn = ctx.sqlite.conn()?;
        store::requests::count_mismatch(&conn, row.id)?
    };
    if attempt == 0 {
        return Ok(Err(Refusal::Gone));
    }
    audit::audit(
        ctx,
        "request.code_mismatch",
        Some(&a.peer.address),
        audit::fields([("request_id", json!(row.id)), ("attempt", json!(attempt))]),
    );
    if attempt >= super::MAX_CODE_MISMATCHES {
        deny(ctx, row.id, "code_mismatch", &a.peer.address)?;
        return Ok(Err(Refusal::Denied));
    }
    Ok(Err(Refusal::CodeMismatch))
}

fn claim_approval(
    ctx: &AppState,
    a: &Approve<'_>,
    row: &RequestRow,
    scopes: &[catalogue::Scope],
    same: bool,
) -> Result<std::result::Result<(), Refusal>> {
    let now = ctx.now().timestamp();
    let granted = catalogue::scope_text(scopes);
    let approver_ip: String = a.peer.address.chars().take(45).collect();
    let approver_network = network_class(&a.peer.address).as_str();
    let won = {
        let conn = ctx.sqlite.conn()?;
        let tx = crate::db::sqlite::write_transaction(&conn)?;
        let won = store::claim(
            &tx,
            store::requests::TABLE,
            row.id,
            &[("status", Some(&store::requests::PENDING))],
            &[
                ("status", &store::requests::APPROVED),
                ("granted_scopes", &granted),
                ("approved_by", &a.username),
                ("approver_ip", &approver_ip),
                ("approver_network", &approver_network),
                ("decided_at", &now),
            ],
        )?;
        tx.commit()?;
        won
    };
    if !won {
        return Ok(Err(Refusal::Gone));
    }
    audit::warn(
        ctx,
        "request.approved",
        Some(&a.peer.address),
        audit::fields([
            ("request_id", json!(row.id)),
            (
                "scopes",
                json!(scopes.iter().map(|s| s.as_str()).collect::<Vec<_>>()),
            ),
            ("approved_by", json!(a.username)),
            ("same_network", json!(same)),
            ("code_typed", json!(!same)),
        ]),
    );
    Ok(Ok(()))
}

/// Deny one pending request: true when this call decided it.
fn deny(ctx: &AppState, id: i64, reason: &str, ip: &str) -> Result<bool> {
    let now = ctx.now().timestamp();
    let won = {
        let conn = ctx.sqlite.conn()?;
        let tx = crate::db::sqlite::write_transaction(&conn)?;
        let won = store::claim(
            &tx,
            store::requests::TABLE,
            id,
            &[("status", Some(&store::requests::PENDING))],
            &[
                ("status", &store::requests::DENIED),
                ("deny_reason", &reason),
                ("decided_at", &now),
            ],
        )?;
        tx.commit()?;
        won
    };
    if won {
        audit::audit(
            ctx,
            "request.denied",
            Some(ip),
            audit::fields([("request_id", json!(id)), ("reason", json!(reason))]),
        );
    }
    Ok(won)
}

/// The trader pressed Deny (web `deny_request`): true when this call denied
/// a pending request. Works whatever the switch says. Blocking.
pub fn deny_request(ctx: &AppState, user_code: &str, peer: &Peer) -> Result<bool> {
    let Some(row) = pending(ctx, user_code)? else {
        return Ok(false);
    };
    deny(ctx, row.id, "trader", &peer.address)
}
