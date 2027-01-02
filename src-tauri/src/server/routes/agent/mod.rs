//! The web's `blueprints/agent.py`, split by area: the chat routes
//! ([`chat`]), the conversation routes ([`conversations`]), the bots
//! ([`bots`]) and what each of them keeps ([`bot_memory`],
//! [`bot_skills`]) and did ([`bot_journal`]), the chat apps they are talked
//! to from ([`channels`]), when it asks first ([`levels`]), what a new one
//! proposes to be ([`setup`]), what waits on the trader ([`inbox`]),
//! messages sent while a conversation answers ([`follow_ups`]),
//! its summary and fresh start ([`long_chats`]), the configuration routes
//! ([`config`]: status, catalogue, models, settings), the ChatGPT plan
//! ([`chatgpt`]), web search ([`websearch`]), the voice routes ([`voice`]),
//! the connectors ([`external`]) and signing in to one
//! ([`connector_sign_in`]), what the answers used ([`usage`]), the Agent as a
//! file ([`transfer`]), and two desktop additions: the audit trail's read route
//! ([`audit`], D-006) and what a paused smart order will send ([`orders`],
//! for the approval card), and the reads a card in an answer makes
//! ([`views`]). A connector's own page in the chat is in [`apps`], and the kept
//! backtests in [`backtests`].
//! Every route needs the signed-in user and carries the session's CSRF token
//! on writes, like every page route. Two are public and have a credential of
//! their own: where the browser comes back to from a connector's sign-in
//! ([`connector_sign_in`]), and the server build's upload of a ChatGPT
//! sign-in.
//!
//! The handlers read the request, call one service in `crate::agent` and
//! shape the reply. Limits as the web: 240 requests a minute across the
//! ordinary routes, 30 a minute on the streaming ones (per caller), and a
//! 12 MB body.

pub mod apps;
pub mod audit;
pub mod backtests;
pub mod bot_journal;
pub mod bot_memory;
pub mod bot_skills;
pub mod bots;
pub mod channels;
pub mod chat;
pub mod chatgpt;
pub mod check_backs;
pub mod config;
pub mod connector_sign_in;
pub mod conversations;
pub mod external;
pub mod follow_ups;
pub mod inbox;
pub mod levels;
pub mod long_chats;
pub mod media;
pub mod orders;
pub mod routines;
pub mod setup;
pub mod skills;
pub mod transfer;
pub mod usage;
pub mod views;
pub mod voice;
pub mod watches;
pub mod webhook;
pub mod websearch;

use super::{Access, RouteSpec};
use crate::agent::reply::Refusal;
use crate::server::envelope::{json_response, EarlyReply};
use crate::server::middleware::{source_of, AuthedUser};
use crate::server::ratelimit::{Admission, Bucket};
use crate::server::silent_json::{BODY_NOT_AN_OBJECT, BODY_REQUIRED};
use crate::state::AppState;
use axum::{
    body::Bytes,
    extract::{DefaultBodyLimit, FromRequest, FromRequestParts, Request},
    http::{header, request::Parts, HeaderValue, Method, StatusCode},
    response::Response,
    routing::{delete, get, post, put, MethodRouter},
};
use serde_json::{json, Map, Value};
use std::sync::Arc;

/// The largest body a route here reads (the web's `MAX_REQUEST_BYTES`):
/// attachments travel base64 inside the JSON.
pub const MAX_REQUEST_BYTES: usize = 12_000_000;

/// The Agent's routes: chat and conversations here, then the
/// configuration routes ([`config::table`]).
pub fn table() -> Vec<RouteSpec> {
    let mut routes = chat_table();
    routes.extend(bots::table());
    routes.extend(channels::table());
    routes.extend(bot_memory::table());
    routes.extend(bot_skills::table());
    routes.extend(bot_journal::table());
    routes.extend(levels::table());
    routes.extend(setup::table());
    routes.extend(skills::table());
    routes.extend(transfer::table());
    routes.extend(config::table());
    routes.extend(chatgpt::table());
    routes.extend(websearch::table());
    routes.extend(voice::table());
    routes.extend(external::table());
    routes.extend(connector_sign_in::table());
    routes.extend(usage::table());
    routes.extend(follow_ups::table());
    routes.extend(inbox::table());
    routes.extend(check_backs::table());
    routes.extend(watches::table());
    routes.extend(routines::table());
    routes.extend(webhook::table());
    routes.extend(long_chats::table());
    routes.extend(apps::table());
    routes.extend(backtests::table());
    routes
}

/// The chat and conversation routes.
fn chat_table() -> Vec<RouteSpec> {
    let spec =
        |path: &'static str, method: Method, make: fn() -> MethodRouter<Arc<AppState>>| RouteSpec {
            path,
            method,
            access: Access::User,
            make,
        };
    vec![
        spec("/agent/api/conversations", Method::GET, || {
            get(conversations::list)
        }),
        spec("/agent/api/conversations", Method::POST, || {
            post(conversations::create).layer(DefaultBodyLimit::max(MAX_REQUEST_BYTES))
        }),
        spec("/agent/api/conversations/search", Method::GET, || {
            get(conversations::search)
        }),
        spec("/agent/api/conversations/{id}", Method::GET, || {
            get(conversations::get_one)
        }),
        spec("/agent/api/conversations/{id}", Method::DELETE, || {
            delete(conversations::delete_one)
        }),
        spec("/agent/api/conversations/{id}/model", Method::PUT, || {
            put(conversations::set_model).layer(DefaultBodyLimit::max(MAX_REQUEST_BYTES))
        }),
        spec("/agent/api/conversations/{id}/live", Method::POST, || {
            post(chat::live).layer(DefaultBodyLimit::max(MAX_REQUEST_BYTES))
        }),
        spec(
            "/agent/api/conversations/{id}/messages/{message_id}",
            Method::DELETE,
            || delete(conversations::truncate),
        ),
        spec("/agent/api/chat/stream", Method::POST, || {
            post(chat::stream).layer(DefaultBodyLimit::max(MAX_REQUEST_BYTES))
        }),
        spec("/agent/api/chat/confirm", Method::POST, || {
            post(chat::confirm).layer(DefaultBodyLimit::max(MAX_REQUEST_BYTES))
        }),
        spec("/agent/api/chat/{run_id}/cancel", Method::POST, || {
            post(chat::cancel)
        }),
        spec("/agent/api/view-data", Method::POST, || {
            post(views::read).layer(DefaultBodyLimit::max(views::MAX_BODY_BYTES))
        }),
        spec("/agent/api/views/{id}/{view}/state", Method::PUT, || {
            put(views::save_state).layer(DefaultBodyLimit::max(views::MAX_BODY_BYTES))
        }),
        spec("/agent/api/media/{chat}/{id}", Method::GET, || {
            get(media::get_one)
        }),
        spec("/agent/api/audit", Method::GET, || get(audit::list)),
        spec("/agent/api/orders/preview", Method::GET, || {
            get(orders::preview)
        }),
    ]
}

/// A refusal as the web's JSON error.
pub(crate) fn refused(r: Refusal) -> Response {
    json_response(
        StatusCode::from_u16(r.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
        r.body,
    )
}

/// The web's 429 for these routes: JSON, never the app-wide redirect.
pub(crate) fn rate_limited(retry_after: u64) -> Response {
    let mut r = json_response(
        StatusCode::TOO_MANY_REQUESTS,
        json!({
            "status": "error",
            "message": "Rate limit exceeded. Please slow down your requests.",
            "retry_after": retry_after,
        }),
    );
    if let Ok(v) = HeaderValue::from_str(&retry_after.to_string()) {
        r.headers_mut().insert(header::RETRY_AFTER, v);
    }
    r
}

/// Which of the Agent's rate limits a route counts against.
pub const API: u8 = 0;
/// The streaming routes' limit.
pub const STREAM: u8 = 1;
/// The routes that reach a provider to test it.
pub const TEST: u8 = 2;
/// The reads a card makes.
pub const VIEWS: u8 = 3;
/// What the trader picks in a view.
pub const VIEW_STATE: u8 = 4;
/// Reading a file for an import, and importing it.
pub const TRANSFER: u8 = 5;
/// The images, videos and sound of a chat.
pub const MEDIA: u8 = 6;
/// The pages of connectors in a chat.
pub const PAGES: u8 = 7;
/// What those pages ask of their connector.
pub const PAGE_ASKS: u8 = 8;
/// The kept backtests.
pub const BACKTESTS: u8 = 9;

/// The signed-in caller of a route, counted against one of the Agent's
/// rate limits first (`LIMIT`: one of those above). Match it as
/// `Caller(c): ApiCaller`.
pub struct Caller<const LIMIT: u8>(pub crate::agent::chat::Caller);

/// An ordinary route's caller (240 a minute, shared by all of them).
pub type ApiCaller = Caller<API>;
/// A streaming route's caller (30 a minute).
pub type StreamCaller = Caller<STREAM>;
/// A provider-test route's caller (12 a minute).
pub type TestCaller = Caller<TEST>;
/// The caller of a card's read (300 a minute).
pub type ViewCaller = Caller<VIEWS>;
/// The caller that keeps a view's picked values (60 a minute).
pub type ViewStateCaller = Caller<VIEW_STATE>;
/// The caller of an import or its review (20 a minute).
pub type TransferCaller = Caller<TRANSFER>;
/// The caller that loads a chat's media (600 a minute).
pub type MediaCaller = Caller<MEDIA>;
/// The caller that loads a connector's page in a chat (600 a minute).
pub type PageCaller = Caller<PAGES>;
/// The caller a connector's page asks through (120 a minute).
pub type PageAskCaller = Caller<PAGE_ASKS>;
/// The caller that reads a kept backtest (120 a minute).
pub type BacktestCaller = Caller<BACKTESTS>;

impl<const LIMIT: u8> FromRequestParts<Arc<AppState>> for Caller<LIMIT> {
    type Rejection = Response;

    async fn from_request_parts(
        parts: &mut Parts,
        ctx: &Arc<AppState>,
    ) -> Result<Self, Self::Rejection> {
        let Some(user) = parts.extensions.get::<AuthedUser>().cloned() else {
            return Err(refused(Refusal::new(401, "Not authenticated", None)));
        };
        let bucket = match LIMIT {
            STREAM => Bucket::AgentStream,
            TEST => Bucket::AgentTest,
            VIEWS => Bucket::AgentViews,
            VIEW_STATE => Bucket::AgentViewState,
            TRANSFER => Bucket::AgentTransfer,
            MEDIA => Bucket::AgentMedia,
            PAGES => Bucket::AgentPages,
            PAGE_ASKS => Bucket::AgentPageAsks,
            BACKTESTS => Bucket::AgentBacktests,
            _ => Bucket::AgentApi,
        };
        let ip = source_of(&parts.extensions).ip();
        match ctx.limiter.admit(bucket, ip, ctx.limiter.now()) {
            Admission::Allowed => {}
            Admission::Over(wait) | Admission::OverflowOver(wait) => {
                return Err(rate_limited(wait.as_secs().max(1)))
            }
        }
        Ok(Caller(crate::agent::chat::Caller {
            user: user.username,
            session: user.session_id,
            app: None,
        }))
    }
}

/// A JSON object body of at most [`MAX_REQUEST_BYTES`], refused as the web
/// refuses it (the declared length is checked before anything is read).
pub struct AgentBody(pub Map<String, Value>);

fn too_large() -> Response {
    refused(Refusal::new(
        413,
        format!(
            "The request body may be at most {} MB",
            MAX_REQUEST_BYTES / 1_000_000
        ),
        None,
    ))
}

impl FromRequest<Arc<AppState>> for AgentBody {
    type Rejection = Response;

    async fn from_request(req: Request, ctx: &Arc<AppState>) -> Result<Self, Self::Rejection> {
        let declared = req
            .headers()
            .get(header::CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<usize>().ok());
        if declared.is_some_and(|n| n > MAX_REQUEST_BYTES) {
            return Err(too_large());
        }
        let bytes = Bytes::from_request(req, ctx)
            .await
            .map_err(|_| too_large())?;
        match serde_json::from_slice::<Value>(&bytes) {
            Ok(Value::Object(m)) => Ok(AgentBody(m)),
            Ok(_) => Err(refused(Refusal::bad_request(BODY_NOT_AN_OBJECT))),
            Err(_) => Err(refused(Refusal::bad_request(BODY_REQUIRED))),
        }
    }
}

/// An id in a path, or the app's JSON 404 (the web's `<int:...>` matches
/// nothing else).
pub(crate) fn path_id(raw: &str, path: &str) -> Result<i64, EarlyReply> {
    raw.parse::<i64>()
        .map_err(|_| Box::new(crate::server::envelope::not_found(path)))
}

/// A service answer as the route's reply.
pub(crate) fn answer(r: Result<Value, Refusal>, ok: StatusCode) -> Response {
    match r {
        Ok(v) => json_response(ok, v),
        Err(e) => refused(e),
    }
}
