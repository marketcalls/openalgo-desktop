//! API key page (web `blueprints/apikey.py`). Desktop server settings
//! live in `routes::settings`.

use crate::server::envelope::{is_json, json_response};
use crate::server::middleware::User;
use crate::server::routes::webui::no_store;
use crate::services::apikey_service::ApiKeyService;
use crate::state::AppState;
use axum::{
    body::Bytes,
    extract::{FromRequest, Request, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde_json::{json, Map, Value};
use std::sync::Arc;

type Ctx = State<Arc<AppState>>;

/// GET /apikey (Accept: application/json). Returns the key to the signed-in
/// session only, as the web does: the frontend sends it in `/api/v1` bodies.
/// Never cached (security review SEC-06).
pub async fn get_apikey(State(ctx): Ctx, User(u): User) -> Response {
    let key = match ApiKeyService::current(&ctx) {
        Ok(k) => k,
        Err(e) => return e.into_response(),
    };
    // `null` when there is no key or its mode could not be read, never a
    // guessed `auto` (web openalgo#2702).
    let mode = key
        .as_ref()
        .and_then(|_| ApiKeyService::order_mode(&ctx).as_stored());
    no_store(json_response(
        StatusCode::OK,
        json!({
            "login_username": u.username,
            "has_api_key": key.is_some(),
            "api_key": key.as_ref().map(|k| k.expose()),
            "order_mode": mode,
        }),
    ))
}

/// What the trader reads when a POST to the API Key page is not a JSON
/// object (web `_account_and_body`, openalgo#2699).
const UNREADABLE_BODY: &str = "The request could not be read. Reload the page and try again.";

/// What the trader reads when a POST names another account (web, 403).
const ANOTHER_ACCOUNT: &str =
    "This request names an account other than the one signed in. Reload the page and try again.";

const INVALID_MODE: &str = "Invalid mode. Must be \"auto\" or \"semi_auto\"";

fn page_refusal(status: StatusCode, message: &str) -> Response {
    json_response(status, json!({"error": message}))
}

/// A POST to the API Key page that is refused before anything changes.
struct PageRefusal {
    status: StatusCode,
    message: &'static str,
}

impl IntoResponse for PageRefusal {
    fn into_response(self) -> Response {
        page_refusal(self.status, self.message)
    }
}

/// The JSON object a POST to the API Key page carries, or the web's
/// refusal (`_account_and_body`, openalgo#2699). The account changed is
/// always the signed-in one: a `user_id`, which pages from earlier releases
/// send with the signed-in name, is accepted only when it names exactly
/// that account, and nothing is changed when it names any other. A signed
/// out request never gets here: `require_user` answers 401 before the body
/// is read.
async fn page_body(
    account: &str,
    req: Request,
    what: &str,
) -> Result<Map<String, Value>, PageRefusal> {
    let refused = |status, message: &'static str| {
        tracing::warn!("{} refused: {}", what, message);
        PageRefusal { status, message }
    };
    if !is_json(&req) {
        return Err(refused(StatusCode::BAD_REQUEST, UNREADABLE_BODY));
    }
    let bytes = Bytes::from_request(req, &())
        .await
        .map_err(|_| refused(StatusCode::BAD_REQUEST, UNREADABLE_BODY))?;
    let Ok(Value::Object(body)) = serde_json::from_slice::<Value>(&bytes) else {
        return Err(refused(StatusCode::BAD_REQUEST, UNREADABLE_BODY));
    };
    if body
        .get("user_id")
        .is_some_and(|named| named.as_str() != Some(account))
    {
        return Err(refused(StatusCode::FORBIDDEN, ANOTHER_ACCOUNT));
    }
    Ok(body)
}

/// POST /apikey (json: `{}`) -> a new key for the signed-in account.
pub async fn regenerate(State(ctx): Ctx, User(u): User, req: Request) -> Response {
    if let Err(refused) = page_body(&u.username, req, "API key regeneration").await {
        return refused.into_response();
    }
    let c2 = ctx.clone();
    let name = u.username.clone();
    match tokio::task::spawn_blocking(move || ApiKeyService::regenerate(&c2, &name)).await {
        Ok(Ok(key)) => {
            tracing::info!("API key regenerated");
            no_store(json_response(
                StatusCode::OK,
                json!({
                    "message": "API key updated successfully.",
                    "api_key": key.expose(),
                    "key_id": 1,
                }),
            ))
        }
        _ => json_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            json!({"error": "Failed to update API key"}),
        ),
    }
}

/// POST /apikey/mode (json: `{"mode": "auto" | "semi_auto"}`), for the
/// signed-in account. The mode is exactly one of the two strings: nothing
/// is trimmed, lowered or converted (web openalgo#2699).
pub async fn set_mode(State(ctx): Ctx, User(u): User, req: Request) -> Response {
    let body = match page_body(&u.username, req, "Order mode change").await {
        Ok(body) => body,
        Err(refused) => return refused.into_response(),
    };
    let Some(mode) = body
        .get("mode")
        .and_then(Value::as_str)
        .filter(|m| matches!(*m, "auto" | "semi_auto"))
    else {
        tracing::warn!("Order mode change refused: not auto or semi_auto");
        return page_refusal(StatusCode::BAD_REQUEST, INVALID_MODE);
    };
    match ApiKeyService::set_order_mode(&ctx, mode) {
        Ok(true) => json_response(
            StatusCode::OK,
            json!({"message": format!("Order mode updated to {}", mode), "mode": mode}),
        ),
        _ => json_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            json!({"error": "Failed to update order mode"}),
        ),
    }
}
