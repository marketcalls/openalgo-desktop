//! The skills of a bot's Skills settings (the web's routes):
//! `/agent/api/bots/{bot}/skills-on`, which are on for it, and
//! `/agent/api/skills/uploaded`, the ones the trader uploads for every bot.

use super::{answer, refused, AgentBody, ApiCaller, Caller, MAX_REQUEST_BYTES};
use crate::agent::reply::Refusal;
use crate::agent::skills::service;
use crate::server::routes::{Access, RouteSpec};
use crate::state::AppState;
use axum::{
    body::Body,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::{header, Method, StatusCode},
    response::{IntoResponse, Response},
    routing::{delete, get, post, put, MethodRouter},
};
use std::collections::HashMap;
use std::sync::Arc;

type Ctx = State<Arc<AppState>>;
/// `?file=`, what the uploaded file is called.
type FileName = Query<HashMap<String, String>>;

/// The largest upload: a pack unpacks to at most 1 MB, so its zip is smaller.
const MAX_UPLOAD_BYTES: usize = 2_000_000;

/// `GET skills-on`: every skill, whether it is on for the bot, and what it
/// costs a message.
pub async fn of_bot(State(ctx): Ctx, Caller(c): ApiCaller, Path(bot): Path<String>) -> Response {
    answer(service::of_bot(&ctx, &c.user, &bot).await, StatusCode::OK)
}

/// `PUT skills-on`: turn on exactly the skills the body names.
pub async fn turn_on(
    State(ctx): Ctx,
    Caller(c): ApiCaller,
    Path(bot): Path<String>,
    AgentBody(body): AgentBody,
) -> Response {
    answer(
        service::turn_on(&ctx, &c.user, &bot, &body).await,
        StatusCode::OK,
    )
}

/// The uploaded file, never more of it than a skill may be.
async fn file(body: Body) -> Result<Vec<u8>, Refusal> {
    let data = axum::body::to_bytes(body, MAX_UPLOAD_BYTES)
        .await
        .map_err(|_| Refusal::new(413, "A skill file is at most 2 MB", None))?;
    if data.is_empty() {
        return Err(Refusal::bad_request(
            "Choose a .zip of the skill folder, or its SKILL.md.",
        ));
    }
    Ok(data.into())
}

fn named(Query(mut query): FileName) -> String {
    query.remove("file").unwrap_or_default()
}

/// `POST uploaded?file=`: a new skill, off for every bot (201).
pub async fn add(State(ctx): Ctx, Caller(_): ApiCaller, name: FileName, body: Body) -> Response {
    match file(body).await {
        Ok(data) => answer(
            service::add(&ctx, named(name), data).await,
            StatusCode::CREATED,
        ),
        Err(r) => refused(r),
    }
}

/// `PUT uploaded/{name}?file=`: a new version of it, on where it is on.
pub async fn replace(
    State(ctx): Ctx,
    Caller(_): ApiCaller,
    Path(skill): Path<String>,
    name: FileName,
    body: Body,
) -> Response {
    match file(body).await {
        Ok(data) => answer(
            service::replace(&ctx, skill, named(name), data).await,
            StatusCode::OK,
        ),
        Err(r) => refused(r),
    }
}

/// `GET uploaded/{name}`: the skill with the text of each file.
pub async fn show(State(ctx): Ctx, Caller(_): ApiCaller, Path(name): Path<String>) -> Response {
    answer(service::uploaded(&ctx, name).await, StatusCode::OK)
}

/// `GET uploaded/{name}/download`: the skill as a `.zip`.
pub async fn download(State(ctx): Ctx, Caller(_): ApiCaller, Path(name): Path<String>) -> Response {
    let (file, zip) = match service::download(&ctx, name).await {
        Ok(found) => found,
        Err(r) => return refused(r),
    };
    let headers = [
        (header::CONTENT_TYPE, "application/zip".to_string()),
        (
            header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"{}\"", file),
        ),
        (header::CACHE_CONTROL, "no-store".to_string()),
    ];
    (headers, zip).into_response()
}

/// `DELETE uploaded/{name}`: gone, and off for every bot.
pub async fn remove(State(ctx): Ctx, Caller(_): ApiCaller, Path(name): Path<String>) -> Response {
    answer(service::delete(&ctx, name).await, StatusCode::OK)
}

pub fn table() -> Vec<RouteSpec> {
    let spec =
        |path: &'static str, method: Method, make: fn() -> MethodRouter<Arc<AppState>>| RouteSpec {
            path,
            method,
            access: Access::User,
            make,
        };
    vec![
        spec("/agent/api/bots/{bot}/skills-on", Method::GET, || {
            get(of_bot)
        }),
        spec("/agent/api/bots/{bot}/skills-on", Method::PUT, || {
            put(turn_on).layer(DefaultBodyLimit::max(MAX_REQUEST_BYTES))
        }),
        spec("/agent/api/skills/uploaded", Method::POST, || post(add)),
        spec("/agent/api/skills/uploaded/{name}", Method::GET, || {
            get(show)
        }),
        spec("/agent/api/skills/uploaded/{name}", Method::PUT, || {
            put(replace)
        }),
        spec("/agent/api/skills/uploaded/{name}", Method::DELETE, || {
            delete(remove)
        }),
        spec(
            "/agent/api/skills/uploaded/{name}/download",
            Method::GET,
            || get(download),
        ),
    ]
}
