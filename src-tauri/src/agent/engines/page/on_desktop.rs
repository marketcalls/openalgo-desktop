//! The page's requests where engines run.
//!
//! SECURITY: which program an engine is, its tests and its switch to on are
//! for the computer OpenAlgo runs on alone ([`only_here`]). A session opened
//! from another device over the network or a tunnel, or a stolen one, would
//! name any program of this computer and have it started as the trader.
//! Anyone signed in may look and switch an engine off.

use super::snapshot::{self, Now};
use crate::agent::chat::Caller;
use crate::agent::contract::frames::ErrorKind;
use crate::agent::engines::programs::find::{Around, Found};
use crate::agent::engines::rows;
use crate::agent::engines::safety::{self, Asked};
use crate::agent::engines::spec::Spec;
use crate::agent::engines::standing::{self, NotReady};
use crate::agent::engines::store::{self, Kept, Tested};
use crate::agent::events;
use crate::agent::models::service::model_json;
use crate::agent::reply::Refusal;
use crate::db::sqlite::write_transaction;
use crate::state::AppState;
use serde_json::{json, Map, Value};
use std::path::Path;
use std::sync::Arc;
use tokio::sync::oneshot;

type Body = Map<String, Value>;

const UNREADABLE: &str = "OpenAlgo could not read the engines. Try again.";
/// To a page opened on another device, in the place of its controls.
const ELSEWHERE: &str = "Open OpenAlgo on the computer it runs on to change this.";
/// The longest path that is looked at.
const PATH_CHARS: usize = 1024;

fn unreadable(e: impl std::fmt::Display) -> Refusal {
    tracing::error!("The AI engines could not be read: {}", e);
    Refusal::new(500, UNREADABLE, None)
}

fn refused(not: NotReady) -> Refusal {
    let status = match not.kind {
        ErrorKind::Internal => 500,
        ErrorKind::Limit => 409,
        _ => 400,
    };
    Refusal::new(status, not.why, None)
}

fn only_here(from_here: bool) -> Result<(), Refusal> {
    match from_here {
        true => Ok(()),
        false => Err(Refusal::new(403, ELSEWHERE, None)),
    }
}

fn success(data: Value, message: Option<String>) -> Value {
    let mut answer = json!({"status": "success", "data": data});
    if let Some(message) = message {
        answer["message"] = json!(message);
    }
    answer
}

fn spec_of(app: &AppState, kind: &str) -> Result<&'static Spec, Refusal> {
    let found = app.agent.engines().spec(app, kind);
    found.ok_or_else(|| Refusal::new(404, "Unknown engine.", None))
}

/// `GET /agent/api/engines`. Nothing waits for a look: the first one begins
/// with the first request, and the page asks again while it runs.
pub async fn list(app: &Arc<AppState>, from_here: bool) -> Result<Value, Refusal> {
    let engines = app.agent.engines();
    let specs = engines.setting(app).specs;
    if specs.iter().any(|s| engines.known.of(s.kind).is_none()) && !engines.known.is_looking() {
        look(app, false);
    }
    let mut all = Vec::new();
    for &spec in specs {
        all.push(snapshot_of(app, spec).await?);
    }
    let listing = json!({
        "engines": all,
        "refreshing": engines.is_looking(),
        "run_as": null,
        "docker": null,
        "command_shell": super::commands::SHELL,
        "not_here": null,
        "elsewhere": (!from_here).then_some(ELSEWHERE),
    });
    Ok(success(listing, None))
}

async fn snapshot_of(app: &Arc<AppState>, spec: &'static Spec) -> Result<Value, Refusal> {
    let kept: Kept = standing::kept(app, spec).await.map_err(refused)?;
    let engines = app.agent.engines();
    let now = Now {
        testing: engines.testing.lock().contains(spec.kind),
        looking: engines.is_looking(),
    };
    let look = engines.known.of(spec.kind);
    Ok(snapshot::of(spec, look.as_ref(), &kept, now))
}

/// Look for every engine, and tell the pages when that is done.
fn look(app: &Arc<AppState>, at_once: bool) {
    let own = app.clone();
    app.agent.engines().begin_look(at_once, async move {
        if let Err(e) = own.agent.engines().look(&own).await {
            tracing::error!("The AI engines could not be looked for: {}", e);
        }
        events::engines_changed(&own);
    });
}

/// `POST /agent/api/engines/refresh`: look again.
pub async fn check_again(app: &Arc<AppState>) -> Result<Value, Refusal> {
    look(app, false);
    Ok(success(json!({"refreshing": true}), None))
}

/// `PUT /agent/api/engines/<kind>`: `{enabled}` alone, or `{cli_path}` alone,
/// which is null for the program OpenAlgo finds.
pub async fn change(
    app: &Arc<AppState>,
    from_here: bool,
    kind: &str,
    body: &Body,
) -> Result<Value, Refusal> {
    let switches_off = body.len() == 1 && body.get("enabled") == Some(&json!(false));
    only_here(from_here || switches_off)?;
    let spec = spec_of(app, kind)?;
    let message = match (body.get("enabled"), body.get("cli_path"), body.len()) {
        (Some(on), None, 1) => {
            let on = on.as_bool().ok_or_else(|| {
                let title = spec.title;
                Refusal::bad_request(format!(
                    "Say whether {title} is on for chats with true or false."
                ))
            })?;
            switch(app, spec, on).await?
        }
        (None, Some(path), 1) => give_path(app, spec, path).await?,
        _ => {
            return Err(Refusal::bad_request(
                "Send either the chat switch or the program path for an engine.",
            ))
        }
    };
    events::engines_changed(app);
    Ok(success(snapshot_of(app, spec).await?, Some(message)))
}

/// On only as what passed the safety test.
async fn switch(app: &Arc<AppState>, spec: &'static Spec, on: bool) -> Result<String, Refusal> {
    let kept = standing::kept(app, spec).await.map_err(refused)?;
    let able = Kept {
        enabled: true,
        ..kept
    };
    if let Some(why) = standing::refusal_of(&able, spec).filter(|_| on) {
        return Err(Refusal::bad_request(why));
    }
    let saved = app.blocking(move |c| store::switch(&*c.sqlite.conn()?, spec.kind, on, c.now()));
    let title = spec.title;
    match saved.await.map_err(unreadable)? {
        true if on => Ok(format!("{title} is on for chats.")),
        true => Ok(format!("{title} is off for chats.")),
        false => Err(Refusal::bad_request(format!(
            "Run the safety test for {title} first."
        ))),
    }
}

/// Use the program the trader names, once it has said that it is this engine.
async fn give_path(
    app: &Arc<AppState>,
    spec: &'static Spec,
    path: &Value,
) -> Result<String, Refusal> {
    let title = spec.title;
    let typed = match path {
        Value::Null => "",
        Value::String(path) if path.chars().count() <= PATH_CHARS => path.trim(),
        _ => {
            return Err(Refusal::bad_request(format!(
                "Enter the full path to {title}'s program on this computer."
            )))
        }
    };
    let given = (!typed.is_empty()).then(|| typed.to_string());
    let message = match &given {
        None => format!("{title} goes back to the automatic search."),
        Some(path) => found_at(app, spec, path).await?,
    };
    let saved = app.blocking(move |c| {
        store::give_path(&*c.sqlite.conn()?, spec.kind, given.as_deref(), c.now())
    });
    saved.await.map_err(unreadable)?;
    app.agent.engines().known.forget();
    look(app, true);
    Ok(message)
}

/// What the trader reads of the program at the path they gave.
async fn found_at(app: &AppState, spec: &'static Spec, path: &str) -> Result<String, Refusal> {
    let title = spec.title;
    let engines = app.agent.engines();
    let setting = engines.setting(app);
    let searched = engines.known.of(spec.kind).map(|look| look.path);
    let around = Around {
        errand: &setting.programs.errand(),
        here: &setting.here,
        path: &searched.unwrap_or_default(),
    };
    match around.find(spec, Some(Path::new(path))).await {
        Found::Ready(program) => Ok(format!("{title} {} is used from there.", program.version)),
        Found::TooOld(program) => Err(Refusal::bad_request(format!(
            "{title} {} is too old for OpenAlgo, which needs {} or newer.",
            program.version, spec.oldest
        ))),
        Found::Missing => Err(Refusal::bad_request(format!(
            "No program was found at {path}."
        ))),
        Found::Unusable(_, why) | Found::NotOffered(why) => Err(Refusal::bad_request(why)),
    }
}

/// Begin the safety test. It goes on when the page is left.
fn begin_test(
    app: &Arc<AppState>,
    spec: &'static Spec,
    asked: Asked,
) -> Result<oneshot::Receiver<Result<Tested, NotReady>>, Refusal> {
    let (told, answer) = oneshot::channel();
    let own = app.clone();
    let began = app.agent.engines().begin_test(spec.kind, async move {
        let tested = safety::test(&own, spec, &asked).await;
        drop(told.send(tested));
    });
    match began {
        true => Ok(answer),
        false => Err(Refusal::new(409, safety::already_running(spec.title), None)),
    }
}

/// Which model a request names, null for the engine's own choice.
fn model_of(spec: &Spec, body: &Body) -> Result<Option<String>, Refusal> {
    let listed = |id: &str| rows::about(spec.kind).is_some_and(|e| e.label(Some(id)).is_some());
    match body.get("model") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(id)) if listed(id) => Ok(Some(id.clone())),
        Some(_) => Err(Refusal::bad_request(format!(
            "Choose one of the models {} lists, or its default model.",
            spec.title
        ))),
    }
}

fn asked(caller: &Caller, model: Option<String>) -> Asked {
    Asked {
        user: caller.user.clone(),
        session: caller.session.clone(),
        model,
    }
}

/// `POST /agent/api/engines/<kind>/test`: answers once the test has ended,
/// which can take three minutes.
pub async fn test(
    app: &Arc<AppState>,
    from_here: bool,
    caller: &Caller,
    kind: &str,
    body: &Body,
) -> Result<Value, Refusal> {
    only_here(from_here)?;
    let spec = spec_of(app, kind)?;
    let model = model_of(spec, body)?;
    let answer = begin_test(app, spec, asked(caller, model.clone()))?;
    let tested = answer.await.map_err(|_| {
        let why = "The safety test was stopped before it ended. Run Test again.";
        Refusal::new(409, why, None)
    })?;
    let tested = tested.map_err(refused)?;
    let data = json!({
        "result": tested.result,
        "message": tested.message,
        "model": model,
        "reached": true,
        "snapshot": snapshot_of(app, spec).await?,
    });
    Ok(success(data, Some(tested.message)))
}

/// `POST /agent/api/engines/<kind>/set-up` `{step, test}`: the one step there
/// is, its safety test. Answers at once; the page follows it.
pub async fn set_up(
    app: &Arc<AppState>,
    from_here: bool,
    caller: &Caller,
    kind: &str,
    body: &Body,
) -> Result<Value, Refusal> {
    only_here(from_here)?;
    let spec = spec_of(app, kind)?;
    if body.get("step") != Some(&json!("test")) {
        let why = "Load this page again, then press Set up.";
        return Err(Refusal::bad_request(why));
    }
    let now = snapshot_of(app, spec).await?;
    if now["set_up_step"] == "test" {
        // Another page's press came first: this one shows how it stands.
        drop(begin_test(app, spec, asked(caller, None)));
    }
    Ok(success(snapshot_of(app, spec).await?, None))
}

/// `POST /agent/api/engines/<kind>/models` `{model}`: one of its models among
/// the trader's, null for its own choice.
pub async fn add_model(app: &Arc<AppState>, kind: &str, body: &Body) -> Result<Value, Refusal> {
    let spec = spec_of(app, kind)?;
    if body.len() != 1 || !body.contains_key("model") {
        return Err(Refusal::bad_request(format!(
            "Name the {} model to add, or null for its default.",
            spec.title
        )));
    }
    let model = model_of(spec, body)?;
    let kept = standing::kept(app, spec).await.map_err(refused)?;
    if let Some(why) = standing::refusal_of(&kept, spec) {
        return Err(Refusal::bad_request(why));
    }
    let added = app.blocking(move |c| Ok(added(c, spec, model.as_deref())));
    let data = added.await.map_err(unreadable)??;
    let name = data["display_name"].as_str().unwrap_or(spec.title);
    let message = format!("{name} is added. Pick it in the Agent chat.");
    Ok(success(data.clone(), Some(message)))
}

fn added(app: &AppState, spec: &Spec, model: Option<&str>) -> Result<Value, Refusal> {
    let engine = rows::about(spec.kind).ok_or_else(|| unreadable("no such engine"))?;
    let conn = app.sqlite.conn().map_err(unreadable)?;
    let tx = write_transaction(&conn).map_err(unreadable)?;
    if rows::is_added(&tx, engine, model).map_err(unreadable)? {
        let why = format!("That {} model is already in the list.", engine.title);
        return Err(Refusal::new(409, why, None));
    }
    let row = rows::add(&tx, engine, model, app.now()).map_err(Refusal::bad_request)?;
    tx.commit().map_err(unreadable)?;
    model_json(&conn, &row)
}

#[cfg(test)]
mod tests;
