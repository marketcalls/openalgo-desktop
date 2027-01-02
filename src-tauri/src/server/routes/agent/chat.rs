//! `/agent/api/chat`: stream a turn, resume a paused one, stop one, and
//! follow one that is running (the web's chat routes). A turn's frames
//! stream as SSE over the POST.

use super::{path_id, refused, AgentBody, ApiCaller, Caller, StreamCaller};
use crate::agent::chat as service;
use crate::agent::contract::frames::SSE_HEADERS;
use crate::agent::follow_ups::{self, Sent};
use crate::agent::stream::sse_body;
use crate::server::envelope::json_response;
use crate::state::AppState;
use axum::{
    extract::{OriginalUri, Path, State},
    http::{HeaderName, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
};
use std::sync::Arc;

type Ctx = State<Arc<AppState>>;

fn streamed(r: Result<service::Streaming, crate::agent::reply::Refusal>) -> Response {
    match r {
        Ok(s) => events(s),
        Err(e) => refused(e),
    }
}

fn events(s: service::Streaming) -> Response {
    let mut resp = Response::new(sse_body(s.frames, s.slot));
    for (k, v) in SSE_HEADERS {
        if let Ok(name) = HeaderName::from_bytes(k.as_bytes()) {
            resp.headers_mut().insert(name, HeaderValue::from_static(v));
        }
    }
    resp
}

/// `POST /agent/api/chat/stream`: one turn, as SSE, or 202 with what became
/// of the message when its conversation is answering.
pub async fn stream(
    State(ctx): Ctx,
    Caller(c): StreamCaller,
    AgentBody(body): AgentBody,
) -> Response {
    match follow_ups::send(&ctx, &c, body).await {
        Ok(Sent::Answer(s)) => events(s),
        Ok(Sent::FollowUp(v)) => json_response(StatusCode::ACCEPTED, v),
        Err(e) => refused(e),
    }
}

/// `POST /agent/api/chat/confirm`: resume a paused run, as SSE.
pub async fn confirm(
    State(ctx): Ctx,
    Caller(c): StreamCaller,
    AgentBody(body): AgentBody,
) -> Response {
    streamed(service::resume(&ctx, &c, body, None).await)
}

/// `POST /agent/api/conversations/{id}/live`: the answer being written
/// there, as SSE, or 204 when there is none.
pub async fn live(
    State(ctx): Ctx,
    Caller(c): ApiCaller,
    OriginalUri(uri): OriginalUri,
    Path(id): Path<String>,
    AgentBody(body): AgentBody,
) -> Response {
    let id = match path_id(&id, uri.path()) {
        Ok(id) => id,
        Err(r) => return *r,
    };
    match service::follow(&ctx, &c, id, &body).await {
        Ok(Some(s)) => events(s),
        Ok(None) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => refused(e),
    }
}

/// `POST /agent/api/chat/{run_id}/cancel`.
pub async fn cancel(State(ctx): Ctx, Caller(c): ApiCaller, Path(run_id): Path<String>) -> Response {
    match service::cancel(&ctx, &c, &run_id) {
        Ok(v) => json_response(StatusCode::OK, v),
        Err(e) => refused(e),
    }
}
