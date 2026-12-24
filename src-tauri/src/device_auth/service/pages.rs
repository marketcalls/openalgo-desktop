//! The answers of the session API behind the approval page, Connected
//! devices and Admin, Device sign-in (web `blueprints/devices.py` and
//! `blueprints/admin.py`, `api_device_sign_in_*`), as [`Reply`] values the
//! handlers send unchanged: `{"status": "success", ...}`, or `{"status":
//! "error", "reason": <code>, "message": <sentence>}` at the web's status
//! for the reason. A failure is logged here and answered `failed`.
//!
//! Every function is blocking (SQLite, and Argon2 for the password
//! confirmation): the handlers call them on the blocking pool.

use super::approval::{self, Approve, Refusal};
use super::freshness::{self, Confirm, ConfirmRefusal};
use crate::db::sqlite::{api_keys, user};
use crate::device_auth::network::Peer;
use crate::device_auth::settings::{self, ChangeError, DeviceSettings};
use crate::device_auth::{catalogue, readiness, Scope};
use crate::error::Result;
use crate::server::source::Source;
use crate::services::core::Reply;
use crate::state::AppState;
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::time::Instant;

/// An unexpected failure; also what an unknown reason answers.
const FAILED: (&str, &str, u16) = ("failed", "That did not work. Try again in a moment.", 500);

/// The trader's sentence and the HTTP status for each refusal `reason`
/// (web `SENTENCES` and `_STATUS`).
const SENTENCES: &[(&str, &str, u16)] = &[
    (
        "gone",
        "This code has expired or was already used. Start the sign-in again on your device.",
        404,
    ),
    ("not_fresh", "Confirm your password to approve.", 403),
    (
        "no_api_key",
        "Create your API key on the API Key page first. \
         Your devices use it on the server and never see it.",
        409,
    ),
    (
        "invalid_scope",
        "Tick at least one of the permissions this device asked for.",
        400,
    ),
    ("code_required", "Type the code your device shows.", 400),
    (
        "code_mismatch",
        "That code does not match the one on your device. Check the device and type it again.",
        400,
    ),
    (
        "denied",
        "That code did not match three times, so this sign-in was denied. \
         Start the sign-in again on your device.",
        410,
    ),
    (
        "locked",
        "Device approvals are locked for 15 minutes after five wrong passwords. Try again later.",
        403,
    ),
    ("wrong", "That password is not right. Try again.", 400),
    (
        "totp_required",
        "Enter the 6-digit code from your authenticator app as well.",
        400,
    ),
    (
        "unknown_device",
        "This device is not signed in any more.",
        404,
    ),
    (
        "busy",
        "Too many requests in a short time. Wait a minute and try again.",
        429,
    ),
    FAILED,
    (
        "turned_off",
        "Device sign-in is turned off on this server. An admin can turn it on in Admin, \
         Device sign-in.",
        403,
    ),
    (
        "server_not_ready",
        "Device sign-in is not ready on this server. Admin, Device sign-in says why.",
        503,
    ),
];

/// The wrong-password refusal when the account also asks for the
/// authenticator code.
pub const WRONG_WITH_CODE: &str = "That password or authenticator code is not right. Try again.";
pub const APPROVED: &str = "Done. Go back to your device; it signs in within a few seconds.";
pub const DENIED: &str = "Denied. That device cannot sign in with this code.";
pub const SIGNED_OUT: &str = "Signed out. That device has to sign in again to use OpenAlgo.";

/// The session API's refusal for `reason`, with its own sentence.
pub fn refuse(reason: &str) -> Reply {
    let (reason, sentence, status) = SENTENCES
        .iter()
        .copied()
        .find(|(r, _, _)| *r == reason)
        .unwrap_or(FAILED);
    refuse_with(reason, sentence, status)
}

fn refuse_with(reason: &str, message: &str, status: u16) -> Reply {
    Reply::new(
        status,
        json!({"status": "error", "reason": reason, "message": message}),
    )
}

/// A success with `payload`'s fields beside `status`.
fn success(payload: Value) -> Reply {
    let mut body = match payload {
        Value::Object(m) => m,
        _ => Map::new(),
    };
    body.insert("status".into(), json!("success"));
    Reply::ok(Value::Object(body))
}

/// A failure the page reads as `failed`; the detail goes to the log.
fn failed(what: &str, e: &crate::error::AppError) -> Reply {
    tracing::error!("Device sign-in page request failed ({}): {}", what, e);
    refuse("failed")
}

/// The code typed on the page; none sent matches no request.
fn user_code(body: &Map<String, Value>) -> &str {
    body.get("user_code").and_then(Value::as_str).unwrap_or("")
}

/// One permission as the pages list it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CatalogueScope {
    pub default_ticked: bool,
    pub description: &'static str,
    pub grantable: bool,
    pub label: &'static str,
    pub name: &'static str,
}

/// `GET /devices/api/catalogue`: the scopes, both switches, and what the
/// approval page needs to know before it asks anything. The fields are in
/// name order, so it serializes with sorted keys, as the web's `jsonify`
/// sends it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CataloguePage {
    /// Approvals from this browser's source are locked (Desktop keys the
    /// lock by source, design 2.9).
    pub approvals_locked: bool,
    pub device_auth_enabled: bool,
    pub has_api_key: bool,
    pub password_fresh: bool,
    pub password_needs_totp: bool,
    pub scopes: Vec<CatalogueScope>,
    pub write_enabled: bool,
}

/// The catalogue page for `username`, whose session's password check is
/// `password_fresh`, browsing from `source`.
pub fn catalogue_page(
    ctx: &AppState,
    username: &str,
    password_fresh: bool,
    source: Source,
) -> Result<CataloguePage> {
    let current = settings::current(ctx);
    let (has_api_key, needs_code) = {
        let conn = ctx.sqlite.conn()?;
        let needs_code = user::find_by_username(&conn, username)?
            .is_some_and(|u| u.is_totp_required_for("login"));
        (api_keys::has_key(&conn)?, needs_code)
    };
    let sign_in_source = crate::server::middleware::sign_in_source(source);
    Ok(CataloguePage {
        approvals_locked: ctx
            .device_auth
            .approvals
            .is_locked(sign_in_source, Instant::now()),
        device_auth_enabled: current.enabled,
        has_api_key,
        password_fresh,
        password_needs_totp: needs_code,
        scopes: Scope::ALL
            .into_iter()
            .map(|s| CatalogueScope {
                default_ticked: s.default_ticked(),
                description: s.description(),
                grantable: catalogue::grantable(s, &current),
                label: s.label(),
                name: s.as_str(),
            })
            .collect(),
        write_enabled: current.write_enabled,
    })
}

/// `GET /devices/api/catalogue`.
pub fn catalogue(ctx: &AppState, username: &str, password_fresh: bool, source: Source) -> Reply {
    match catalogue_page(ctx, username, password_fresh, source) {
        Ok(page) => success(serde_json::to_value(page).unwrap_or(Value::Null)),
        Err(e) => failed("catalogue", &e),
    }
}

fn refusal(r: Refusal) -> Reply {
    refuse(r.reason())
}

/// `POST /devices/api/request/lookup` (`{user_code}`).
pub fn lookup(ctx: &AppState, body: &Map<String, Value>, username: &str, peer: &Peer) -> Reply {
    match approval::lookup_request(ctx, user_code(body), username, peer) {
        Ok(Ok(page)) => success(json!({ "request": page })),
        Ok(Err(r)) => refusal(r),
        Err(e) => failed("lookup", &e),
    }
}

/// Who confirms their password, from which browser session.
pub struct Confirming<'a> {
    pub session_id: &'a str,
    pub username: &'a str,
    pub peer: &'a Peer,
}

/// `POST /devices/api/confirm-password` (`{password, totp_code?}`), after
/// the handler's origin check.
pub fn confirm(ctx: &AppState, body: &Map<String, Value>, who: &Confirming<'_>) -> Reply {
    let c = Confirm {
        session_id: who.session_id,
        username: who.username,
        source: who.peer.source,
        address: &who.peer.address,
        password: body.get("password").and_then(Value::as_str),
        totp_code: body.get("totp_code").and_then(Value::as_str),
    };
    match freshness::confirm_password(ctx, &c) {
        Ok(Ok(())) => success(json!({"password_fresh": true})),
        Ok(Err(ConfirmRefusal::Locked)) => refuse("locked"),
        Ok(Err(ConfirmRefusal::TotpRequired)) => refuse("totp_required"),
        Ok(Err(ConfirmRefusal::Wrong { with_code: true })) => {
            refuse_with("wrong", WRONG_WITH_CODE, 400)
        }
        Ok(Err(ConfirmRefusal::Wrong { with_code: false })) => refuse("wrong"),
        Ok(Err(ConfirmRefusal::Busy(_))) => refuse("busy"),
        Ok(Err(ConfirmRefusal::SignedOut)) => refuse_with(
            "signed_out",
            crate::server::session_checks::SESSION_SPENT,
            401,
        ),
        Err(e) => failed("confirm-password", &e),
    }
}

/// Who approves, from where, and whether their password is fresh.
pub struct Approving<'a> {
    pub username: &'a str,
    pub peer: &'a Peer,
    pub password_fresh: bool,
}

/// `POST /devices/api/request/approve` (`{user_code, scopes, typed_code?}`).
pub fn approve(ctx: &AppState, body: &Map<String, Value>, who: &Approving<'_>) -> Reply {
    let a = Approve {
        user_code: user_code(body),
        scopes: body.get("scopes").unwrap_or(&Value::Null),
        typed_code: body.get("typed_code").and_then(Value::as_str),
        username: who.username,
        peer: who.peer,
        password_fresh: who.password_fresh,
    };
    match approval::approve_request(ctx, &a) {
        Ok(Ok(())) => success(json!({ "message": APPROVED })),
        Ok(Err(r)) => refusal(r),
        Err(e) => failed("approve", &e),
    }
}

/// `POST /devices/api/request/deny` (`{user_code}`): works whatever the
/// switch says.
pub fn deny(ctx: &AppState, body: &Map<String, Value>, peer: &Peer) -> Reply {
    match approval::deny_request(ctx, user_code(body), peer) {
        Ok(true) => success(json!({ "message": DENIED })),
        Ok(false) => refuse("gone"),
        Err(e) => failed("deny", &e),
    }
}

/// `GET /devices/api/list`.
pub fn list(ctx: &AppState, username: &str) -> Reply {
    match super::devices::list_devices(ctx, username) {
        Ok(list) => success(serde_json::to_value(list).unwrap_or(Value::Null)),
        Err(e) => failed("list", &e),
    }
}

/// `POST /devices/api/{device_id}/sign-out`: one of the trader's own
/// devices, at once; another account's device or one not signed in is
/// `unknown_device`.
pub fn sign_out(ctx: &AppState, username: &str, device_id: &str) -> Reply {
    let mine = match super::devices::live_grant(ctx, device_id) {
        Ok(grant) => grant.is_some_and(|g| g.username == username),
        Err(e) => return failed("sign-out", &e),
    };
    if !mine {
        return refuse("unknown_device");
    }
    match super::sign_out::sign_out(ctx, device_id, "signed_out") {
        Ok(true) => success(json!({ "message": SIGNED_OUT })),
        Ok(false) => refuse("unknown_device"),
        Err(e) => failed("sign-out", &e),
    }
}

/// `POST /devices/api/sign-out-all` (`{replace_signing_key?: true}`).
pub fn sign_out_all(ctx: &AppState, username: &str, body: &Map<String, Value>) -> Reply {
    let replace = body.get("replace_signing_key") == Some(&Value::Bool(true));
    match super::sign_out::sign_out_all(ctx, username, "signed_out", replace) {
        Ok(done) => success(json!({
            "signed_out": done.signed_out,
            "signing_key_replaced": done.signing_key_replaced,
        })),
        Err(e) => failed("sign-out-all", &e),
    }
}

/// Admin, Device sign-in: the settings as stored, the defaults, and
/// whether it is on and ready now (web `_device_sign_in_payload`). The
/// web's pepper and Docker fields are fixed (`pepper_ok` true, no Docker
/// gateway), so the ported page's Status code path is unchanged.
/// `active_devices` is `null` when the devices could not be read.
fn admin_payload(ctx: &AppState, stored: &DeviceSettings, username: &str) -> Map<String, Value> {
    let ready = readiness(ctx);
    let active = match super::devices::list_devices(ctx, username) {
        Ok(list) => Some(list.active.len()),
        Err(e) => {
            tracing::error!(
                "Admin, Device sign-in: the signed-in devices could not be counted: {}",
                e
            );
            None
        }
    };
    let defaults = DeviceSettings::default();
    let payload = json!({
        "status": "success",
        "settings": {"enabled": stored.enabled, "write_enabled": stored.write_enabled},
        "defaults": {"enabled": defaults.enabled, "write_enabled": defaults.write_enabled},
        "state": {
            "ready": ready.reason().is_none(),
            "reason": ready.reason(),
            "pepper_ok": true,
            "preparation_failed": crate::device_auth::preparation_failed(ctx),
            "active_devices": active,
            "docker_gateway_untrusted": null,
            "docker_trusted": "",
        },
        "updated_at": super::devices::iso(stored.updated_at),
        "updated_by": stored.updated_by,
    });
    match payload {
        Value::Object(m) => m,
        _ => Map::new(),
    }
}

fn admin_error(status: u16, field: Option<Option<String>>, message: &str) -> Reply {
    let mut body = json!({"status": "error", "message": message});
    if let (Some(field), Value::Object(m)) = (field, &mut body) {
        m.insert("field".into(), json!(field));
    }
    Reply::new(status, body)
}

/// `GET /admin/api/device-sign-in`.
pub fn admin_settings(ctx: &AppState, username: &str) -> Reply {
    match settings::read(ctx) {
        Some(stored) => Reply::ok(Value::Object(admin_payload(ctx, &stored, username))),
        None => admin_error(500, None, "The device sign-in settings could not be read."),
    }
}

/// `PUT /admin/api/device-sign-in`: any of `enabled`, `write_enabled`;
/// `changed` names what this save changed.
pub fn admin_save(ctx: &AppState, body: &Value, username: &str) -> Reply {
    match settings::change(ctx, body, username) {
        Ok((before, after)) => {
            let changed: Vec<&str> = settings::FIELDS
                .into_iter()
                .filter(|f| match *f {
                    "enabled" => before.enabled != after.enabled,
                    _ => before.write_enabled != after.write_enabled,
                })
                .collect();
            let mut payload = admin_payload(ctx, &after, username);
            payload.insert("changed".into(), json!(changed));
            Reply::ok(Value::Object(payload))
        }
        Err(ChangeError::Invalid(e)) => admin_error(400, Some(e.field), &e.message),
        Err(ChangeError::NotPrepared) => admin_error(
            500,
            None,
            "Device sign-in could not be turned on: its signing key or tables could not be \
             prepared. The OpenAlgo log has the details; fix the cause and turn it on again.",
        ),
        Err(ChangeError::Failed(e)) => {
            tracing::error!(
                "Admin, Device sign-in: the settings could not be saved: {}",
                e
            );
            admin_error(500, None, "The device sign-in settings could not be saved.")
        }
    }
}

#[cfg(test)]
mod tests;
