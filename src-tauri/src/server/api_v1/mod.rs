//! `/api/v1`: the external API (Python SDK, TradingView, Amibroker, Excel,
//! MCP), at web parity with OpenAlgo's `restx_api`.
//!
//! Every handler does the same three things: read the JSON body with the
//! web's framework errors ([`read_json_object`]), validate it with the web's
//! Marshmallow schema and answer schema failures in that endpoint's error
//! shape ([`Style`]), check the API key, then call one service and send its
//! reply unchanged. Business logic lives in `crate::services`.
//!
//! | File | Endpoints |
//! |---|---|
//! | `orders.rs` | placeorder, placesmartorder, modifyorder, cancelorder, cancelallorder, closeposition, basketorder, splitorder, optionsorder, optionsmultiorder |
//! | `account.rs` | ping, analyzer, analyzer/toggle, funds, orderbook, tradebook, positionbook, holdings, orderstatus, openposition, pnl/symbols, charges |
//! | `data.rs` | quotes, multiquotes, depth, history, intervals, ticker, symbol, search, expiry, instruments, margin |
//! | `options.rs` | optionsymbol, optionchain, syntheticfuture, optiongreeks, multioptiongreeks |
//! | `gtt.rs` | placegttorder, modifygttorder, cancelgttorder, gttorderbook |
//!
//! | `chart.rs` | chart (GET and POST) |
//! | `notify.rs` | telegram/notify, whatsapp/notify, slack/notify, discord/notify |
//! | `telegram.rs` | telegram/config, start, stop, users, broadcast, stats, preferences, webhook |
//! | `strategy.rs` | strategy/* |
//! | `sector_rotation.rs` | sectorrotation, sectorrotation/options |
//!
//! `market/holidays` and `market/timings` are served by
//! `crate::server::routes::market_calendar` and mounted here. Not served:
//! portfolio and SIP (the web's pandas backtesters, out of scope);
//! `tests/it/api_v1_inventory.rs` holds the router to the web's list with
//! those exceptions named.

mod account;
mod chart;
mod data;
mod gtt;
mod notify;
mod options;
mod orders;
mod sector_rotation;
mod strategy;
mod telegram;

use crate::events::{Event, GttKind, Mode};
use crate::server::envelope::{json_response, not_found, read_json_object, EarlyReply};
use crate::services::apikey_service::{ApiKeyService, KeyCheck};
use crate::services::core::{is_analyze, meta, safe_request, Reply, INVALID_API_KEY};
use crate::services::schema::{FieldErrors, Schema};
use crate::state::AppState;
use axum::{
    extract::Request,
    http::StatusCode,
    response::Response,
    routing::{get, post},
    Router,
};
use serde_json::{json, Map, Value};
use std::net::IpAddr;
use std::sync::Arc;

pub use crate::services::account_service::funds_payload;

/// How an endpoint reports schema failures (the web has four shapes).
#[derive(Debug, Clone, Copy)]
pub enum Style {
    /// `{"status":"error","message":{field:[msgs]}}` (read endpoints).
    Object,
    /// `{"status":"error","message":"{'field': [...]}"}` (placeorder,
    /// analyzer, margin).
    Py,
    /// As `Py`, but in analyzer mode the body carries `"mode":"analyze"` and
    /// `analyzer.error` is published; live mode publishes `order.failed`.
    PyOrder(&'static str),
    /// As `PyOrder`, with the GTT failure topics in live mode.
    PyGtt(&'static str, GttKind),
    /// `{"status":"error","message":<text>,"errors":{...}}` (options).
    Envelope(&'static str),
}

/// What the API key must prove.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Auth {
    /// A valid key and a live broker session (web `get_auth_token_broker`).
    Broker,
    /// A valid key only (web `verify_api_key`: search, expiry, instruments).
    KeyOnly,
    /// As `Broker`, but refused with 401 (the Greeks endpoints).
    Broker401,
}

/// Send a service reply as is. A placement's outcome rides along as a
/// response extension (never on the wire), so the in-process MCP dispatch
/// can tell an uncertain order from a refused one (LOG-08, MCP-01).
pub fn send(r: Reply) -> Response {
    let mut resp = json_response(
        StatusCode::from_u16(r.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
        r.body,
    );
    if let Some(p) = r.placement {
        resp.extensions_mut().insert(p);
    }
    resp
}

fn schema_error(
    ctx: &AppState,
    style: Style,
    body: &Map<String, Value>,
    e: &FieldErrors,
) -> Response {
    match style {
        Style::Object => json_response(
            StatusCode::BAD_REQUEST,
            json!({"status": "error", "message": e.to_json()}),
        ),
        Style::Py => json_response(
            StatusCode::BAD_REQUEST,
            json!({"status": "error", "message": e.to_python()}),
        ),
        Style::Envelope(msg) => json_response(
            StatusCode::BAD_REQUEST,
            json!({"status": "error", "message": msg, "errors": e.to_json()}),
        ),
        Style::PyOrder(api_type) | Style::PyGtt(api_type, _) => {
            let raw = Value::Object(body.clone());
            let msg = e.to_python();
            if is_analyze(ctx) {
                return send(crate::services::core::analyzer_error(
                    ctx, api_type, &raw, &msg, 400,
                ));
            }
            let reply = Reply::error(400, msg);
            let s = |k: &str| {
                body.get(k)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string()
            };
            let event = match style {
                Style::PyGtt(_, kind) => Event::Gtt {
                    kind,
                    meta: meta(Mode::Live, api_type, safe_request(&raw), &reply.body),
                    symbol: s("symbol"),
                    exchange: s("exchange"),
                    trigger_id: s("trigger_id"),
                    triggered_order_id: String::new(),
                },
                _ => Event::OrderFailed {
                    meta: meta(Mode::Live, api_type, safe_request(&raw), &reply.body),
                    symbol: s("symbol"),
                    exchange: s("exchange"),
                    error_message: reply.message(),
                },
            };
            ctx.bus.publish(event);
            send(reply)
        }
    }
}

/// Web rule (`get_auth_token_broker`): a valid key with no live broker
/// session is reported as an invalid key. An address that keeps sending bad
/// keys stops being checked at all for a minute (same answer, no Argon2).
///
/// Security review S-02: only a wrong key counts (a strategy polling before
/// the broker login does not lock itself out), and the trader's own machine
/// (`middleware::Source::Local`, the only source whose address is
/// loopback) is never locked out: every local program shares 127.0.0.1, so
/// one bad client would refuse all of them. Loopback stays under the
/// 100-per-second limit. A key from the URL counts like one from the body
/// (a web page's requests are refused before this, by
/// `middleware::api_rate_limit`); `/mcp` and the feed share the failure
/// budget ([`crate::server::middleware::failures_exhausted`]), which only
/// ever refuses invalid keys.
///
/// A key the caches do not know yet is checked on the blocking pool
/// ([`ApiKeyService::check_off_runtime`]); what is counted and charged is
/// decided here, in the call's own task, which carries
/// `middleware::API_CALL`.
pub async fn authorize(ctx: &AppState, key: &str, ip: IpAddr, auth: Auth) -> bool {
    use crate::server::middleware::{
        count_failure, failures_exhausted, limiter_key, API_CALL, PROXIED_CALLER,
    };
    use crate::server::ratelimit::Bucket;
    // The key first: a cached answer, else an HMAC index lookup that misses
    // for an invented key (Argon2 only on a hit). A logout that locked the
    // keys after the route's lock check refuses without counting: nothing
    // was checked (KEY-01).
    // A key the invalid-key cache already refused is not counted again
    // toward the address's tracker (web `verify_api_key`).
    let known_invalid = ctx.api_keys.get(key, std::time::Instant::now()) == Some(KeyCheck::Invalid);
    let checked = ApiKeyService::check_off_runtime(ctx, key).await;
    if checked == KeyCheck::Locked {
        return false;
    }
    if checked == KeyCheck::Invalid {
        if !known_invalid {
            let _ = API_CALL.try_with(|c| c.invalid_checked.set(true));
        }
        if !failures_exhausted(ctx, ip, Bucket::ApiKeyFail) {
            count_failure(ctx, ip, Bucket::ApiKeyFail);
        }
        // A caller in the full shared overflow window: an invalid key is
        // refused as over the limit (429).
        let _ = API_CALL.try_with(|c| {
            if c.deferred {
                c.over.set(true)
            }
        });
        return false;
    }
    // A valid key behind a tunnel is charged to its own window, never the
    // window strangers share (this computer and network devices were
    // charged per address before the handler).
    if ip == PROXIED_CALLER {
        let now = ctx.limiter.now();
        // The endpoint the rate layer set; outside it, the window of a
        // path no route serves.
        let bucket = API_CALL
            .try_with(|c| c.bucket)
            .unwrap_or_else(|_| Bucket::for_api_path(""));
        if ctx
            .limiter
            .check(bucket, limiter_key(ip, "apikey", key), now)
            .is_err()
        {
            let _ = API_CALL.try_with(|c| c.over.set(true));
            return false;
        }
    }
    auth == Auth::KeyOnly || ctx.is_broker_connected()
}

fn auth_failure(auth: Auth) -> Response {
    let status = if auth == Auth::Broker401 {
        StatusCode::UNAUTHORIZED
    } else {
        StatusCode::FORBIDDEN
    };
    json_response(
        status,
        json!({"status": "error", "message": INVALID_API_KEY}),
    )
}

/// Validate a body already read and check its key.
pub async fn check(
    ctx: &AppState,
    ip: IpAddr,
    body: &Map<String, Value>,
    schema: &Schema,
    style: Style,
    auth: Auth,
) -> Result<Value, EarlyReply> {
    let loaded = schema
        .load(body)
        .map_err(|e| schema_error(ctx, style, body, &e))?;
    let key = loaded
        .get("apikey")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if !authorize(ctx, &key, ip, auth).await {
        return Err(auth_failure(auth).into());
    }
    Ok(Value::Object(loaded))
}

/// Read the JSON body, validate it and check the key.
pub async fn load(
    ctx: &AppState,
    ip: IpAddr,
    req: Request,
    schema: &Schema,
    style: Style,
    auth: Auth,
) -> Result<Value, EarlyReply> {
    load_choosing(ctx, ip, req, schema, style, |_| auth).await
}

/// [`load`] for an endpoint whose key check depends on what is asked
/// (`history` from Historify needs no broker session).
pub async fn load_choosing(
    ctx: &AppState,
    ip: IpAddr,
    req: Request,
    schema: &Schema,
    style: Style,
    auth: impl FnOnce(&Map<String, Value>) -> Auth,
) -> Result<Value, EarlyReply> {
    let body = read_json_object(req, &()).await?;
    let auth = auth(&body);
    check(ctx, ip, &body, schema, style, auth).await
}

/// Query string as the web's `request.args` (`None` for absent keys).
fn query_map(raw: Option<String>) -> Map<String, Value> {
    let pairs: Vec<(String, String)> = raw
        .as_deref()
        .and_then(|q| serde_urlencoded::from_str(q).ok())
        .unwrap_or_default();
    let mut m = Map::new();
    for (k, v) in pairs {
        m.entry(k).or_insert(Value::String(v));
    }
    m
}

/// 404 JSON for unknown `/api/v1` paths and wrong methods (web contract:
/// wrong method is 404, not 405).
pub async fn api_not_found(req: Request) -> Response {
    not_found(req.uri().path())
}

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        // account
        .route("/api/v1/ping", post(account::ping))
        .route("/api/v1/analyzer", post(account::analyzer))
        .route("/api/v1/analyzer/toggle", post(account::analyzer_toggle))
        // market calendar (routes owned by the market-calendar module)
        .route(
            "/api/v1/market/holidays",
            post(crate::server::routes::market_calendar::holidays),
        )
        .route(
            "/api/v1/market/timings",
            post(crate::server::routes::market_calendar::timings),
        )
        .route("/api/v1/funds", post(account::funds))
        .route("/api/v1/orderbook", post(account::orderbook))
        .route("/api/v1/tradebook", post(account::tradebook))
        .route("/api/v1/positionbook", post(account::positionbook))
        .route("/api/v1/holdings", post(account::holdings))
        .route("/api/v1/orderstatus", post(account::orderstatus))
        .route("/api/v1/openposition", post(account::openposition))
        .route("/api/v1/pnl/symbols", post(account::pnl_symbols))
        .route("/api/v1/charges", post(account::charges))
        // orders
        .route("/api/v1/placeorder", post(orders::placeorder))
        .route("/api/v1/placesmartorder", post(orders::placesmartorder))
        .route("/api/v1/modifyorder", post(orders::modifyorder))
        .route("/api/v1/cancelorder", post(orders::cancelorder))
        .route("/api/v1/cancelallorder", post(orders::cancelallorder))
        .route("/api/v1/closeposition", post(orders::closeposition))
        .route("/api/v1/basketorder", post(orders::basketorder))
        .route("/api/v1/splitorder", post(orders::splitorder))
        .route("/api/v1/optionsorder", post(orders::optionsorder))
        .route("/api/v1/optionsmultiorder", post(orders::optionsmultiorder))
        // GTT
        .route("/api/v1/placegttorder", post(gtt::placegttorder))
        .route("/api/v1/modifygttorder", post(gtt::modifygttorder))
        .route("/api/v1/cancelgttorder", post(gtt::cancelgttorder))
        .route("/api/v1/gttorderbook", post(gtt::gttorderbook))
        // market data and symbols
        .route("/api/v1/quotes", post(data::quotes))
        .route("/api/v1/multiquotes", post(data::multiquotes))
        .route("/api/v1/depth", post(data::depth))
        .route("/api/v1/history", post(data::history))
        .route("/api/v1/intervals", post(data::intervals))
        .route("/api/v1/ticker/{symbol}", get(data::ticker))
        .route("/api/v1/symbol", post(data::symbol))
        .route("/api/v1/search", post(data::search))
        .route("/api/v1/expiry", post(data::expiry))
        .route("/api/v1/instruments", get(data::instruments))
        .route("/api/v1/margin", post(data::margin))
        // options analytics
        .route("/api/v1/optionsymbol", post(options::optionsymbol))
        .route("/api/v1/optionchain", post(options::optionchain))
        .route("/api/v1/syntheticfuture", post(options::syntheticfuture))
        .route("/api/v1/optiongreeks", post(options::optiongreeks))
        .route(
            "/api/v1/multioptiongreeks",
            post(options::multioptiongreeks),
        )
        // chart preferences (web restx_api/chart_api.py)
        .route(
            "/api/v1/chart",
            get(chart::get_preferences).post(chart::update_preferences),
        )
        .merge(messaging())
        // strategy module (web restx_api/strategy.py)
        .route("/api/v1/strategy/list", post(strategy::list))
        .route("/api/v1/strategy/status", post(strategy::status))
        .route("/api/v1/strategy/start", post(strategy::start))
        .route("/api/v1/strategy/stop", post(strategy::stop))
        .route("/api/v1/strategy/close_all", post(strategy::close_all))
        .route("/api/v1/strategy/close_leg", post(strategy::close_leg))
        .route("/api/v1/strategy/runs", post(strategy::runs))
        .route("/api/v1/strategy/orders", post(strategy::orders))
        .route("/api/v1/strategy/events", post(strategy::events))
        // Sector Rotation (web restx_api/sector_rotation.py)
        .route("/api/v1/sectorrotation", post(sector_rotation::rotation))
        .route("/api/v1/sectorrotation/", post(sector_rotation::rotation))
        .route(
            "/api/v1/sectorrotation/options",
            get(sector_rotation::options),
        )
}

/// Telegram, WhatsApp, Slack and Discord (web `restx_api/telegram_bot.py`,
/// `whatsapp_bot.py`, `webhook_alerts.py`).
fn messaging() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/v1/telegram/notify", post(notify::telegram_notify))
        .route(
            "/api/v1/telegram/config",
            get(telegram::config).post(telegram::update_config),
        )
        .route("/api/v1/telegram/start", post(telegram::start))
        .route("/api/v1/telegram/stop", post(telegram::stop))
        .route("/api/v1/telegram/users", get(telegram::users))
        .route("/api/v1/telegram/broadcast", post(telegram::broadcast))
        .route("/api/v1/telegram/stats", get(telegram::stats))
        .route(
            "/api/v1/telegram/preferences",
            get(telegram::preferences).post(telegram::update_preferences),
        )
        .route("/api/v1/telegram/webhook", post(telegram::webhook))
        .route("/api/v1/whatsapp/notify", post(notify::whatsapp_notify))
        // Slack and Discord (web restx_api/webhook_alerts.py)
        .route("/api/v1/slack/notify", post(notify::slack_notify))
        .route("/api/v1/discord/notify", post(notify::discord_notify))
}
