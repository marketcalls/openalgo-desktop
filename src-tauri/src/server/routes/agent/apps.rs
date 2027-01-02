//! A connector's own page in the trader's chat (MCP Apps; the web's
//! `blueprints/agent_apps.py`).
//!
//! - `GET /agent/api/apps/{chat}/{page}`: the page, as JSON.
//! - `GET /agent/api/apps/{chat}/{page}/frame`: the frame it runs in, the
//!   only page of OpenAlgo's that may be framed, and by OpenAlgo alone. It is
//!   behind the sign-in like the rest; the web's is open to everybody.
//! - `GET /agent/api/apps/{chat}/calls/{call}`: what one call gave it, as JSON.
//! - `POST /agent/api/apps/{chat}/rpc`: one request it makes of its connector.
//! - `POST /agent/api/apps/{chat}/link`: a link it wants opened, as the trader
//!   is shown it, or why they are not asked (the web has no such check).
//!
//! The page itself can send none of these. Its frame has no origin, so it has
//! no session and no CSRF token, and its policy names no address of
//! OpenAlgo's. The chat around it asks, and is answered as for any request of
//! the trader's.

use super::{path_id, refused, Caller, PageAskCaller, PageCaller};
use crate::agent::apps::link;
use crate::agent::apps::policy::Viewer;
use crate::agent::apps::reach::{self, INVALID_PARAMS};
use crate::agent::apps::requests::{self, PageRequest, MAX_BODY_BYTES};
use crate::agent::apps::serving::{self, FRAME_HEADERS, FRAME_PAGE};
use crate::agent::reply::Refusal;
use crate::server::envelope::json_response;
use crate::server::middleware::source_of;
use crate::server::routes::{Access, RouteSpec};
use crate::state::AppState;
use axum::{
    body::Bytes,
    extract::{rejection::BytesRejection, DefaultBodyLimit, OriginalUri, Path, State},
    http::{header, Extensions, HeaderMap, HeaderName, HeaderValue, Method, StatusCode},
    response::{Html, IntoResponse, Response},
    routing::{get, post, MethodRouter},
};
use serde_json::{json, Value};
use std::sync::Arc;

/// On every page and every call: read by the chat alone, never run and never
/// kept by the browser, so one whose views were switched off cannot come back
/// without its checks.
static AS_DATA: [(HeaderName, &str); 4] = [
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
];

pub fn table() -> Vec<RouteSpec> {
    let spec =
        |path: &'static str, method: Method, make: fn() -> MethodRouter<Arc<AppState>>| RouteSpec {
            path,
            method,
            access: Access::User,
            make,
        };
    vec![
        spec("/agent/api/apps/{chat}/{page}", Method::GET, || get(page)),
        spec("/agent/api/apps/{chat}/{page}/frame", Method::GET, || {
            get(frame)
        }),
        spec("/agent/api/apps/{chat}/calls/{call}", Method::GET, || {
            get(call)
        }),
        spec("/agent/api/apps/{chat}/rpc", Method::POST, || {
            post(ask).layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        }),
        spec("/agent/api/apps/{chat}/link", Method::POST, || {
            post(open_link).layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        }),
    ]
}

fn with(mut response: Response, headers: &[(HeaderName, &'static str)]) -> Response {
    for (name, value) in headers {
        let value = HeaderValue::from_static(value);
        response.headers_mut().insert(name, value);
    }
    response
}

/// `user` looking at a page, as the request says where from.
fn viewer(user: String, headers: &HeaderMap, from: &Extensions) -> Viewer {
    let at = headers.get(header::HOST).and_then(|at| at.to_str().ok());
    Viewer {
        user,
        here: source_of(from).is_local(),
        at: at.map(str::to_string),
    }
}

/// Answer one of the reads here, off the runtime.
async fn read<T: Send + 'static>(
    ctx: &Arc<AppState>,
    read: impl FnOnce(&AppState) -> Result<T, Refusal> + Send + 'static,
) -> Result<T, Refusal> {
    ctx.blocking(move |app| Ok(read(app)))
        .await
        .map_err(reach::failed)?
}

fn data(read: Result<Value, Refusal>) -> Response {
    match read {
        Ok(data) => {
            let body = json!({"status": "success", "data": data});
            with(json_response(StatusCode::OK, body), &AS_DATA)
        }
        Err(why) => refused(why),
    }
}

pub async fn page(
    State(ctx): State<Arc<AppState>>,
    Caller(caller): PageCaller,
    OriginalUri(uri): OriginalUri,
    Path((chat, page)): Path<(String, String)>,
    headers: HeaderMap,
    from: Extensions,
) -> Response {
    let chat = match path_id(&chat, uri.path()) {
        Ok(chat) => chat,
        Err(reply) => return *reply,
    };
    let viewer = viewer(caller.user, &headers, &from);
    let found = move |app: &AppState| serving::page(app, &viewer, chat, &page);
    data(read(&ctx, found).await)
}

pub async fn frame(
    State(ctx): State<Arc<AppState>>,
    Caller(caller): PageCaller,
    OriginalUri(uri): OriginalUri,
    Path((chat, page)): Path<(String, String)>,
    headers: HeaderMap,
    from: Extensions,
) -> Response {
    let chat = match path_id(&chat, uri.path()) {
        Ok(chat) => chat,
        Err(reply) => return *reply,
    };
    let viewer = viewer(caller.user, &headers, &from);
    let found = move |app: &AppState| serving::frame(app, &viewer, chat, &page);
    let policy = match read(&ctx, found).await {
        Ok(policy) => HeaderValue::from_str(&policy),
        Err(why) => return refused(why),
    };
    // Every host in it was read as a plain name.
    let Ok(policy) = policy else {
        return refused(reach::not_found());
    };
    let mut response = with(Html(FRAME_PAGE).into_response(), &FRAME_HEADERS);
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_SECURITY_POLICY, policy);
    response
}

pub async fn call(
    State(ctx): State<Arc<AppState>>,
    Caller(caller): PageCaller,
    OriginalUri(uri): OriginalUri,
    Path((chat, call)): Path<(String, String)>,
) -> Response {
    let chat = match path_id(&chat, uri.path()) {
        Ok(chat) => chat,
        Err(reply) => return *reply,
    };
    let given = move |app: &AppState| reach::given(app, &caller.user, chat, &call);
    data(read(&ctx, given).await)
}

pub async fn ask(
    State(ctx): State<Arc<AppState>>,
    Caller(caller): PageAskCaller,
    OriginalUri(uri): OriginalUri,
    Path(chat): Path<String>,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    let chat = match path_id(&chat, uri.path()) {
        Ok(chat) => chat,
        Err(reply) => return *reply,
    };
    let asked = body
        .map_err(|_| reach::refused(400, requests::UNREADABLE, INVALID_PARAMS))
        .and_then(|body| PageRequest::read(&body));
    let answered = match asked {
        Ok(asked) => requests::run(&ctx, &caller, chat, asked).await,
        Err(why) => Err(why),
    };
    data(answered)
}

pub async fn open_link(
    State(ctx): State<Arc<AppState>>,
    Caller(caller): PageAskCaller,
    OriginalUri(uri): OriginalUri,
    Path(chat): Path<String>,
    headers: HeaderMap,
    from: Extensions,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    let chat = match path_id(&chat, uri.path()) {
        Ok(chat) => chat,
        Err(reply) => return *reply,
    };
    let body = body.ok();
    let asked = body.and_then(|body| serde_json::from_slice::<Value>(&body).ok());
    let text = |name: &str| Some(asked.as_ref()?.get(name)?.as_str()?.to_string());
    let (Some(page), Some(named)) = (text("page"), text("url")) else {
        return refused(reach::refused(400, link::UNREADABLE, INVALID_PARAMS));
    };
    let viewer = viewer(caller.user, &headers, &from);
    let checked = move |app: &AppState| link::checked(app, &viewer, chat, &page, &named);
    data(read(&ctx, checked).await)
}
