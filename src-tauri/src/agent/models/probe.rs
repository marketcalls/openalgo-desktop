//! A model's credential test (`POST /agent/api/models/<id>/test`, the web's
//! `test_model`): the cheapest real request the provider allows, streamed
//! because a run only ever streams (a test on a path the product never takes
//! can fail on a defect no trader meets, and pass over one they would), at
//! most one token, no retries, 30 seconds, every chunk read (an unread
//! stream passes a key the provider then rejects).
//!
//! A failure keeps the provider's own words, because "invalid API key" and
//! "model not found" need different fixes; only the key the request was sent
//! with is taken out of them, and they are capped at 2,000 characters. The
//! outcome is recorded on the row: a first pass makes an enabled model the
//! default when none is, a failing default hands the default on. It is the
//! outcome of the address and the key that were tested, so nothing is recorded
//! on a model that has another by then (the web records it on whatever the row
//! is now).

use super::secrets;
use super::service::model_json;
use super::store::{self, ModelRow, NOT_FOUND};
use super::success;
use crate::agent::contract::model::{
    ModelError, Pricing, ProviderAuth, ProviderCredentials, ResolvedModel,
};
use crate::agent::providers::validate_provider_config;
use crate::agent::reply::Refusal;
use crate::agent::resolver::resolve_row;
use crate::agent::run::client::StreamOpenError;
use crate::db::sqlite::write_transaction;
use crate::security::Secret;
use crate::state::AppState;
use async_trait::async_trait;
use futures_util::StreamExt;
use genai::chat::ChatRequest;
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long a test waits for the provider: long enough for a cold local
/// Ollama to load a model.
pub const TEST_TIMEOUT: Duration = Duration::from_secs(30);

/// The most of a provider's message that is stored and shown.
pub const MAX_TEST_ERROR_CHARS: usize = 2000;

/// What a passing test says.
pub const PASSED: &str = "The provider accepted the request";

/// What a test says of a model that was edited before the provider answered.
pub const CHANGED: &str =
    "This model was changed while it was being tested, so the result was not kept. Test it again.";

fn internal(e: impl std::fmt::Display) -> Refusal {
    tracing::error!("An Agent model test could not run: {}", e);
    Refusal::new(500, "The test could not be run. Try again.", None)
}

/// Before anything is sent: the answer when the row cannot be sent at all,
/// or the row that is tested and the model to send to.
enum Prepared {
    Answered(Value),
    Ready(Box<(ModelRow, ResolvedModel)>),
}

/// The web's order: a configuration the gate refuses is a failed test with
/// the row; one that cannot be turned into a request is a failed test
/// without it (the web's `litellm_kwargs` path).
fn prepare(app: &Arc<AppState>, c: &AppState, id: i64) -> Result<Prepared, Refusal> {
    let conn = c.sqlite.conn().map_err(internal)?;
    let row = store::get(&conn, id)
        .map_err(internal)?
        .ok_or_else(|| Refusal::new(404, NOT_FOUND, None))?;
    let found = secrets::describe(&conn, &row.secret_names()).map_err(internal)?;
    let has_key = row.answering_key(&found).is_some();
    if let Some(problem) = validate_provider_config(
        &row.provider_kind,
        &row.model_name,
        row.base_url.as_deref(),
        has_key,
    ) {
        record(&conn, c, &row, None, Some(problem.as_str()))?;
        let data = model_json(&conn, &row_now(&conn, id)?)?;
        return Ok(Prepared::Answered(answer(false, &problem, 0, Some(data))));
    }
    drop(conn);
    match resolve_row(app, &row) {
        Ok(model) => Ok(Prepared::Ready(Box::new((row, model)))),
        Err(e) => {
            let conn = c.sqlite.conn().map_err(internal)?;
            record(&conn, c, &row, None, Some(e.message()))?;
            Ok(Prepared::Answered(answer(false, e.message(), 0, None)))
        }
    }
}

fn row_now(conn: &rusqlite::Connection, id: i64) -> Result<ModelRow, Refusal> {
    store::get(conn, id)
        .map_err(internal)?
        .ok_or_else(|| Refusal::new(404, NOT_FOUND, None))
}

/// Record the outcome of a test of `tested` (an error, or a pass), in one
/// transaction with the look at what the model is now. Not recorded, and
/// false, when it is no longer what was tested: another address, another key
/// than the one `sent`, or another model that was given a deleted one's id.
fn record(
    conn: &rusqlite::Connection,
    c: &AppState,
    tested: &ModelRow,
    sent: Option<&SentKey>,
    error: Option<&str>,
) -> Result<bool, Refusal> {
    let tx = write_transaction(conn).map_err(internal)?;
    let now = row_now(&tx, tested.id)?;
    let unchanged = now.provider_kind == tested.provider_kind
        && now.model_name == tested.model_name
        && now.base_url == tested.base_url
        && sent.is_none_or(|sent| sent.is_still(answering_key(&tx, c, &now).as_ref()));
    if !unchanged {
        return Ok(false);
    }
    let recorded = store::record_test(&tx, tested.id, error.is_none(), error, c.now())
        .and_then(|()| tx.commit().map_err(|e| e.to_string()));
    if let Err(e) = recorded {
        tracing::warn!("An Agent model test result could not be recorded: {}", e);
    }
    Ok(true)
}

/// The key the next request of `row` would be sent with.
fn answering_key(conn: &rusqlite::Connection, c: &AppState, row: &ModelRow) -> Option<Secret> {
    let found = secrets::describe(conn, &row.secret_names()).ok()?;
    secrets::get(conn, &c.security, &row.answering_key(&found)?.name)
}

fn answer(ok: bool, message: &str, latency_ms: u64, data: Option<Value>) -> Value {
    let mut body = json!({ "ok": ok, "message": message, "latency_ms": latency_ms });
    if let Some(d) = data {
        body["data"] = d;
    }
    success(body)
}

/// `POST /agent/api/models/<id>/test`. Always 200 once the model exists:
/// `ok` says whether the provider accepted the request.
pub async fn test(app: &Arc<AppState>, id: i64) -> Result<Value, Refusal> {
    test_within(app, id, TEST_TIMEOUT).await
}

/// [`test`] with its own time limit (a test of the limit).
pub async fn test_within(app: &Arc<AppState>, id: i64, limit: Duration) -> Result<Value, Refusal> {
    let ctx = app.clone();
    let prepared = app
        .blocking(move |c| Ok(prepare(&ctx, c, id)))
        .await
        .map_err(internal)??;
    let (tested, mut model) = match prepared {
        Prepared::Answered(body) => return Ok(body),
        Prepared::Ready(ready) => *ready,
    };
    let sent = Arc::new(SentKey::new(model.credentials.clone()));
    model.credentials = sent.clone();
    let started = Instant::now();
    let outcome = send(app, &model, limit).await;
    let latency_ms = started.elapsed().as_millis() as u64;
    let error = outcome.err().map(|text| clean(sent.key().as_ref(), text));
    if let Some(error) = &error {
        tracing::warn!(
            "Agent model {} failed its credential test: {}",
            model.display_name,
            error
        );
    }
    // A plan's sign-in is not a key of the model's and is renewed as it is used.
    let sent = (model.pricing != Pricing::Subscription).then_some(sent);
    app.blocking(move |c| {
        let conn = c.sqlite.conn()?;
        Ok(finish(
            &conn,
            c,
            &tested,
            sent.as_deref(),
            error,
            latency_ms,
        ))
    })
    .await
    .map_err(internal)?
}

/// Record what the provider said, and answer with it and the model as it is
/// now.
fn finish(
    conn: &rusqlite::Connection,
    c: &AppState,
    tested: &ModelRow,
    sent: Option<&SentKey>,
    error: Option<String>,
    latency_ms: u64,
) -> Result<Value, Refusal> {
    let kept = record(conn, c, tested, sent, error.as_deref())?;
    let data = model_json(conn, &row_now(conn, tested.id)?)?;
    let (ok, message) = match &error {
        _ if !kept => (false, CHANGED),
        Some(error) => (false, error.as_str()),
        None => (true, PASSED),
    };
    Ok(answer(ok, message, latency_ms, Some(data)))
}

/// One request, capped at one token, every chunk read, within the limit.
async fn send(app: &Arc<AppState>, model: &ResolvedModel, limit: Duration) -> Result<(), String> {
    let client = app.agent.client()?;
    let exchange = async {
        let opened = client
            .stream_with(model, ChatRequest::from_user("ping"), None, |o| {
                o.with_max_tokens(1)
            })
            .await
            .map_err(|e| match e {
                StreamOpenError::Credentials(e) => e.message().to_string(),
                StreamOpenError::Provider(e) => provider_text(&e),
            })?;
        let mut stream = opened.stream;
        while let Some(event) = stream.next().await {
            event.map_err(|e| provider_text(&e))?;
        }
        Ok(())
    };
    match tokio::time::timeout(limit, exchange).await {
        Ok(result) => result,
        Err(_) => {
            let secs = limit.as_secs().max(1);
            Err(format!(
                "The provider did not answer within {} second{}",
                secs,
                if secs == 1 { "" } else { "s" }
            ))
        }
    }
}

/// The provider's own words: the `error.message` of a JSON error body when
/// there is one, else the body, else the error as genai reports it. A
/// ChatGPT plan's usage error is told as the web tells it.
fn provider_text(e: &genai::Error) -> String {
    // A streamed request's refusal arrives wrapped in the stream's error.
    if let genai::Error::WebStream { error, .. } = e {
        if let Some(inner) = error.downcast_ref::<genai::Error>() {
            return provider_text(inner);
        }
    }
    let failure = crate::agent::run::errors::read_genai_error(e);
    // Only the code of a plan's usage error names it.
    if let Some(sentence) = crate::agent::chatgpt::words::plan_error(&failure.text) {
        return sentence.to_string();
    }
    let parsed: Option<Value> = serde_json::from_str(failure.text.trim()).ok();
    let from_json = parsed.as_ref().and_then(|v| {
        v.pointer("/error/message")
            .or_else(|| v.pointer("/message"))
            .or_else(|| v.pointer("/error"))
            .and_then(Value::as_str)
            .map(str::to_string)
    });
    from_json
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| {
            if failure.text.trim().is_empty() {
                e.to_string()
            } else {
                failure.text
            }
        })
}

/// What a test's request took.
enum Sent {
    Nothing,
    /// The model has no key (a local server).
    Keyless,
    Key(Secret),
}

/// A model's credentials, keeping the key the test was sent with. By the time
/// the provider answers, the stored key may be another, or the model may have
/// moved to a server this one's key is not read for.
struct SentKey {
    credentials: Arc<dyn ProviderCredentials>,
    sent: Mutex<Sent>,
}

impl SentKey {
    fn new(credentials: Arc<dyn ProviderCredentials>) -> SentKey {
        SentKey {
            credentials,
            sent: Mutex::new(Sent::Nothing),
        }
    }

    /// The key that was sent; none when nothing was, or the model has none.
    fn key(&self) -> Option<Secret> {
        match &*self.sent.lock() {
            Sent::Key(key) => Some(key.clone()),
            _ => None,
        }
    }

    /// Whether `now` is what was sent: the same key, or none both times. A
    /// test that sent nothing says nothing about a key.
    fn is_still(&self, now: Option<&Secret>) -> bool {
        match &*self.sent.lock() {
            Sent::Nothing => true,
            Sent::Keyless => now.is_none(),
            Sent::Key(key) => now.is_some_and(|now| now.expose() == key.expose()),
        }
    }
}

#[async_trait]
impl ProviderCredentials for SentKey {
    async fn fetch(&self) -> Result<ProviderAuth, ModelError> {
        let auth = self.credentials.fetch().await?;
        *self.sent.lock() = auth.key.clone().map_or(Sent::Keyless, Sent::Key);
        Ok(auth)
    }
}

/// The shortest key that is cut out of a message. A shorter one is found in
/// ordinary words, and what is left around it would give it away.
const MIN_CUT: usize = 8;

/// What is shown for a message that quotes a key too short to cut out.
const QUOTES_KEY: &str =
    "The provider refused the request. Its message is not shown, because the API key is in it.";

/// The key taken out of the provider's words (it may quote the one it was
/// sent), as it is and as JSON writes it, secret-shaped text too, and the
/// length capped.
fn clean(key: Option<&Secret>, text: String) -> String {
    let mut text = text;
    if let Some(key) = key.filter(|k| !k.expose().is_empty()) {
        let written = Value::from(key.expose()).to_string();
        let inner = written.strip_prefix('"').and_then(|w| w.strip_suffix('"'));
        let escaped = Secret::new(inner.unwrap_or_default());
        for form in [&escaped, key] {
            if form.len() >= MIN_CUT {
                text = text.replace(form.expose(), "[redacted]");
            } else if text.contains(form.expose()) {
                return QUOTES_KEY.into();
            }
        }
    }
    let text = crate::agent::redact::redact_text(&text);
    text.chars().take(MAX_TEST_ERROR_CHARS).collect()
}

#[cfg(test)]
mod tests;
