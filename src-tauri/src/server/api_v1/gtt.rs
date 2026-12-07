//! GTT endpoints (order bucket for writes).

use super::{check, load, send, Auth, Style};
use crate::brokers::common::python::truthy;
use crate::events::GttKind;
use crate::server::envelope::{error, read_json_object, read_json_value, EarlyReply};
use crate::server::middleware::ClientIp;
use crate::services::gtt_service as gtt;
use crate::services::schemas;
use crate::state::AppState;
use axum::{
    extract::{Request, State},
    http::StatusCode,
    response::Response,
};
use serde_json::{Map, Value};
use std::sync::Arc;

type Ctx = State<Arc<AppState>>;

/// The web's `request.json or {}` for a GTT cancel or modify: an object as
/// sent, an empty one for a body Python reads as false (the schema then
/// names the missing fields), and any other body refused with 400 before
/// validation, in Live and Analyze mode alike, so nothing is published for
/// it.
async fn read_gtt_body(req: Request) -> Result<Map<String, Value>, EarlyReply> {
    match read_json_value(req, &()).await? {
        Value::Object(m) => Ok(m),
        v if !truthy(Some(&v)) => Ok(Map::new()),
        _ => Err(Box::new(error(
            StatusCode::BAD_REQUEST,
            "Send the request as a JSON object.",
        ))),
    }
}

/// POST /api/v1/placegttorder
pub async fn placegttorder(State(ctx): Ctx, ClientIp(ip): ClientIp, req: Request) -> Response {
    let mut body = match read_json_object(req, &()).await {
        Ok(b) => b,
        Err(r) => return *r,
    };
    schemas::gtt_pre_load(&mut body);
    let style = Style::PyGtt("placegttorder", GttKind::Failed);
    match check(&ctx, ip, &body, schemas::place_gtt(), style, Auth::Broker).await {
        Ok(v) => send(gtt::place_gtt(&ctx, &v).await),
        Err(r) => *r,
    }
}

/// POST /api/v1/modifygttorder
pub async fn modifygttorder(State(ctx): Ctx, ClientIp(ip): ClientIp, req: Request) -> Response {
    let mut body = match read_gtt_body(req).await {
        Ok(b) => b,
        Err(r) => return *r,
    };
    schemas::gtt_pre_load(&mut body);
    let style = Style::PyGtt("modifygttorder", GttKind::ModifyFailed);
    match check(&ctx, ip, &body, schemas::modify_gtt(), style, Auth::Broker).await {
        Ok(v) => send(gtt::modify_gtt(&ctx, &v).await),
        Err(r) => *r,
    }
}

/// POST /api/v1/cancelgttorder
pub async fn cancelgttorder(State(ctx): Ctx, ClientIp(ip): ClientIp, req: Request) -> Response {
    let body = match read_gtt_body(req).await {
        Ok(b) => b,
        Err(r) => return *r,
    };
    let style = Style::PyGtt("cancelgttorder", GttKind::CancelFailed);
    match check(&ctx, ip, &body, schemas::cancel_gtt(), style, Auth::Broker).await {
        Ok(v) => send(gtt::cancel_gtt(&ctx, &v).await),
        Err(r) => *r,
    }
}

/// POST /api/v1/gttorderbook
pub async fn gttorderbook(State(ctx): Ctx, ClientIp(ip): ClientIp, req: Request) -> Response {
    match load(
        &ctx,
        ip,
        req,
        schemas::gtt_orderbook(),
        Style::Object,
        Auth::Broker,
    )
    .await
    {
        Ok(v) => {
            let status = v.get("status").and_then(Value::as_str).unwrap_or("active");
            send(gtt::gtt_orderbook(&ctx, status).await)
        }
        Err(r) => *r,
    }
}
