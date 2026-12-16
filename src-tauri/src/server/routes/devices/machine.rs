//! Discovery and the machine endpoints a phone calls (web
//! `blueprints/device_oauth.py`; design 6.1 to 6.4, 8 and revision m6, m7,
//! M8). Each refuses a cross-site browser request first, before anything is
//! counted (a web page can post a form blind and spend the budgets); then
//! the readiness gate, the request windows, the form, and the service.

use super::within;
use crate::device_auth::discovery::{self, BAD_HOST};
use crate::device_auth::limits::DeviceLimit;
use crate::device_auth::network::Peer;
use crate::device_auth::reply::{flow_refusal, no_store, oauth_refusal, UNREADABLE};
use crate::device_auth::service::{
    self, sign_out::Revoked, start, CredentialWindow, DeviceFlowError, TokenRequest,
    TOO_MANY_REQUESTS,
};
use crate::device_auth::{readiness, Readiness};
use crate::server::envelope::json_response;
use crate::server::middleware::{
    count_failure, failures_exhausted, foreign_origin, keyed_limiter_key, overflow_deferred,
};
use crate::server::ratelimit::Bucket;
use crate::server::source::{Source, ThroughBuiltInTunnel};
use crate::state::AppState;
use axum::body::Bytes;
use axum::extract::rejection::BytesRejection;
use axum::extract::{FromRequestParts, State};
use axum::http::{header, request::Parts, HeaderValue, StatusCode};
use axum::response::Response;
use serde_json::{json, Value};
use std::sync::Arc;

type Ctx = State<Arc<AppState>>;
type Body = Result<Bytes, BytesRejection>;

const FORM_TYPE: &str = "application/x-www-form-urlencoded";
const BLOCKED: &str = "This request was blocked.";
const SERVER_TROUBLE: &str = "The server could not answer the sign-in. Try again in a moment.";

/// What a machine endpoint reads from the request besides its body.
pub(super) struct Machine {
    peer: Peer,
    host: Option<String>,
    user_agent: Option<String>,
    content_type: Option<String>,
    /// Over the resource guard or in the full overflow window
    /// (`middleware::OverflowDeferred`): an unknown credential is a 429.
    deferred: bool,
    /// A cross-site browser request (`middleware::foreign_origin`).
    foreign: bool,
}

impl FromRequestParts<Arc<AppState>> for Machine {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(
        parts: &mut Parts,
        ctx: &Arc<AppState>,
    ) -> Result<Self, Self::Rejection> {
        let header_text = |name: header::HeaderName| {
            parts
                .headers
                .get(name)
                .and_then(|v| v.to_str().ok())
                .map(String::from)
        };
        let source = crate::server::middleware::source_of(&parts.extensions);
        let tunnel = parts.extensions.get::<ThroughBuiltInTunnel>().is_some();
        Ok(Machine {
            peer: Peer::new(source, tunnel),
            host: header_text(header::HOST)
                .or_else(|| parts.uri.authority().map(|a| a.as_str().to_string())),
            user_agent: header_text(header::USER_AGENT),
            content_type: header_text(header::CONTENT_TYPE),
            deferred: overflow_deferred(&parts.extensions),
            foreign: foreign_origin(ctx, &parts.headers),
        })
    }
}

/// The form of a machine endpoint (web `_read_form`): urlencoded only, the
/// first value of a repeated field (Flask's `MultiDict.get`).
struct DeviceForm(Vec<(String, String)>);

impl DeviceForm {
    fn read(m: &Machine, body: Body) -> Result<DeviceForm, DeviceFlowError> {
        let unreadable = || DeviceFlowError::new("invalid_request", UNREADABLE);
        let mime = m
            .content_type
            .as_deref()
            .and_then(|c| c.split(';').next())
            .map(|c| c.trim().to_ascii_lowercase());
        if mime.as_deref() != Some(FORM_TYPE) {
            return Err(unreadable());
        }
        let bytes = body.map_err(|_| unreadable())?;
        serde_urlencoded::from_bytes(&bytes)
            .map(DeviceForm)
            .map_err(|_| unreadable())
    }

    fn get(&self, name: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }
}

/// A successful machine answer: 200, never cached.
fn answer(body: Value) -> Response {
    let mut resp = json_response(StatusCode::OK, body);
    no_store(&mut resp);
    resp
}

fn blocked() -> Response {
    oauth_refusal(StatusCode::FORBIDDEN, "invalid_request", BLOCKED)
}

fn server_trouble() -> Response {
    oauth_refusal(
        StatusCode::INTERNAL_SERVER_ERROR,
        "server_error",
        SERVER_TROUBLE,
    )
}

fn too_many() -> DeviceFlowError {
    DeviceFlowError::busy(TOO_MANY_REQUESTS)
}

/// GET /.well-known/openalgo-device: 30 a minute per address; a tunnel
/// caller has the resource guard only (revision M8).
pub async fn discovery(State(ctx): Ctx, m: Machine) -> Response {
    if m.foreign {
        return blocked();
    }
    if m.peer.source != Source::Tunnel
        && !within(&ctx, m.peer.source.ip(), &[DeviceLimit::Discovery], false)
    {
        return flow_refusal(&too_many());
    }
    let done = ctx
        .off_runtime(move |ctx| discovery::document(ctx, &m.peer, m.host.as_deref()))
        .await
        .ok();
    match done {
        Some(Ok(doc)) => {
            let mut resp = answer(doc);
            // Every URL in it depends on the address the device used.
            resp.headers_mut()
                .insert(header::VARY, HeaderValue::from_static("Host"));
            resp
        }
        Some(Err(e)) => flow_refusal(&e),
        None => server_trouble(),
    }
}

/// The code endpoint's steps after the origin check (design 6.2).
fn start_sign_in(ctx: &AppState, m: &Machine, body: Body) -> Result<Value, DeviceFlowError> {
    service::machine_gate(ctx)?;
    let install = keyed_limiter_key("device_code_install", "");
    let ip = m.peer.source.ip();
    if !within(
        ctx,
        ip,
        &[DeviceLimit::CodeMinute, DeviceLimit::CodeHour],
        false,
    ) || !within(ctx, install, &[DeviceLimit::CodeInstall], false)
    {
        return Err(too_many());
    }
    let form = DeviceForm::read(m, body)?;
    if let Some(why) = m.peer.plain_http_refusal() {
        return Err(DeviceFlowError::new("invalid_request", why));
    }
    let (base, _) = discovery::device_facing_base(&m.peer, m.host.as_deref())
        .ok_or_else(|| DeviceFlowError::new("invalid_request", BAD_HOST))?;
    let started = start::start_authorization(
        ctx,
        &start::StartRequest {
            client_id: form.get("client_id"),
            scope: form.get("scope"),
            device_name: form.get("device_name"),
            peer: &m.peer,
            host: m.host.as_deref().unwrap_or(""),
            user_agent: m.user_agent.as_deref(),
        },
    )?;
    let verification_uri = format!("{}/device", base);
    Ok(json!({
        "device_code": started.device_code,
        "user_code": started.user_code,
        "verification_uri_complete": format!("{}?user_code={}", verification_uri, started.user_code),
        "verification_uri": verification_uri,
        "expires_in": started.expires_in,
        "interval": started.interval,
    }))
}

/// POST /oauth/device/code (form: `client_id`, `scope`, `device_name`).
pub async fn code(State(ctx): Ctx, m: Machine, body: Body) -> Response {
    if m.foreign {
        return blocked();
    }
    match ctx
        .off_runtime(move |ctx| start_sign_in(ctx, &m, body))
        .await
        .ok()
    {
        Some(Ok(started)) => answer(started),
        Some(Err(e)) => flow_refusal(&e),
        None => server_trouble(),
    }
}

/// Count a credential this server does not know on the caller's failure
/// budget (unless already spent).
fn count_unknown(ctx: &AppState, m: &Machine) {
    let ip = m.peer.source.ip();
    if !failures_exhausted(ctx, ip, Bucket::ApiKeyFail) {
        count_failure(ctx, ip, Bucket::ApiKeyFail);
    }
}

/// A credential this server does not know: counted; in the full overflow
/// window it is a 429.
fn unknown_credential(ctx: &AppState, m: &Machine, refusal: DeviceFlowError) -> DeviceFlowError {
    count_unknown(ctx, m);
    if m.deferred {
        return too_many();
    }
    refusal
}

/// A known credential's own window, under its keyed digest: nobody else's
/// traffic spends it (availability guarantee G2).
fn credential_within(ctx: &AppState, w: CredentialWindow<'_>) -> bool {
    let key = keyed_limiter_key(w.kind, w.digest);
    within(ctx, key, &[DeviceLimit::for_credential(w.kind)], true)
}

/// The token endpoint's steps after the origin check (design 6.3). A known
/// credential is charged to its own window only, under its keyed digest, so
/// no stranger can spend it.
fn grant(ctx: &AppState, m: &Machine, body: Body) -> Result<Value, DeviceFlowError> {
    service::machine_gate(ctx)?;
    let form = DeviceForm::read(m, body)?;
    let req = TokenRequest {
        grant_type: form.get("grant_type"),
        client_id: form.get("client_id"),
        device_code: form.get("device_code"),
        refresh_token: form.get("refresh_token"),
        scope: form.get("scope"),
    };
    let mut admit = |w: CredentialWindow<'_>| credential_within(ctx, w);
    match service::token(ctx, &req, &m.peer, &mut admit) {
        Ok(tokens) => Ok(serde_json::to_value(tokens).unwrap_or(Value::Null)),
        Err(e) if e.unknown_credential => Err(unknown_credential(ctx, m, e)),
        Err(e) => Err(e),
    }
}

/// POST /oauth/device/token: the device-code grant (the phone's polls) and
/// the refresh grant.
pub async fn token(State(ctx): Ctx, m: Machine, body: Body) -> Response {
    if m.foreign {
        return blocked();
    }
    match ctx.off_runtime(move |ctx| grant(ctx, &m, body)).await.ok() {
        Some(Ok(tokens)) => answer(tokens),
        Some(Err(e)) => flow_refusal(&e),
        None => server_trouble(),
    }
}

/// The revoke endpoint's steps after the origin check (design 6.4): works
/// while turned off, never refused for plain HTTP (the token has crossed
/// already; refusing would leave it working), always `{}` for a form. A
/// known token is charged to its own window only, after it was found, so
/// strangers through the tunnel (one identity) cannot keep a phone from
/// signing itself out; anything else is charged to the caller's address,
/// and an unknown token to its failure budget too.
fn revoke_token(ctx: &AppState, m: &Machine, body: Body) -> Result<(), DeviceFlowError> {
    if let Readiness::NotReady(why) = readiness(ctx) {
        return Err(DeviceFlowError::not_ready(why));
    }
    // Anything but a known token: the caller's own window, and over the
    // resource guard a 429 (G4).
    let stranger = || {
        if m.deferred || !within(ctx, m.peer.source.ip(), &[DeviceLimit::Revoke], false) {
            return Err(too_many());
        }
        Ok(())
    };
    let form = match DeviceForm::read(m, body) {
        Ok(form) => form,
        Err(e) => return stranger().and(Err(e)),
    };
    let Some(token) = form.get("token").filter(|t| !t.is_empty()) else {
        return stranger();
    };
    let client = form.get("client_id").unwrap_or("");
    let mut admit = |w: CredentialWindow<'_>| credential_within(ctx, w);
    match service::sign_out::sign_out_by_refresh(ctx, token, client, &mut admit) {
        Revoked::Locked => Err(DeviceFlowError::not_ready(
            crate::device_auth::NotReady::Locked,
        )),
        Revoked::Busy => Err(too_many()),
        Revoked::Unknown => {
            count_unknown(ctx, m);
            stranger()
        }
        Revoked::Known => Ok(()),
        Revoked::Ignored => stranger(),
    }
}

/// POST /oauth/device/revoke (form: `token`, `client_id`).
pub async fn revoke(State(ctx): Ctx, m: Machine, body: Body) -> Response {
    if m.foreign {
        return blocked();
    }
    match ctx
        .off_runtime(move |ctx| revoke_token(ctx, &m, body))
        .await
        .ok()
    {
        Some(Ok(())) => answer(json!({})),
        Some(Err(e)) => flow_refusal(&e),
        None => server_trouble(),
    }
}
