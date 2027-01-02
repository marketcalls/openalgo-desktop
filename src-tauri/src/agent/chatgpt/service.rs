//! What the `/agent/api/chatgpt/*` routes answer (the ChatGPT part of the
//! web's `blueprints/agent.py`), each in the web's envelope.
//!
//! No answer carries a token, a code or a state. Two carry something only
//! their caller may see: a start's page address, which goes to the browser
//! that opens it, and an import code, shown once.

use super::record;
use super::signin::{unix, SignIn};
use super::transfer::Upload;
use super::words;
use crate::agent::models::{success, truthy};
use crate::agent::reply::Refusal;
use crate::edition;
use crate::state::AppState;
use serde_json::{json, Map, Value};
use std::sync::Arc;

const STATUS_FAILED: &str = "Could not read the ChatGPT subscription status";
const START_FAILED: &str = "Could not start the ChatGPT sign-in";
const CANCEL_FAILED: &str = "Could not cancel the ChatGPT sign-in";
const SIGN_OUT_FAILED: &str = "Could not disconnect ChatGPT";
const IMPORT_FAILED: &str = "OpenAlgo could not store the ChatGPT sign-in. Try again.";
const NOT_AN_OBJECT: &str = "The request body must be a JSON object";
const UPLOAD_NOT_AN_OBJECT: &str = "The ChatGPT sign-in upload must be a JSON object.";
pub const UPLOAD_TOO_LARGE: &str = "The ChatGPT sign-in upload is too large or has no length.";

/// The largest upload of a sign-in; one is a few kilobytes.
pub const MAX_IMPORT_BYTES: usize = 65_536;

/// The program that signs in on the trader's own computer: the web's
/// `scripts/chatgpt_sign_in.py`, unchanged.
pub const SIGN_IN_TOOL: &str = include_str!("chatgpt_sign_in.py");

fn sign_in(app: &AppState, failure: &str) -> Result<Arc<SignIn>, Refusal> {
    super::sign_in_of(app).ok_or_else(|| {
        tracing::error!("The ChatGPT plan's sign-in is not installed");
        Refusal::new(500, failure, None)
    })
}

/// Where to sign in instead, for a browser on another computer: OpenAI's
/// page returns to 127.0.0.1, which is this computer only here.
const SIGN_IN_ELSEWHERE: &str = if edition::SERVER {
    words::WITH_THE_TOOL
} else {
    words::ON_THE_COMPUTER
};

/// `GET /agent/api/chatgpt/status`. `here`: the caller's browser runs on
/// this computer. `sign_in_tool` is the desktop's own field: whether this
/// build takes a sign-in made on another computer.
pub async fn status(app: &Arc<AppState>, here: bool) -> Result<Value, Refusal> {
    let plan = sign_in(app, STATUS_FAILED)?;
    let custody = plan.custody.clone();
    let (stored, reconnect) = app
        .blocking(move |c| {
            let stored = custody.stored(c)?;
            Ok((stored, record::reconnect_required(&*c.sqlite.conn()?)?))
        })
        .await
        .map_err(|_| {
            tracing::error!("{}", STATUS_FAILED);
            Refusal::new(500, STATUS_FAILED, None)
        })?;
    let mut data = record::describe(&stored, unix(app));
    let reconnect = reconnect && data["signed_in"] == json!(false);
    data.insert("reconnect_required".into(), json!(reconnect));
    data.insert("old_sign_in_removed".into(), json!(reconnect));
    data.insert("direct_sign_in".into(), json!(here));
    data.insert("sign_in_tool".into(), json!(edition::SERVER));
    data.insert("login".into(), plan.snapshot().to_json());
    Ok(success(json!({ "data": data })))
}

/// An optional body's flag: absent is no, and anything but an object is
/// refused.
pub fn flag_of(body: Option<&Value>, name: &str) -> Result<bool, Refusal> {
    match body {
        None => Ok(false),
        Some(Value::Object(m)) => Ok(m.get(name).is_some_and(truthy)),
        Some(_) => Err(Refusal::bad_request(NOT_AN_OBJECT)),
    }
}

/// `POST /agent/api/chatgpt/login`: OpenAI's page for this browser to open.
/// A sign-in already pending comes back `reused`, with the same page.
pub async fn login(app: &Arc<AppState>, here: bool, force: bool) -> Result<Value, Refusal> {
    if !here {
        return Err(Refusal::new(403, SIGN_IN_ELSEWHERE, None));
    }
    let plan = sign_in(app, START_FAILED)?;
    let started = plan.start(app, force).await.map_err(|refused| {
        tracing::error!("Sign in with ChatGPT could not start: {}", refused.message);
        let data = json!({"data": plan.snapshot().to_json()});
        Refusal::new(500, refused.message, Some(data))
    })?;
    let page = started.page.as_ref().map(|p| p.expose());
    Ok(success(json!({
        "data": started.login.to_json(),
        "authorization_url": page.unwrap_or_default(),
        "flow_id": started.login.flow_id,
        "expires_at": started.login.expires_at,
        "reused": started.reused,
    })))
}

/// `POST /agent/api/chatgpt/cancel`: idempotent; `stopped` says whether a
/// sign-in was running.
pub async fn cancel(app: &Arc<AppState>) -> Result<Value, Refusal> {
    let plan = sign_in(app, CANCEL_FAILED)?;
    let stopped = plan.cancel().await;
    Ok(success(
        json!({"data": plan.snapshot().to_json(), "stopped": stopped}),
    ))
}

/// `DELETE /agent/api/chatgpt/session`: disconnect, and with `account` drop
/// the saved registration and account too (idempotent).
pub async fn sign_out(app: &Arc<AppState>, account: bool) -> Result<Value, Refusal> {
    let plan = sign_in(app, SIGN_OUT_FAILED)?;
    match plan.sign_out(app, account).await {
        Ok(done) => Ok(success(done.to_json())),
        Err(refused) => {
            tracing::error!("Could not disconnect ChatGPT: {}", refused.message);
            Err(Refusal::new(500, refused.message, None))
        }
    }
}

/// `GET /agent/api/chatgpt/models`: the models the plan offers.
pub async fn models(app: &Arc<AppState>) -> Result<Value, Refusal> {
    let listing = super::models::plan_models(app).await;
    let data: Vec<Value> = listing.models.iter().map(|m| m.to_json()).collect();
    Ok(success(json!({
        "source": listing.source,
        "message": listing.message,
        "data": data,
    })))
}

/// `POST /agent/api/chatgpt/import-code`: a new code, in place of any
/// earlier one.
pub fn import_code(app: &AppState) -> Result<Value, Refusal> {
    let plan = sign_in(app, IMPORT_FAILED)?;
    let (code, expires_at) = plan.import_code.issue(app.now());
    tracing::info!("A ChatGPT sign-in import code was made");
    Ok(success(json!({
        "data": {"code": code.expose(), "expires_at": expires_at.timestamp()},
    })))
}

/// `POST /agent/api/chatgpt/import`, the code first: a sign-in is not read
/// until its code was spent. 403 is the only answer that is a failed
/// credential check.
pub async fn import(app: &Arc<AppState>, body: &Value) -> Result<Value, Refusal> {
    let Value::Object(body) = body else {
        return Err(Refusal::bad_request(UPLOAD_NOT_AN_OBJECT));
    };
    let plan = sign_in(app, IMPORT_FAILED)?;
    let code = body.get("code").and_then(Value::as_str).unwrap_or_default();
    if !plan.import_code.claim(code, app.now()) {
        tracing::warn!("A ChatGPT sign-in upload was refused: the import code did not match");
        return Err(Refusal::new(403, words::IMPORT_CODE_REFUSED, None));
    }
    let nothing = Map::new();
    let sent = body.get("record").and_then(Value::as_object);
    let issuer = &plan.custody.endpoints.issuer;
    let kept = match Upload::parse(sent.unwrap_or(&nothing), issuer) {
        Ok(upload) => plan.import(app, upload).await,
        Err(refused) => Err(refused),
    };
    match kept {
        Ok(()) => Ok(success(json!({
            "message": words::IMPORT_STORED,
            "data": {"plan_usage_allowed": true},
        }))),
        Err(refused) => {
            tracing::warn!("A ChatGPT sign-in upload was refused: {}", refused.message);
            let status = if refused.transient { 503 } else { 400 };
            Err(Refusal::new(status, refused.message, None))
        }
    }
}
