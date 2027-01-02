//! What a card in an answer asks the server (the web's
//! `blueprints/agent_views.py`), in the trader's own conversation.
//!
//! - `POST /agent/api/view-data`: one read. The body is `{conversation_id,
//!   tool, args}`, `tool` a name of [`crate::agent::views::registry`] or a
//!   connector's tool ([`crate::agent::views::connector`]); the answer is
//!   `{status, data, source, as_of, cached}`, or the trader's words for why
//!   it did not read, with its `state`.
//! - `PUT /agent/api/views/{id}/{view}/state`: what the trader picked in a
//!   view of that conversation, as `{state}`
//!   ([`crate::agent::views::state`]).

use super::{path_id, refused, AgentBody, Caller, ViewCaller, ViewStateCaller};
use crate::agent::reply::Refusal;
use crate::agent::views::registry::ViewRefused;
use crate::agent::views::{read, state};
use crate::server::envelope::json_response;
use crate::state::AppState;
use axum::{
    extract::{OriginalUri, Path, State},
    http::StatusCode,
    response::Response,
};
use serde_json::{json, Value};
use std::sync::Arc;

/// The largest request a card sends.
pub const MAX_BODY_BYTES: usize = 16_384;

pub async fn read(
    State(ctx): State<Arc<AppState>>,
    Caller(caller): ViewCaller,
    AgentBody(body): AgentBody,
) -> Response {
    let conversation = body.get("conversation_id").and_then(Value::as_i64);
    let name = body.get("tool").and_then(Value::as_str).unwrap_or_default();
    match read::read(&ctx, &caller.user, conversation, name, body.get("args")).await {
        Ok(answer) => json_response(
            StatusCode::OK,
            json!({
                "status": "success",
                "data": answer.data,
                "source": answer.source,
                "as_of": answer.as_of,
                "cached": answer.cached,
            }),
        ),
        Err(ViewRefused {
            status,
            message,
            state,
        }) => refused(Refusal::new(
            status,
            message,
            Some(json!({"state": state.as_str()})),
        )),
    }
}

pub async fn save_state(
    State(ctx): State<Arc<AppState>>,
    Caller(caller): ViewStateCaller,
    OriginalUri(uri): OriginalUri,
    Path((id, view)): Path<(String, String)>,
    AgentBody(body): AgentBody,
) -> Response {
    let id = match path_id(&id, uri.path()) {
        Ok(id) => id,
        Err(reply) => return *reply,
    };
    match state::save(&ctx, &caller.user, id, view, body.get("state")).await {
        Ok(()) => json_response(StatusCode::OK, json!({"status": "success"})),
        Err(ViewRefused {
            status, message, ..
        }) => refused(Refusal::new(status, message, None)),
    }
}
