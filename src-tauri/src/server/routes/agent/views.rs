//! `POST /agent/api/view-data`: one read of a card in the trader's own
//! conversation (the web's `blueprints/agent_views.py`). The body is
//! `{conversation_id, tool, args}`, `tool` a name of
//! [`crate::agent::views::registry`]; the answer is `{status, data, source,
//! as_of, cached}`, or the trader's words for why it did not read, with its
//! `state`.

use super::{refused, AgentBody, Caller, ViewCaller};
use crate::agent::reply::Refusal;
use crate::agent::views::read;
use crate::agent::views::registry::ViewRefused;
use crate::server::envelope::json_response;
use crate::state::AppState;
use axum::{extract::State, http::StatusCode, response::Response};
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
                "cached": false,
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
