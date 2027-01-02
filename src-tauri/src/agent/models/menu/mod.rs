//! The chat's model menu (the web's `services/agent/model_catalog.py`,
//! openalgo#2814): every AI the trader has connected with every model it
//! offers, and a pick that adds the picked model to the registry.
//!
//! An AI is one place a question can run: the ChatGPT plan, a provider the
//! trader saved an API key for, or a server of their own. A chat still stores
//! a model of the registry and nothing else. Which keys are saved is asked
//! here; no key and no sign-in is read.
//!
//! **A pick never sends a key to another server than the one it was saved
//! for.** It adds a model only when the AI's own list names it, and an AI
//! lists models beyond the trader's own only when the saved key is that
//! provider's without doubt ([`api_key_ais`]).

mod order;

#[cfg(test)]
mod tests;

use super::secrets::{self, provider_secret_name, SecretInfo};
use super::store::{self, ModelRow, NewModel};
use super::{service, success};
use crate::agent::catalog::{self, brands, Catalog, ModelInfo};
use crate::agent::chatgpt::models::{plan_models, PROVIDER as PLAN_PROVIDER};
use crate::agent::engines::rows::{self, About};
use crate::agent::providers::{is_subscription, target};
use crate::agent::reply::Refusal;
use crate::db::sqlite::write_transaction;
use crate::state::AppState;
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;
use url::Url;

const PLAN: &str = "plan";
const PLAN_TITLE: &str = "ChatGPT plan";
const ITS_DEFAULT: &str = "Its default model";

/// The kinds whose saved key is one vendor's.
const ONE_VENDOR: &[&str] = &["openai", "anthropic"];
/// The kind whose models name their provider first (`groq/llama-4-scout`),
/// so its one saved key may be any provider's.
const PREFIXED: &str = "litellm";

/// The hosts that are this computer, as the page reads them too
/// (`modelProviders.ts`): one that the two read differently would be listed
/// under both.
const LOCAL_HOSTS: &[&str] = &[
    "localhost",
    "127.0.0.1",
    "[::1]",
    "0.0.0.0",
    "host.docker.internal",
];

const NOT_CONNECTED: &str =
    "That AI is not connected. Connect it in Agent settings, then pick again.";

/// Where an AI sits in the menu, in the menu's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Section {
    /// Signed in to.
    Cloud,
    Api,
    Local,
}

impl Section {
    fn name(self) -> &'static str {
        match self {
            Section::Cloud => "cloud",
            Section::Api => "api",
            Section::Local => "local",
        }
    }
}

/// One model an AI offers.
#[derive(Debug, Clone, PartialEq)]
struct Offered {
    /// The name the registry stores it by.
    name: String,
    label: String,
    reasoning: bool,
    vision: bool,
    /// The registry's row for it; none until it is first picked.
    row: Option<i64>,
}

impl Offered {
    fn listed(model: &ModelInfo, name: String, label: String) -> Offered {
        let entry = model.entry.as_ref();
        Offered {
            name,
            label,
            reasoning: entry.is_some_and(|e| e.supports_reasoning == Some(true)),
            vision: entry.is_some_and(|e| e.supports_vision == Some(true)),
            row: None,
        }
    }

    fn of_row(row: &ModelRow) -> Offered {
        Offered {
            name: row.model_name.clone(),
            label: row.display_name.clone(),
            reasoning: row.supports_reasoning,
            vision: row.supports_vision,
            row: Some(row.id),
        }
    }
}

/// One connected AI and every model it offers.
#[derive(Debug, Clone, PartialEq)]
struct Ai {
    /// `engine:<kind>`, `plan`, `api:<kind>`, `litellm:<provider>` or `local:<kind>`.
    key: String,
    title: String,
    section: Section,
    /// The provider kind its models are stored under.
    kind: String,
    /// Whether it lists models beyond the trader's own, which a pick adds.
    adds: bool,
    /// The model it uses when none is chosen.
    default: Option<String>,
    models: Vec<Offered>,
}

impl Ai {
    fn to_json(&self) -> Value {
        let models: Vec<Value> = self
            .models
            .iter()
            .map(|m| {
                json!({
                    "name": m.name,
                    "label": m.label,
                    "reasoning": m.reasoning,
                    "row_id": m.row,
                })
            })
            .collect();
        json!({
            "key": self.key,
            "title": self.title,
            "section": self.section.name(),
            "addable": self.adds,
            "default": self.default,
            "models": models,
            "typed": null,
        })
    }
}

/// The registry as the menu asks it: the models and which keys are saved.
struct Registry {
    rows: Vec<ModelRow>,
    secrets: HashMap<String, SecretInfo>,
}

impl Registry {
    fn read(conn: &Connection) -> crate::error::Result<Registry> {
        let rows = store::list(conn, false)?;
        let mut names: Vec<String> = ONE_VENDOR
            .iter()
            .chain([&PREFIXED])
            .map(|kind| provider_secret_name(kind))
            .collect();
        names.extend(rows.iter().flat_map(ModelRow::secret_names));
        Ok(Registry {
            secrets: secrets::describe(conn, &names)?,
            rows,
        })
    }

    /// The models that send the shared key of `kind`; none when none is saved.
    fn on_shared_key(&self, kind: &str) -> Option<Vec<&ModelRow>> {
        let shared = provider_secret_name(kind);
        self.secrets.get(&shared).filter(|s| s.has_value)?;
        let sends = |row: &&ModelRow| {
            row.provider_kind == kind
                && row
                    .answering_key(&self.secrets)
                    .is_some_and(|key| key.name == shared)
        };
        Some(self.rows.iter().filter(sends).collect())
    }

    /// Whether the shared key of `kind` is its vendor's: saved, and sent by
    /// no model to an address of its own, which would make it a gateway's.
    fn is_vendors_key(&self, kind: &str) -> bool {
        self.on_shared_key(kind)
            .is_some_and(|rows| rows.iter().all(|row| row.base_url.is_none()))
    }

    /// The one provider the shared key of the prefixed kind is for, or none
    /// when its models name several or none.
    fn prefixed_provider(&self) -> Option<&str> {
        if !self.is_vendors_key(PREFIXED) {
            return None;
        }
        let named: BTreeSet<Option<&str>> = self
            .on_shared_key(PREFIXED)?
            .into_iter()
            .filter(|row| !is_subscription(&row.model_name))
            .map(|row| provider_of(&row.model_name))
            .collect();
        let mut named = named.into_iter();
        named.next().flatten().filter(|_| named.next().is_none())
    }
}

/// The provider a prefixed name names first.
fn provider_of(name: &str) -> Option<&str> {
    name.split_once('/')
        .filter(|(provider, rest)| !provider.is_empty() && !rest.is_empty())
        .map(|(provider, _)| provider)
}

fn title_of(provider: &str) -> String {
    brands::known_name(provider).map_or_else(
        || {
            let words = provider.replace(['_', '-'], " ");
            let mut letters = words.chars();
            letters.next().map_or_else(String::new, |first| {
                first.to_uppercase().chain(letters).collect()
            })
        },
        str::to_string,
    )
}

/// What a kind without a provider of its own is called.
fn kind_title(kind: &str) -> String {
    match kind {
        "openai" => "OpenAI",
        "anthropic" => "Anthropic",
        "ollama" => "Ollama",
        "openai_compatible" => "OpenAI-compatible",
        PREFIXED => "LiteLLM",
        other => other,
    }
    .to_string()
}

/// The providers the trader saved a key for, with every model the catalogue
/// lists for them that can use tools. Only where the key is theirs without
/// doubt: one that goes to an address of the trader's own, or that models of
/// two providers share, would reach a server it was not saved for. And only
/// what this app can reach.
fn api_key_ais(catalog: &Catalog, registry: &Registry) -> Vec<Ai> {
    let mut ais: Vec<Ai> = ONE_VENDOR
        .iter()
        .filter(|kind| registry.is_vendors_key(kind))
        .map(|kind| Ai {
            key: format!("api:{}", kind),
            title: kind_title(kind),
            section: Section::Api,
            kind: kind.to_string(),
            adds: true,
            default: None,
            models: catalogue_models(catalog, kind, |m| m.id.clone()),
        })
        .collect();
    if let Some(provider) = registry.prefixed_provider().filter(|p| target::reaches(p)) {
        ais.push(Ai {
            key: format!("{}:{}", PREFIXED, provider),
            title: title_of(provider),
            section: Section::Api,
            kind: PREFIXED.into(),
            adds: true,
            default: None,
            models: catalogue_models(catalog, provider, ModelInfo::qualified_id),
        });
    }
    ais
}

fn catalogue_models(
    catalog: &Catalog,
    provider: &str,
    name: fn(&ModelInfo) -> String,
) -> Vec<Offered> {
    let prefix = format!("{}/", provider);
    let mut seen = HashSet::new();
    let mut models: Vec<Offered> = catalog
        .list_models(provider, true)
        .iter()
        .filter(|m| m.supports_function_calling() != Some(false))
        .map(|m| {
            let label = m.id.strip_prefix(&prefix).unwrap_or(&m.id);
            Offered::listed(m, name(m), label.to_string())
        })
        .filter(|m| seen.insert(m.name.clone()))
        .collect();
    models.sort_by_cached_key(|m| order::key(&m.label));
    models
}

/// The ChatGPT plan once signed in, with the models OpenAI lists for it.
async fn plan_ai(app: &Arc<AppState>) -> Option<Ai> {
    let signed_in = app.blocking(|c| Ok(c.agent.plan().is_authorised(c))).await;
    if !signed_in.unwrap_or(false) {
        return None;
    }
    let listed = plan_models(app).await.models;
    let catalog = catalog::current();
    let mut known: HashMap<String, ModelInfo> = catalog
        .list_models(PLAN_PROVIDER, false)
        .into_iter()
        .map(|m| (m.id.clone(), m))
        .collect();
    let models = listed
        .into_iter()
        .map(|m| {
            let id = m.id();
            let info = known.remove(&id).unwrap_or(ModelInfo {
                id,
                provider: PLAN_PROVIDER.into(),
                catalog_key: None,
                entry: None,
            });
            (info, m.display_name)
        })
        .filter(|(info, _)| info.supports_function_calling() != Some(false))
        .map(|(info, label)| Offered::listed(&info, info.id.clone(), label))
        .collect();
    Some(Ai {
        adds: true,
        models,
        ..plan_home()
    })
}

fn plan_home() -> Ai {
    Ai {
        key: PLAN.into(),
        title: PLAN_TITLE.into(),
        section: Section::Cloud,
        kind: PREFIXED.into(),
        adds: false,
        default: None,
        models: Vec::new(),
    }
}

fn runs_here(row: &ModelRow) -> bool {
    if row.provider_kind == "ollama" {
        return true;
    }
    row.provider_kind == "openai_compatible"
        && row
            .base_url
            .as_deref()
            .and_then(|address| Url::parse(address).ok())
            .is_some_and(|url| url.host_str().is_some_and(|h| LOCAL_HOSTS.contains(&h)))
}

/// The AI a model of the trader's runs on, as one that lists no other.
fn home_of(row: &ModelRow) -> Ai {
    if is_subscription(&row.model_name) {
        return plan_home();
    }
    if let Some((engine, _)) = rows::of(&row.provider_kind, &row.model_name) {
        return engine_home(engine);
    }
    let kind = row.provider_kind.clone();
    let provider = provider_of(&row.model_name).filter(|_| kind == PREFIXED);
    let section = if runs_here(row) {
        Section::Local
    } else {
        Section::Api
    };
    let (key, title) = match provider {
        Some(provider) => (format!("{}:{}", PREFIXED, provider), title_of(provider)),
        None => (format!("{}:{}", section.name(), kind), kind_title(&kind)),
    };
    Ai {
        key,
        title,
        section,
        kind,
        adds: false,
        default: None,
        models: Vec::new(),
    }
}

/// Each AI with the trader's own models marked on its list, and every model
/// no list names under the AI it runs on. One the trader switched off is
/// left out.
fn with_rows(mut ais: Vec<Ai>, rows: &[ModelRow]) -> Vec<Ai> {
    let by_name: HashMap<(&str, &str), &ModelRow> = rows
        .iter()
        .filter(|row| row.base_url.is_none())
        .map(|row| ((row.provider_kind.as_str(), row.model_name.as_str()), row))
        .collect();
    for ai in &mut ais {
        let kind = ai.kind.as_str();
        ai.models
            .retain_mut(|m| match by_name.get(&(kind, m.name.as_str())) {
                None => true,
                Some(row) => {
                    m.row = Some(row.id);
                    row.enabled
                }
            });
    }
    for row in rows.iter().filter(|row| row.enabled) {
        let home = home_of(row);
        let at = ais.iter().position(|ai| ai.key == home.key);
        // An engine is listed while it may answer, and its rows with it.
        if at.is_none() && row.provider_kind == rows::KIND {
            continue;
        }
        let at = at.unwrap_or_else(|| {
            ais.push(home);
            ais.len() - 1
        });
        let models = &mut ais[at].models;
        if !models.iter().any(|m| m.row == Some(row.id)) {
            models.push(Offered::of_row(row));
        }
    }
    ais.sort_by_key(|ai| ai.section);
    ais
}

/// An AI engine, signed in to by its own program.
fn engine_home(engine: &About) -> Ai {
    Ai {
        key: format!("{}:{}", rows::KIND, engine.kind),
        title: engine.title.into(),
        section: Section::Cloud,
        kind: rows::KIND.into(),
        adds: true,
        default: Some(engine.row_name(None)),
        models: Vec::new(),
    }
}

/// An engine with the model its program chooses first, then those it has.
fn engine_ai(engine: &About) -> Ai {
    let named = engine.models.iter().map(|(id, _)| Some(*id));
    let offered = |model: Option<&str>| Offered {
        name: engine.row_name(model),
        label: match model {
            None => ITS_DEFAULT.into(),
            Some(_) => engine.label(model).unwrap_or_default().into(),
        },
        reasoning: engine.efforts,
        vision: true,
        row: None,
    };
    Ai {
        models: [None].into_iter().chain(named).map(offered).collect(),
        ..engine_home(engine)
    }
}

/// Every AI the trader can pick from, in the menu's order.
fn connected(app: &AppState, conn: &Connection, plan: Option<Ai>) -> crate::error::Result<Vec<Ai>> {
    let registry = Registry::read(conn)?;
    let engines = rows::offered(app, conn)?;
    let mut ais: Vec<Ai> = engines.into_iter().map(engine_ai).collect();
    ais.extend(plan);
    ais.extend(api_key_ais(&catalog::current(), &registry));
    Ok(with_rows(ais, &registry.rows))
}

fn unreadable(e: impl std::fmt::Display) -> Refusal {
    tracing::error!("The Agent's model menu could not be read: {}", e);
    Refusal::new(500, "Could not read the models. Try again.", None)
}

fn not_added(e: impl std::fmt::Display) -> Refusal {
    tracing::error!("A model picked in the chat could not be added: {}", e);
    Refusal::new(500, "OpenAlgo could not add the model. Try again.", None)
}

/// `GET /agent/api/model-catalog`.
pub async fn answer(app: &Arc<AppState>) -> Result<Value, Refusal> {
    let plan = plan_ai(app).await;
    let ais = app.blocking(move |c| connected(c, &*c.sqlite.conn()?, plan));
    let ais = ais.await.map_err(unreadable)?;
    Ok(success(
        json!({ "data": ais.iter().map(Ai::to_json).collect::<Vec<_>>() }),
    ))
}

/// `POST /agent/api/model-catalog/pick`: the registry's row for a model the
/// named AI lists, added when it has none yet.
pub async fn pick(app: &Arc<AppState>, body: &Map<String, Value>) -> Result<Value, Refusal> {
    let text = |k: &str| body.get(k).and_then(Value::as_str).map(str::to_string);
    let (Some(ai), Some(model), 2) = (text("ai"), text("model"), body.len()) else {
        return Err(Refusal::bad_request("Name the AI and the model to pick."));
    };
    let plan = if ai == PLAN { plan_ai(app).await } else { None };
    app.blocking(move |c| Ok(picked(c, plan, &ai, &model)))
        .await
        .map_err(not_added)?
}

/// The list is read and the model added in one transaction, so two picks of
/// one model at once add one row and both get it.
fn picked(app: &AppState, plan: Option<Ai>, ai: &str, model: &str) -> Result<Value, Refusal> {
    let conn = app.sqlite.conn().map_err(unreadable)?;
    let tx = write_transaction(&conn).map_err(not_added)?;
    let ais = connected(app, &tx, plan).map_err(unreadable)?;
    let ai = ais
        .iter()
        .find(|a| a.key == ai)
        .ok_or_else(|| Refusal::bad_request(NOT_CONNECTED))?;
    let Some(model) = ai.models.iter().find(|m| m.name == model) else {
        return Err(Refusal::bad_request(format!(
            "{} does not list that model. Pick one from the menu.",
            ai.title
        )));
    };
    let row = match model.row {
        Some(id) => store::get(&tx, id)
            .map_err(unreadable)?
            .ok_or_else(|| unreadable("the picked model is gone"))?,
        None => add(&tx, app, ai, model)?,
    };
    tx.commit().map_err(not_added)?;
    Ok(success(
        json!({ "data": service::model_json(&conn, &row)? }),
    ))
}

fn add(conn: &Connection, app: &AppState, ai: &Ai, model: &Offered) -> Result<ModelRow, Refusal> {
    if let Some((engine, model)) = rows::of(&ai.kind, &model.name) {
        return rows::add(conn, engine, model, app.now()).map_err(not_added);
    }
    let new = NewModel {
        provider_kind: ai.kind.clone(),
        model_name: model.name.clone(),
        display_name: model.label.clone(),
        default_reasoning_effort: "off".into(),
        enabled: Some(true),
        supports_reasoning: Some(model.reasoning),
        supports_vision: Some(model.vision),
        ..Default::default()
    };
    let row = store::create(conn, &new, app.now()).map_err(not_added)?;
    tracing::info!("Agent model added from the chat's menu: {}", row.model_name);
    Ok(row)
}
