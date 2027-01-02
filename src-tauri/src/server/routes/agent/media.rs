//! The images, videos and sound of a chat (the web's
//! `blueprints/agent_media.py`).
//!
//! `GET /agent/api/media/{chat}/{id}` is one kept file; `?download=1` saves
//! it. The chat loads every item from here, so the page never asks the host
//! it came from for anything.
//!
//! - Only the chat's owner gets it; another's chat answers as a missing one.
//! - It is looked up by its row, and the id has to be one the store makes
//!   before a path is built from it.
//! - It cannot run as a page: its kept type, `nosniff`, and a policy of its
//!   own that loads nothing and gives it no origin.
//! - No other site may embed it, and nothing keeps a copy: the web lets the
//!   browser keep one for a day, which would outlive its chat.

use super::{path_id, refused, MediaCaller};
use crate::agent::media::serving::{self, Sending, Wanted};
use crate::agent::reply::Refusal;
use crate::state::AppState;
use axum::{
    extract::{OriginalUri, Path, Query, State},
    http::{header, HeaderMap, HeaderName, HeaderValue, StatusCode},
    response::Response,
};
use std::collections::HashMap;
use std::sync::Arc;

const NOT_FOUND: &str = "That file is not in this chat.";

static ALWAYS: [(HeaderName, &str); 5] = [
    (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
    (
        header::CONTENT_SECURITY_POLICY,
        "default-src 'none'; sandbox",
    ),
    (
        HeaderName::from_static("cross-origin-resource-policy"),
        "same-origin",
    ),
    (header::CACHE_CONTROL, "private, no-store"),
    (header::ACCEPT_RANGES, "bytes"),
];

pub async fn get_one(
    State(ctx): State<Arc<AppState>>,
    super::Caller(caller): MediaCaller,
    OriginalUri(uri): OriginalUri,
    Path((chat, id)): Path<(String, String)>,
    Query(asked): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> Response {
    let chat = match path_id(&chat, uri.path()) {
        Ok(chat) => chat,
        Err(reply) => return *reply,
    };
    // A part of another version would be asked for with `If-Range`. There is
    // none: the whole file is sent, as for any mark that is not ours.
    let range = headers.get(header::RANGE).and_then(|v| v.to_str().ok());
    let range = range.filter(|_| !headers.contains_key(header::IF_RANGE));
    let range = range.map(str::to_string);
    let open = move |c: &AppState| serving::open(c, &caller.user, chat, &id, range.as_deref());
    match ctx.blocking(open).await {
        Ok(Some(sending)) => sent(sending, asked.get("download").is_some_and(|d| d == "1")),
        Ok(None) => refused(Refusal::new(404, NOT_FOUND, None)),
        Err(e) => {
            tracing::warn!("A kept file of a chat could not be read: {}", e);
            refused(Refusal::new(404, NOT_FOUND, None))
        }
    }
}

fn sent(sending: Sending, download: bool) -> Response {
    let (size, name) = (sending.size, sending.kept.name());
    let (status, length, range) = match sending.wanted {
        Wanted::Whole => (StatusCode::OK, size, None),
        Wanted::Part(first, many) => {
            let range = format!("bytes {}-{}/{}", first, first + many - 1, size);
            (StatusCode::PARTIAL_CONTENT, many, Some(range))
        }
        Wanted::Beyond => {
            let range = format!("bytes */{}", size);
            (StatusCode::RANGE_NOT_SATISFIABLE, 0, Some(range))
        }
    };
    let mime = sending.kept.media.mime;
    let mut response = Response::new(sending.body());
    *response.status_mut() = status;
    let headers = response.headers_mut();
    for (name, value) in &ALWAYS {
        headers.insert(name, HeaderValue::from_static(value));
    }
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    headers.insert(header::CONTENT_LENGTH, HeaderValue::from(length));
    let saved = download.then(|| format!("attachment; filename=\"{}\"", name));
    let said = [
        (header::CONTENT_RANGE, range),
        (header::CONTENT_DISPOSITION, saved),
    ];
    for (name, value) in said {
        if let Some(value) = value.and_then(|v| HeaderValue::from_str(&v).ok()) {
            headers.insert(name, value);
        }
    }
    response
}
