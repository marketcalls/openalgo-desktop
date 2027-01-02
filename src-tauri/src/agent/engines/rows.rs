//! An engine among the trader's models: each of its models is a row of
//! `ag_provider_model` of the kind [`KIND`], so a chat, a bot and the model
//! menu choose one as they choose any model. A row has no key and no address,
//! and is made by the Engines page and the menu alone. Only a chat is answered
//! by one (`resolver`).

use crate::agent::contract::model::{
    ModelCapabilities, ModelError, NoCredentials, Pricing, ResolvedModel,
};
use crate::agent::models::store::{self, Answer, ModelRow, NewModel};
use crate::state::AppState;
use chrono::{DateTime, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use std::sync::Arc;

pub const KIND: &str = "engine";

/// What a row names for the program's own choice of model.
const ITS_OWN: &str = "default";
const ITS_OWN_LABEL: &str = "its default model";

/// What a request to add one by hand is told.
pub const ADDED_ELSEWHERE: &str =
    "Set an engine up on the Engines page, then pick it in a chat's model menu.";

/// What an edit of more than these is told.
pub const ONLY_THESE: &str =
    "An AI engine's model can be renamed, switched on or off, or given a reasoning effort only.";

/// What of an engine is the same on every computer, a server included.
#[derive(Debug, PartialEq, Eq)]
pub struct About {
    pub kind: &'static str,
    pub title: &'static str,
    /// It can be told how hard to think.
    pub efforts: bool,
    /// It reads PDF files that ride with a question.
    pub pdfs: bool,
    /// Its models, newest first: what its program calls one, and its name.
    pub models: &'static [(&'static str, &'static str)],
}

/// Every engine, in the page's order.
pub const ABOUT: &[About] = &[About {
    kind: "claude_code",
    title: "Claude Code",
    efforts: true,
    pdfs: true,
    models: &[
        ("claude-fable-5-2", "Claude Fable 5.2"),
        ("claude-fable-5-1", "Claude Fable 5.1"),
        ("claude-fable-5", "Claude Fable 5"),
        ("claude-opus-5-5", "Claude Opus 5.5"),
        ("claude-opus-5-5[1m]", "Claude Opus 5.5 (1M)"),
        ("claude-opus-5", "Claude Opus 5"),
        ("claude-sonnet-5-5", "Claude Sonnet 5.5"),
        ("claude-sonnet-5", "Claude Sonnet 5"),
        ("claude-haiku-5-5", "Claude Haiku 5.5"),
        ("claude-haiku-4-5", "Claude Haiku 4.5"),
    ],
}];

pub fn about(kind: &str) -> Option<&'static About> {
    ABOUT.iter().find(|engine| engine.kind == kind)
}

/// The engine as the trader reads it.
pub fn title(kind: &str) -> &'static str {
    about(kind).map_or("another AI engine", |engine| engine.title)
}

impl About {
    /// What the registry calls one of its models; none is the program's own
    /// choice.
    pub fn row_name(&self, model: Option<&str>) -> String {
        format!("{}/{}", self.kind, model.unwrap_or(ITS_OWN))
    }

    pub fn label(&self, model: Option<&str>) -> Option<&'static str> {
        let Some(model) = model else {
            return Some(ITS_OWN_LABEL);
        };
        let listed = self.models.iter().find(|(id, _)| *id == model);
        listed.map(|(_, label)| *label)
    }
}

/// The engine of a row, and which of its models: none is the program's own
/// choice. None for a row of anything else.
pub fn of<'a>(provider: &str, model_name: &'a str) -> Option<(&'static About, Option<&'a str>)> {
    let (kind, model) = model_name.split_once('/').filter(|_| provider == KIND)?;
    Some((about(kind)?, Some(model).filter(|model| *model != ITS_OWN)))
}

/// The engines a chat can be given to now: on, past their safety test, and not
/// known to be signed out.
#[cfg(feature = "desktop")]
pub fn offered(app: &AppState, conn: &Connection) -> crate::error::Result<Vec<&'static About>> {
    use super::{sign_in::SignIn, store};
    let known = &app.agent.engines().known;
    let mut offered = Vec::new();
    for engine in ABOUT {
        let out = known
            .of(engine.kind)
            .is_some_and(|look| look.sign_in == SignIn::Out);
        let kept = store::read(conn, engine.kind)?;
        if !out && kept.enabled && kept.confinement == store::Confinement::Confined {
            offered.push(engine);
        }
    }
    Ok(offered)
}

#[cfg(not(feature = "desktop"))]
pub fn offered(_: &AppState, _: &Connection) -> crate::error::Result<Vec<&'static About>> {
    Ok(Vec::new())
}

fn row_of(conn: &Connection, name: &str) -> crate::error::Result<Option<i64>> {
    let sql = "SELECT id FROM ag_provider_model WHERE provider_kind = ?1 AND model_name = ?2";
    let found = conn.query_row(sql, params![KIND, name], |r| r.get(0));
    Ok(found.optional()?)
}

/// Whether one of an engine's models is among the trader's.
#[cfg(feature = "desktop")]
pub fn is_added(
    conn: &Connection,
    engine: &About,
    model: Option<&str>,
) -> crate::error::Result<bool> {
    Ok(row_of(conn, &engine.row_name(model))?.is_some())
}

/// The row of one of an engine's models, added when there is none. The
/// caller has made sure that the engine is ready, which is a row's test.
/// Inside the caller's transaction.
pub fn add(
    conn: &Connection,
    engine: &About,
    model: Option<&str>,
    now: DateTime<Utc>,
) -> Answer<ModelRow> {
    let Some(label) = engine.label(model) else {
        return Err(format!(
            "Choose one of the models {} lists, or its default model.",
            engine.title
        ));
    };
    let name = engine.row_name(model);
    let id = match row_of(conn, &name).map_err(unread)? {
        Some(id) => id,
        None => {
            let new = NewModel {
                provider_kind: KIND.into(),
                model_name: name,
                display_name: format!("{}: {label}", engine.title),
                supports_reasoning: Some(engine.efforts),
                supports_vision: Some(true),
                ..NewModel::default()
            };
            store::create(conn, &new, now)?.id
        }
    };
    store::record_test(conn, id, true, None, now)?;
    let row = store::get(conn, id).map_err(unread)?;
    row.ok_or_else(|| store::NOT_FOUND.to_string())
}

fn unread(e: impl std::fmt::Display) -> String {
    tracing::error!("The models of an AI engine could not be read: {}", e);
    "Could not read the models".into()
}

/// A row as the model of a chat's turn. Nothing is asked of it but by
/// `agent::run::engine`, so it has no address, no key and no adapter of use.
pub fn resolved(row: &ModelRow, default_effort: String) -> Result<ResolvedModel, ModelError> {
    if cfg!(not(feature = "desktop")) {
        return Err(ModelError::InvalidConfig(format!(
            "{} Choose an API model.",
            super::DESKTOP_ONLY
        )));
    }
    let Some((engine, _)) = of(&row.provider_kind, &row.model_name) else {
        return Err(ModelError::InvalidConfig(
            "OpenAlgo does not know this AI engine any more. Choose another model.".into(),
        ));
    };
    Ok(ResolvedModel {
        id: row.id,
        provider_kind: row.provider_kind.clone(),
        model_name: row.model_name.clone(),
        display_name: row.display_name.clone(),
        catalog_id: row.model_name.clone(),
        adapter: genai::adapter::AdapterKind::OpenAI,
        endpoint: String::new(),
        credentials: Arc::new(NoCredentials),
        capabilities: ModelCapabilities {
            reasoning: engine.efforts,
            default_reasoning_effort: default_effort,
            vision: true,
            pdf: engine.pdfs,
            tools_unreliable: false,
        },
        context_window: None,
        pricing: Pricing::Engine,
    })
}

/// The Test of a row in the models' list: whether its engine may answer now.
/// The engine is not asked anything.
pub async fn test(app: &Arc<AppState>, row: &ModelRow) -> Result<String, String> {
    let Some((engine, _)) = of(&row.provider_kind, &row.model_name) else {
        return Err(store::NOT_FOUND.into());
    };
    may_answer(app, engine.kind).await?;
    Ok(format!(
        "{} is ready to answer in the Agent chat.",
        engine.title
    ))
}

#[cfg(feature = "desktop")]
async fn may_answer(app: &Arc<AppState>, kind: &str) -> Result<(), String> {
    let spec = app.agent.engines().spec(app, kind);
    let spec = spec.ok_or(store::NOT_FOUND)?;
    let ready = super::standing::ready(app, spec).await;
    ready.map(drop).map_err(|not| not.why)
}

#[cfg(not(feature = "desktop"))]
async fn may_answer(_: &Arc<AppState>, _: &str) -> Result<(), String> {
    Err(super::DESKTOP_ONLY.into())
}

#[cfg(test)]
mod tests;
