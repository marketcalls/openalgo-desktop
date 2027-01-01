//! Moving the Agent as a file (the web's `/agent/api/transfer/*`): what an
//! export holds and the file itself, the review of a file, and its import.
//!
//! An upload is the request's body as it is. What the trader chose travels in
//! the address (`?choices=`), as on the web, and an import names the review
//! it is for (`?review=`, the desktop's own).

use super::{answer, refused, ApiCaller, Caller, TransferCaller};
use crate::agent::reply::Refusal;
use crate::agent::transfer::archive::MAX_UPLOAD_BYTES;
use crate::agent::transfer::intake::Upload;
use crate::agent::transfer::service::{self, Asked};
use crate::server::routes::{Access, RouteSpec};
use crate::state::AppState;
use axum::{
    body::{to_bytes, Body},
    extract::{Query, State},
    http::{header, Method, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post, MethodRouter},
};
use serde::Deserialize;
use std::sync::Arc;

type Ctx = State<Arc<AppState>>;

/// A folder is sent as JSON text, at most half as large again as its files.
const MAX_FOLDER_BYTES: u64 = MAX_UPLOAD_BYTES + MAX_UPLOAD_BYTES / 2;
/// Characters of a file's name that are read.
const FILE_NAME_CHARS: usize = 300;

/// `?bot=`, `?memory=` and `?chats=` of a summary and an export.
#[derive(Deserialize)]
pub struct Wanted {
    bot: Option<String>,
    memory: Option<String>,
    chats: Option<String>,
}

/// `GET summary?bot=`: what an export would hold, counted.
pub async fn summary(
    State(ctx): Ctx,
    Caller(c): ApiCaller,
    Query(wanted): Query<Wanted>,
) -> Response {
    answer(
        service::summary(&ctx, &c.user, wanted.bot).await,
        StatusCode::OK,
    )
}

/// `GET export?bot=&memory=0&chats=1`: the agent file, with the memory and
/// without the chats unless it is asked for otherwise.
pub async fn export(
    State(ctx): Ctx,
    Caller(c): ApiCaller,
    Query(wanted): Query<Wanted>,
) -> Response {
    let memory = wanted.memory.is_none_or(|memory| memory == "1");
    let chats = wanted.chats.as_deref() == Some("1");
    match service::export(&ctx, &c.user, wanted.bot, memory, chats).await {
        Ok(made) => {
            let named = format!("attachment; filename=\"{}\"", made.file_name);
            let headers = [
                (header::CONTENT_TYPE, "application/zip".to_string()),
                (header::CONTENT_DISPOSITION, named),
                (header::CACHE_CONTROL, "no-store".to_string()),
            ];
            (headers, made.data).into_response()
        }
        Err(r) => refused(r),
    }
}

/// `GET prompt`: what to paste into another assistant.
pub async fn prompt(Caller(_): ApiCaller) -> Response {
    answer(Ok(service::prompt()), StatusCode::OK)
}

/// What a check and an import name beside the body.
#[derive(Deserialize)]
pub struct Named {
    #[serde(default)]
    file: String,
    folder: Option<String>,
    #[serde(default)]
    choices: String,
    review: Option<String>,
}

/// The upload, never more of it than an import takes.
async fn upload(named: &Named, body: Body) -> Result<Upload, Refusal> {
    let folder = named.folder.as_deref() == Some("1");
    let most = match folder {
        true => MAX_FOLDER_BYTES,
        false => MAX_UPLOAD_BYTES,
    };
    let limit = usize::try_from(most).unwrap_or(usize::MAX);
    let data = to_bytes(body, limit).await.map_err(|_| {
        let why = format!("An import is at most {} MB.", most >> 20);
        Refusal::new(413, why, None)
    })?;
    if data.is_empty() {
        return Err(Refusal::bad_request("Choose a file to import."));
    }
    let data = Vec::from(data);
    Ok(match folder {
        true => Upload::Folder(data),
        false => Upload::File(named.file.chars().take(FILE_NAME_CHARS).collect(), data),
    })
}

/// `POST check?file=&folder=&choices=`: the review of a file. Nothing is
/// stored.
pub async fn check(
    State(ctx): Ctx,
    Caller(c): TransferCaller,
    Query(named): Query<Named>,
    body: Body,
) -> Response {
    let upload = match upload(&named, body).await {
        Ok(upload) => upload,
        Err(r) => return refused(r),
    };
    let choices = named.choices;
    answer(
        service::check(&ctx, &c.user, Asked { upload, choices }).await,
        StatusCode::OK,
    )
}

/// `POST import?file=&folder=&choices=&review=`: the file imported as its
/// review said (201), or the review as it is now (409).
pub async fn import(
    State(ctx): Ctx,
    Caller(c): TransferCaller,
    Query(named): Query<Named>,
    body: Body,
) -> Response {
    let upload = match upload(&named, body).await {
        Ok(upload) => upload,
        Err(r) => return refused(r),
    };
    let asked = Asked {
        upload,
        choices: named.choices,
    };
    answer(
        service::import(&ctx, &c.user, asked, named.review).await,
        StatusCode::CREATED,
    )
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
        spec("/agent/api/transfer/summary", Method::GET, || get(summary)),
        spec("/agent/api/transfer/export", Method::GET, || get(export)),
        spec("/agent/api/transfer/prompt", Method::GET, || get(prompt)),
        spec("/agent/api/transfer/check", Method::POST, || post(check)),
        spec("/agent/api/transfer/import", Method::POST, || post(import)),
    ]
}
