//! The `/api/v1` gate: device tokens beside the API key (web
//! `utils/device_auth/api_gate.py`; design 7). A route layer inside
//! `middleware::api_rate_limit`, which has already refused a foreign
//! origin, counted the caller's window and answered 503 while locked.
//!
//! **Which path a request takes.** The request runs exactly as before when
//! there is no `Authorization: Bearer` header (the quiet path: one header
//! read), when it names an API key anywhere (`X-API-KEY`, an `apikey` query
//! parameter or JSON field; the Bearer header is then ignored, never
//! verified), and for `OPTIONS`.
//!
//! **The device path**: the guard (`device_auth::guard`) for the scope the
//! scope map gives, then the account's own API key is put where the
//! endpoint reads it, so every service, analyzer mode, the sandbox and the
//! order logs behave for a device exactly as for the key. The key is read
//! for the request and dropped after the rewrite; it never reaches a
//! header, a log or the outer layers, which already ran on the original
//! request.
//!
//! - `scope_map`: what each endpoint needs from a device.
//! - `substitute`: where a key is looked for and where the account's goes.

pub mod scope_map;
pub mod substitute;

use self::scope_map::{normalize_rule, required_scope, Required};
use self::substitute::DeviceBody;
use super::guard::{self, DeviceIdentity, DeviceRefusal, CHECK_FAILED};
use super::network::Peer;
use super::{audit, service, Scope};
use crate::security::secret::Secret;
use crate::server::envelope::error;
use crate::server::middleware::{count_failure, failures_exhausted, source_of, API_CALL};
use crate::server::ratelimit::Bucket;
use crate::server::source::ThroughBuiltInTunnel;
use crate::services::apikey_service::ApiKeyService;
use crate::services::monitor::NotAnInvalidKey;
use crate::state::AppState;
use axum::body::{Body, Bytes};
use axum::extract::{MatchedPath, Request, State};
use axum::http::{header, request::Parts, HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::Response;
use serde_json::json;
use std::sync::Arc;
use std::time::Instant;

pub const NO_API_KEY: &str =
    "Create your API key on the API Key page; signed-in devices use it on the server.";
pub const NOT_AN_OBJECT: &str =
    "The app sent a request this server cannot read. Update the app and try again.";

/// One device request as the gate judges it.
struct DeviceCall {
    required: Required,
    /// The endpoint as audited: the route in the map's syntax.
    endpoint: String,
    peer: Peer,
    token: String,
    /// The device's body, read once.
    body: DeviceBody,
    is_get: bool,
}

impl DeviceCall {
    fn of(parts: &Parts, token: String, body: DeviceBody) -> DeviceCall {
        let rule = parts
            .extensions
            .get::<MatchedPath>()
            .map(|m| m.as_str().to_string())
            .unwrap_or_else(|| parts.uri.path().to_string());
        let tunnel = parts.extensions.get::<ThroughBuiltInTunnel>().is_some();
        DeviceCall {
            required: required_scope(&rule, parts.method.as_str()),
            endpoint: normalize_rule(&rule),
            peer: Peer::new(source_of(&parts.extensions), tunnel),
            token,
            body,
            is_get: parts.method == Method::GET,
        }
    }
}

/// An admitted device request: who it is, the key to put in, and its body.
struct Admitted {
    identity: DeviceIdentity,
    key: Secret,
    body: serde_json::Map<String, serde_json::Value>,
}

/// The route layer on every `/api/v1` route.
pub async fn gate(State(ctx): State<Arc<AppState>>, req: Request, next: Next) -> Response {
    if req.method() == Method::OPTIONS {
        return next.run(req).await;
    }
    let Some(token) = guard::bearer_token(req.headers()).map(str::to_string) else {
        return next.run(req).await;
    };
    if substitute::key_outside_body(req.headers(), req.uri()) {
        return next.run(req).await;
    }
    let (parts, body) = req.into_parts();
    let Ok(bytes) = axum::body::to_bytes(body, crate::config::BODY_LIMIT_BYTES).await else {
        return error(StatusCode::PAYLOAD_TOO_LARGE, "The request is too large.");
    };
    let parsed = DeviceBody::parse(&bytes);
    if parsed.names_api_key() {
        return next
            .run(Request::from_parts(parts, Body::from(bytes)))
            .await;
    }
    let started = Instant::now();
    let call = DeviceCall::of(&parts, token, parsed);
    let (endpoint, write) = (
        call.endpoint.clone(),
        call.required == Required::Scope(Scope::WriteOrders),
    );
    let worker = ctx.clone();
    let decided = tokio::task::spawn_blocking(move || decide(&worker, call)).await;
    let admitted = match decided {
        Ok(Ok(a)) => a,
        Ok(Err(refusal)) => return refuse(&ctx, &parts, &refusal),
        Err(_) => return guard::refusal_response(&server_trouble()),
    };
    let audit_of = write.then(|| WriteAudit {
        device_id: admitted.identity.grant_id.clone(),
        jti: admitted.identity.jti.clone(),
        endpoint,
        params_hash: substitute::params_hash(&admitted.body),
        started,
    });
    let Some(req) = with_key(parts, admitted) else {
        return guard::refusal_response(&server_trouble());
    };
    let mut resp = next.run(req).await;
    resp.extensions_mut().insert(NotAnInvalidKey);
    if let Some(entry) = audit_of {
        entry.write(&ctx, resp.status());
    }
    resp
}

fn server_trouble() -> DeviceRefusal {
    DeviceRefusal {
        status: StatusCode::INTERNAL_SERVER_ERROR,
        error: "server_error",
        message: CHECK_FAILED.into(),
        scope: None,
        junk: false,
        device_id: None,
        audited: None,
    }
}

/// The device path's checks, on the blocking pool: the guard, the body, the
/// account's key; a refusal of a genuine token is audited here, and an
/// admitted device's use is recorded (at most once a minute).
fn decide(ctx: &AppState, call: DeviceCall) -> Result<Admitted, DeviceRefusal> {
    let refused = |r: DeviceRefusal| {
        guard::record_refusal(ctx, &r, &call.peer.address, &call.endpoint);
        r
    };
    let identity = guard::authenticate(ctx, call.required, Some(&call.token)).map_err(refused)?;
    let body = if call.is_get {
        Some(serde_json::Map::new())
    } else {
        call.body.into_object()
    };
    let refuse = |status, error, message, audited| {
        DeviceRefusal::for_device(status, error, message, &identity, audited)
    };
    let Some(body) = body else {
        return Err(refuse(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            NOT_AN_OBJECT,
            None,
        ));
    };
    let key = match ApiKeyService::current(ctx) {
        Ok(Some(key)) => key,
        Ok(None) => {
            let r = refuse(
                StatusCode::FORBIDDEN,
                "insufficient_scope",
                NO_API_KEY,
                Some("no_api_key"),
            );
            guard::record_refusal(ctx, &r, &call.peer.address, &call.endpoint);
            return Err(r);
        }
        Err(e) => {
            tracing::error!("Could not read the API key for a signed-in device: {}", e);
            return Err(server_trouble());
        }
    };
    service::devices::touch(ctx, &identity.grant_id, &call.peer.address, "api");
    Ok(Admitted {
        identity,
        key,
        body,
    })
}

/// Refuse a device request. A junk token counts on the caller's failure
/// budget (unless already spent), and in the full overflow window it is
/// answered as over the limit, as an invalid API key is
/// (`api_v1::authorize`).
fn refuse(ctx: &AppState, parts: &Parts, refusal: &DeviceRefusal) -> Response {
    if refusal.junk {
        let ip = source_of(&parts.extensions).ip();
        if !failures_exhausted(ctx, ip, Bucket::ApiKeyFail) {
            count_failure(ctx, ip, Bucket::ApiKeyFail);
        }
        let _ = API_CALL.try_with(|c| {
            if c.deferred {
                c.over.set(true)
            }
        });
    }
    guard::refusal_response(refusal)
}

/// The request with the account's key where the endpoint reads it: a GET's
/// query, any other method's JSON body. The key is dropped here.
fn with_key(mut parts: Parts, admitted: Admitted) -> Option<Request> {
    let Admitted {
        identity,
        key,
        body,
    } = admitted;
    let body = if parts.method == Method::GET {
        parts.uri = substitute::uri_with_key(&parts.uri, key.expose())?;
        Body::empty()
    } else {
        let bytes = Bytes::from(substitute::body_with_key(body, key.expose()));
        parts.headers.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/json"),
        );
        parts
            .headers
            .insert(header::CONTENT_LENGTH, HeaderValue::from(bytes.len()));
        Body::from(bytes)
    };
    drop(key);
    parts.extensions.insert(identity);
    Some(Request::from_parts(parts, body))
}

/// `api.write` for a trading call, written after the answer (web
/// `_audit_write`) by a task the app owns, on the blocking pool.
struct WriteAudit {
    device_id: String,
    jti: String,
    endpoint: String,
    params_hash: String,
    started: Instant,
}

impl WriteAudit {
    fn write(self, ctx: &Arc<AppState>, status: StatusCode) {
        let fields = audit::fields([
            ("device_id", json!(self.device_id)),
            ("jti", json!(self.jti)),
            ("endpoint", json!(self.endpoint)),
            ("status", json!(status.as_u16())),
            ("params_hash", json!(self.params_hash)),
            (
                "duration_ms",
                json!(self.started.elapsed().as_millis() as u64),
            ),
        ]);
        let worker = ctx.clone();
        ctx.spawn(async move {
            let _ = tokio::task::spawn_blocking(move || {
                audit::audit(&worker, "api.write", None, fields)
            })
            .await;
        });
    }
}
