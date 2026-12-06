//! Master contract status and the symbol cache (web
//! `blueprints/master_contract_status.py`), same paths and shapes.

use crate::error::AppError;
use crate::server::envelope::json_response;
use crate::services::master_contract_service::{self, BUSY_MESSAGE};
use crate::state::AppState;
use axum::{extract::State, http::StatusCode, response::Response};
use serde_json::{json, Value};
use std::sync::Arc;

type Ctx = State<Arc<AppState>>;

fn no_broker() -> Response {
    json_response(
        StatusCode::UNAUTHORIZED,
        json!({"status": "error", "message": "No broker session found"}),
    )
}

/// The broker's master contract status in the web's shape; a failed read
/// is logged.
fn read_status(ctx: &AppState, broker: &str) -> Option<Value> {
    master_contract_service::status(ctx, broker)
        .map_err(|e| tracing::error!("Reading the master contract status failed: {}", e))
        .ok()
}

fn status_unreadable() -> Response {
    json_response(
        StatusCode::INTERNAL_SERVER_ERROR,
        json!({"status": "error", "message": "Failed to get master contract status"}),
    )
}

/// GET /api/master-contract/status
pub async fn status(State(ctx): Ctx) -> Response {
    let Some(s) = ctx.get_broker_session() else {
        return no_broker();
    };
    match read_status(&ctx, &s.broker_id) {
        Some(v) => json_response(StatusCode::OK, v),
        None => status_unreadable(),
    }
}

/// GET /api/master-contract/ready
pub async fn ready(State(ctx): Ctx) -> Response {
    let Some(s) = ctx.get_broker_session() else {
        return json_response(
            StatusCode::UNAUTHORIZED,
            json!({"ready": false, "message": "No broker session found"}),
        );
    };
    let ready = read_status(&ctx, &s.broker_id)
        .and_then(|v| v["is_ready"].as_bool())
        .unwrap_or(false);
    json_response(
        StatusCode::OK,
        json!({
            "ready": ready,
            "message": if ready { "Master contracts are ready" } else { "Master contracts not ready" },
        }),
    )
}

/// GET /api/master-contract/smart-status
pub async fn smart_status(State(ctx): Ctx) -> Response {
    let Some(s) = ctx.get_broker_session() else {
        return no_broker();
    };
    let Some(mut v) = read_status(&ctx, &s.broker_id) else {
        return status_unreadable();
    };
    let (should, reason) = master_contract_service::should_download(&ctx, &s.broker_id)
        .unwrap_or((true, "No previous download found".into()));
    let (h, m, tz) = master_contract_service::cutoff(&s.broker_id);
    v["smart_download"] = json!({
        "should_download": should,
        "reason": reason,
        "cutoff_time": format!("{:02}:{:02}", h, m),
        "cutoff_timezone": if tz == chrono_tz::UTC { "UTC" } else { "IST" },
    });
    json_response(StatusCode::OK, v)
}

/// POST /api/master-contract/download (json `force`): the smart rule
/// unless forced; a download already running is refused with 409.
pub async fn download(State(ctx): Ctx, body: Option<axum::Json<Value>>) -> Response {
    let Some(s) = ctx.get_broker_session() else {
        return no_broker();
    };
    let force = body
        .as_ref()
        .and_then(|b| b.get("force"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    // An unforced request skips only when the smart rule says so and this
    // broker's stored master is actually there and loaded (MC-03).
    if !force {
        if let Some(reason) = master_contract_service::skip_reason(&ctx, &s.broker_id) {
            return json_response(
                StatusCode::OK,
                json!({"status": "skipped", "message": reason, "should_download": false}),
            );
        }
    }
    let Some(broker) = ctx.brokers.get(&s.broker_id) else {
        return no_broker();
    };
    // Claim the broker, then reset its status and start (web
    // `try_start_master_contract_download(reset_status=True)`): a download
    // already running owns the status row, so a refused start leaves it be.
    let Some(claim) = master_contract_service::claim_and_reset(&ctx, &s.broker_id) else {
        return json_response(
            StatusCode::CONFLICT,
            json!({"status": "error", "message": BUSY_MESSAGE, "started": false}),
        );
    };
    let auth = s.auth();
    let task_ctx = Arc::downgrade(&ctx);
    // The claim travels with the task and is released when it ends, even
    // when the task is aborted before it runs.
    ctx.runtime.spawn_task(async move {
        let Some(ctx) = task_ctx.upgrade() else {
            return;
        };
        if master_contract_service::run_claimed(&ctx, &broker, &auth, claim)
            .await
            .is_ok()
        {
            // Feed clients waiting on symbols are applied now.
            ctx.bridge.resync();
        }
    });
    json_response(
        StatusCode::OK,
        json!({"status": "success", "message": "Master contract download started", "started": true}),
    )
}

/// GET /api/cache/health
pub async fn cache_health(State(ctx): Ctx) -> Response {
    json_response(StatusCode::OK, master_contract_service::cache_health(&ctx))
}

/// POST /api/cache/reload: reload the stored master into memory. Refused
/// with 409 and the reason when the stored master is another broker's
/// (MC-01): loading it would resolve symbols to the wrong instruments.
pub async fn cache_reload(State(ctx): Ctx) -> Response {
    let Some(s) = ctx.get_broker_session() else {
        return no_broker();
    };
    if ctx.runtime.claims.is_running(&s.broker_id) {
        return json_response(
            StatusCode::CONFLICT,
            json!({"status": "error", "message": BUSY_MESSAGE}),
        );
    }
    match master_contract_service::load_cached(&ctx, &s.broker_id).await {
        Ok(n) if n > 0 => {
            ctx.bridge.resync();
            json_response(
                StatusCode::OK,
                json!({
                    "status": "success",
                    "message": format!("Cache reloaded successfully for broker: {}", s.broker_id),
                }),
            )
        }
        Err(AppError::Validation(message)) => json_response(
            StatusCode::CONFLICT,
            json!({"status": "error", "message": message}),
        ),
        Ok(_) | Err(_) => json_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            json!({"status": "error", "message": "Failed to reload cache"}),
        ),
    }
}
