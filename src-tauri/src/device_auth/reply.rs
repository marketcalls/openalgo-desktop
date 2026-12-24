//! How the machine endpoints answer (design 6, revision m6): every refusal
//! in the RFC 6749 section 5.2 shape (`{"error", "error_description"}`),
//! the refusals of the outer layers included (`host_check`, the resource
//! guard, the ban), and `Cache-Control: no-store` with `Pragma: no-cache`
//! on every answer (web `blueprints/device_oauth.py`, `_error`,
//! `_no_store`).

use super::discovery::BAD_HOST;
use super::service::{DeviceFlowError, TOO_MANY_REQUESTS};
use crate::server::envelope::json_response;
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::Response;
use serde_json::json;

/// Where the machine endpoints live.
const MACHINE_PREFIX: &str = "/oauth/device/";

/// A body that is not a form, or one over the size limit (web
/// `UNREADABLE`).
pub const UNREADABLE: &str =
    "The app sent a request this server cannot read. Update the app and try again.";

/// A request the server failed to finish.
pub(super) const COULD_NOT_FINISH: &str = "The server could not finish the sign-in. Try again.";

/// `Cache-Control: no-store` and `Pragma: no-cache`: tokens and codes are
/// never kept by a cache on the way.
pub fn no_store(resp: &mut Response) {
    let h = resp.headers_mut();
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert(header::PRAGMA, HeaderValue::from_static("no-cache"));
}

/// An OAuth error answer; a 429 also says `Retry-After: 60`.
pub fn oauth_refusal(status: StatusCode, error: &str, description: &str) -> Response {
    let mut resp = json_response(
        status,
        json!({"error": error, "error_description": description}),
    );
    if status == StatusCode::TOO_MANY_REQUESTS {
        resp.headers_mut()
            .insert(header::RETRY_AFTER, HeaderValue::from_static("60"));
    }
    no_store(&mut resp);
    resp
}

/// A service refusal as sent: its status, `interval` on `slow_down`,
/// `Retry-After` when it asks for one. Its 404s (`turned_off`,
/// `server_not_ready`) are answers, not routing misses: they never count
/// toward the network ban (design revision R2.6; a phone refreshing while
/// OpenAlgo is locked overnight is not a scanner).
pub fn flow_refusal(e: &DeviceFlowError) -> Response {
    let status = StatusCode::from_u16(e.status).unwrap_or(StatusCode::BAD_REQUEST);
    let mut body = json!({"error": e.error, "error_description": e.description});
    if let (Some(interval), Some(map)) = (e.interval, body.as_object_mut()) {
        map.insert("interval".into(), json!(interval));
    }
    let mut resp = json_response(status, body);
    if let Some(secs) = e.retry_after {
        if let Ok(v) = HeaderValue::from_str(&secs.to_string()) {
            resp.headers_mut().insert(header::RETRY_AFTER, v);
        }
    }
    if status == StatusCode::NOT_FOUND {
        resp.extensions_mut()
            .insert(crate::services::monitor::HandledNotFound);
    }
    no_store(&mut resp);
    resp
}

/// The OAuth form of an outer layer's refusal of a machine endpoint
/// (`host_check`'s 400, the resource guard's 429, `run_to_end`'s 500), or
/// `None` for any other path or status, which keeps the layer's own answer.
pub(crate) fn machine_refusal(path: &str, status: StatusCode) -> Option<Response> {
    if !path.starts_with(MACHINE_PREFIX) {
        return None;
    }
    let (error, description) = match status {
        StatusCode::BAD_REQUEST => ("invalid_request", BAD_HOST),
        StatusCode::TOO_MANY_REQUESTS => ("temporarily_unavailable", TOO_MANY_REQUESTS),
        StatusCode::INTERNAL_SERVER_ERROR => ("server_error", COULD_NOT_FINISH),
        _ => return None,
    };
    Some(oauth_refusal(status, error, description))
}

/// The ban's 403 for a machine endpoint, in the OAuth form with the ban's
/// own sentence; `None` for any other path.
pub(crate) fn banned(path: &str, sentence: &str) -> Option<Response> {
    path.starts_with(MACHINE_PREFIX)
        .then(|| oauth_refusal(StatusCode::FORBIDDEN, "access_denied", sentence))
}

#[cfg(test)]
mod tests;
