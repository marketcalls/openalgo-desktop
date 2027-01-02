//! Moving the Agent through its routes, as a page does (ported from the
//! web's `test_agent_transfer.py`, `test_agent_transfer_safety.py` and
//! `test_agent_bot_file.py`).

mod automations;
mod chat_apps;
mod export;
mod files;
mod forgotten;
mod import;
mod keys;
mod merge;
mod reports;
mod review;

use crate::agent::bots::memory::{self, State};
use crate::agent::bots::store::{self as bots, Owner};
use crate::agent::bots::Bot;
use crate::agent::chat::tests::{harness, Harness};
use crate::state::AppState;
use crate::zip::{build, read_all};
use axum::body::Body;
use axum::http::StatusCode;
use http_body_util::BodyExt;
use serde_json::{json, Map, Value};
use tower::ServiceExt;

const USER: &str = "trader";
const API: &str = "/agent/api/transfer";
/// What the web's own exporter wrote from a made-up agent (see its README).
const WEB_EXPORT: &[u8] = include_bytes!("../../../tests/fixtures/agent/transfer/web_export.zip");

async fn desk() -> Harness {
    harness(vec![]).await
}

fn of(bot: Option<i64>) -> Owner {
    Owner {
        user: USER.into(),
        bot,
    }
}

fn bots_of(app: &AppState) -> Vec<Bot> {
    bots::list(&app.sqlite.conn().unwrap(), USER).unwrap()
}

fn memory_of(app: &AppState, bot: Option<i64>) -> State {
    memory::store::read(&app.sqlite.conn().unwrap(), &of(bot)).unwrap()
}

/// A number the store answers.
fn counted(app: &AppState, sql: &str) -> i64 {
    let conn = app.sqlite.conn().unwrap();
    conn.query_row(sql, [], |r| r.get(0)).unwrap()
}

/// The rows an import writes to, all together.
fn rows(app: &AppState) -> i64 {
    counted(
        app,
        "SELECT (SELECT COUNT(*) FROM ag_bot) + (SELECT COUNT(*) FROM ag_memory)
              + (SELECT COUNT(*) FROM ag_memory_change) + (SELECT COUNT(*) FROM ag_skill)
              + (SELECT COUNT(*) FROM ag_skill_change) + (SELECT COUNT(*) FROM ag_uploaded_skill)
              + (SELECT COUNT(*) FROM ag_mcp_server) + (SELECT COUNT(*) FROM ag_conversation)
              + (SELECT COUNT(*) FROM ag_message) + (SELECT COUNT(*) FROM ag_imported_call)
              + (SELECT COUNT(*) FROM ag_transfer) + (SELECT COUNT(*) FROM ag_from_file)
              + (SELECT COUNT(*) FROM ag_setting) + (SELECT COUNT(*) FROM ag_routine)
              + (SELECT COUNT(*) FROM ag_watch)",
    )
}

/// A file is read twenty times a minute at most: the next minute.
fn a_minute_later(h: &Harness) {
    let limiter = &h.ctx().limiter;
    limiter.freeze(Some(limiter.now() + std::time::Duration::from_secs(61)));
}

/// A zip of `parts`, a text as it is and anything else as JSON.
fn zipped(parts: &[(&str, Value)]) -> Vec<u8> {
    let texts: Vec<(&str, String)> = parts
        .iter()
        .map(|(path, part)| match part {
            Value::String(text) => (*path, text.clone()),
            part => (*path, part.to_string()),
        })
        .collect();
    let files: Vec<(&str, &[u8])> = texts.iter().map(|(p, t)| (*p, t.as_bytes())).collect();
    build(&files)
}

fn manifest() -> Value {
    json!({"format": "openalgo.agent", "version": 1, "openalgo_version": "3.0.0",
           "exported_at": "2026-07-02T05:00:00+00:00", "scope": "all", "chats": true})
}

/// An agent file of these parts.
fn agent_file(parts: &[(&str, Value)]) -> Vec<u8> {
    let mut all = vec![("manifest.json", manifest())];
    all.extend(parts.iter().cloned());
    zipped(&all)
}

/// A bot's first part, with `profile` and `switches` over a plain one's.
fn bot_part(profile: Value, switches: Value) -> Value {
    let mut all = json!({
        "name": "Options desk", "description": "Weekly options",
        "instructions": "Keep answers short.", "color": "teal", "face_color": "black",
        "shape": "hexagon", "toolkits": null, "connectors": [],
    });
    let given: Map<String, Value> = profile.as_object().cloned().unwrap_or_default();
    all.as_object_mut().unwrap().extend(given);
    json!({"key": "bot-1", "builtin": false, "profile": all, "switches": switches})
}

/// Every part of an archive, by its path.
fn unzipped(data: &[u8]) -> Vec<(String, String)> {
    let parts = read_all(data, u64::MAX).unwrap().into_iter();
    parts
        .map(|(path, text)| (path, String::from_utf8(text).unwrap()))
        .collect()
}

fn part(data: &[u8], path: &str) -> Value {
    let parts = unzipped(data);
    let (_, text) = parts.iter().find(|(name, _)| name == path).unwrap();
    serde_json::from_str(text).unwrap()
}

/// The file the export route answers, with its headers.
async fn exported(h: &Harness, query: &str) -> (axum::http::HeaderMap, Vec<u8>) {
    let request = h.request("GET", &format!("{}/export{}", API, query), None);
    let answered = crate::server::app(h.ctx().clone());
    let answered = answered.oneshot(request).await.unwrap();
    assert_eq!(answered.status(), StatusCode::OK);
    let headers = answered.headers().clone();
    let body = answered.into_body().collect().await.unwrap().to_bytes();
    (headers, body.to_vec())
}

/// Send `data` as a page does.
async fn sent(
    h: &Harness,
    route: &str,
    query: &[(&str, &str)],
    data: impl Into<Body>,
) -> (StatusCode, Value) {
    let query = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(query)
        .finish();
    let path = format!("{}/{}?{}", API, route, query);
    let (mut head, _) = h.request("POST", &path, None).into_parts();
    let kind = axum::http::HeaderValue::from_static("application/octet-stream");
    head.headers.insert(axum::http::header::CONTENT_TYPE, kind);
    let request = axum::http::Request::from_parts(head, data.into());
    let (status, body) = h.call(request).await;
    (status, serde_json::from_str(&body).unwrap_or(Value::Null))
}

/// The review of a file, which must be readable.
async fn reviewed(h: &Harness, file: &[u8], choices: &Value) -> Value {
    let choices = choices.to_string();
    let query = [("file", "agent.zip"), ("choices", choices.as_str())];
    let (status, body) = sent(h, "check", &query, file.to_vec()).await;
    assert_eq!(status, StatusCode::OK, "{}", body);
    body["data"].clone()
}

/// A file imported as its review says; what the trader reads after it.
async fn imported(h: &Harness, file: &[u8], choices: &Value) -> Value {
    let review = reviewed(h, file, choices).await;
    assert_eq!(review["blocked"], Value::Null);
    let (status, body) = import_as(h, file, choices, &review).await;
    assert_eq!(status, StatusCode::CREATED, "{}", body);
    body["data"].clone()
}

/// The answer to importing what `review` shows.
async fn import_as(
    h: &Harness,
    file: &[u8],
    choices: &Value,
    review: &Value,
) -> (StatusCode, Value) {
    let choices = choices.to_string();
    let query = [
        ("file", "agent.zip"),
        ("choices", choices.as_str()),
        ("review", review["review"].as_str().unwrap()),
    ];
    sent(h, "import", &query, file.to_vec()).await
}

/// Why `file` is refused: the same at its review and at its import, with
/// nothing stored.
async fn refused(h: &Harness, file: &[u8]) -> String {
    let before = rows(h.ctx());
    let (status, body) = sent(h, "check", &[("file", "agent.zip")], file.to_vec()).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{}", body);
    let query = [("file", "agent.zip"), ("review", "00")];
    let (_, again) = sent(h, "import", &query, file.to_vec()).await;
    assert_eq!(again, body);
    assert_eq!(rows(h.ctx()), before);
    body["message"].as_str().unwrap().to_string()
}
