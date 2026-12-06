//! A signed-in device for tests (design revision R2.9): unit tests here,
//! and integration tests (`tests/it`, chart sync's device cases) through
//! the `test-support` feature.

use super::catalogue::{self, Scope};
use super::network::Peer;
use super::service::{self, approval, poll, start};
use crate::error::{AppError, Result};
use crate::server::source::Source;
use crate::state::AppState;

/// What a device holds after its sign-in.
#[derive(Clone, Debug)]
pub struct SignedInDevice {
    pub access_token: String,
    pub refresh_token: String,
    pub device_id: String,
}

fn refused(what: &str, why: impl std::fmt::Debug) -> AppError {
    AppError::Internal(format!("test device sign-in: {} refused: {:?}", what, why))
}

/// Turn device sign-in on, sign a device of the context's account (the
/// first user, which must exist, be unlocked and have an API key: approval
/// refuses without one) in from this computer with `scopes`, through the
/// real request, approval and poll, and return its first tokens. A scope
/// not grantable now is refused (`write:orders` with trading off;
/// `read:charts` until `charts::offered` is true).
pub fn signed_in_device(ctx: &AppState, scopes: &[Scope]) -> Result<SignedInDevice> {
    super::settings::change(ctx, &serde_json::json!({"enabled": true}), "test")
        .map_err(|e| refused("turning device sign-in on", e))?;
    let username = {
        let conn = ctx.sqlite.conn()?;
        crate::db::sqlite::user::find_first(&conn)?
            .ok_or_else(|| AppError::Internal("test device sign-in: no account".into()))?
            .username
    };
    let peer = Peer::new(Source::Local, false);
    let scope_text = catalogue::scope_text(scopes);
    let started = start::start_authorization(
        ctx,
        &start::StartRequest {
            client_id: Some(catalogue::MOBILE.client_id),
            scope: Some(&scope_text),
            device_name: Some("Test phone"),
            peer: &peer,
            host: "127.0.0.1:5000",
            user_agent: None,
        },
    )
    .map_err(|e| refused("the code request", e))?;
    let ticked = serde_json::json!(scopes.iter().map(|s| s.as_str()).collect::<Vec<_>>());
    approval::approve_request(
        ctx,
        &approval::Approve {
            user_code: &started.user_code,
            scopes: &ticked,
            typed_code: None,
            username: &username,
            peer: &peer,
            password_fresh: true,
        },
    )?
    .map_err(|r| refused("the approval", r))?;
    let tokens = poll::poll(
        ctx,
        &started.device_code,
        catalogue::MOBILE.client_id,
        &peer,
        &mut |_: service::CredentialWindow<'_>| true,
    )
    .map_err(|e| refused("the poll", e))?;
    Ok(SignedInDevice {
        access_token: tokens.access_token,
        refresh_token: tokens.refresh_token,
        device_id: tokens.device_id,
    })
}
