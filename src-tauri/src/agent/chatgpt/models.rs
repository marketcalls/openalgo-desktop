// Partly ported from OpenMausBot (server/drivers/chatgpt-plan-auth.ts), Copyright 2026
// Milind Soni and OpenMausBot contributors, Apache License 2.0, by way of OpenAlgo web's
// services/agent/chatgpt_models.py; changed: ported to Rust and adapted.
//! The models a ChatGPT plan offers (the web's `chatgpt_models.py`):
//! OpenAI's own list for the signed-in plan, and ours when it does not
//! answer.
//!
//! [`plan_models`] asks OpenAI and keeps the answer five minutes, a failure
//! one minute, under the access token's digest, so another sign-in brings
//! another list. The fallback is what the catalogue lists for `chatgpt`
//! plus [`SUPPLEMENTAL`]: models a plan serves that the bundled catalogue
//! does not list, merged in whenever the catalogue is built, from the
//! bundled snapshot and from a fetched table alike.
//!
//! A live model without a catalogue entry is offered with unknown
//! capabilities, never with the priced `openai/` entry of the same name.
//!
//! The web's three rules for the supplement hold here:
//!
//! - **Never a price.** A plan turn has no per-token price; an entry with
//!   none keeps its cost unknown and its usage reported as the plan's.
//! - **Never over an existing entry, and the provider decides, not the
//!   name.** Most of these names are also OpenAI API models; a bare-name
//!   check would skip every model this exists to add. Only an entry whose
//!   provider is `chatgpt` counts.
//! - **Quietly.** A catalogue of another shape costs these models, never
//!   the Agent.
//!
//! The entry carries `mode: responses`: without it the web's LiteLLM routed
//! the model to chat completions and met a Cloudflare page instead.

use super::oauth;
use super::words;
use crate::agent::catalog::{self, Entry, ModelInfo};
use crate::agent::models::success;
use crate::cache::TtlCache;
use crate::security::Secret;
use crate::state::AppState;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The plan's provider id in the catalogue.
pub const PROVIDER: &str = "chatgpt";

/// Bare name and context window: models a real plan answered with before
/// the bundled catalogue listed them (the web's `SUPPLEMENTAL`). Empty
/// since LiteLLM 1.106.6 shipped the last one, `gpt-6-astra` (web
/// 8a2fbf1d0). The lag recurs, so the mechanism stays; a name goes back in
/// only once a real subscription has answered with it, never because it
/// appears upstream.
pub const SUPPLEMENTAL: &[(&str, u64)] = &[];

/// The output limit every entry shares (the web's `_BASE`).
const MAX_OUTPUT_TOKENS: u64 = 128_000;

/// One supplemental entry: capabilities and limits, no cost.
pub fn entry(max_input_tokens: u64) -> Entry {
    Entry {
        provider: PROVIDER.into(),
        mode: Some("responses".into()),
        max_input_tokens: Some(max_input_tokens),
        max_output_tokens: Some(MAX_OUTPUT_TOKENS),
        input_cost: None,
        output_cost: None,
        cache_read_cost: None,
        supports_function_calling: Some(true),
        supports_vision: Some(true),
        // Not known: read from the model's own entry.
        supports_pdf_input: None,
        supports_reasoning: Some(true),
    }
}

fn is_plan_entry(entries: &HashMap<String, Entry>, key: &str) -> bool {
    entries.get(key).is_some_and(|e| e.provider == PROVIDER)
}

/// Add the missing models, in place, and list them under the plan's
/// provider. Idempotent; an entry the catalogue already has as the plan's
/// is left as it is. Returns the ids added.
pub fn register(
    entries: &mut HashMap<String, Entry>,
    providers: &mut Vec<(String, Vec<String>)>,
) -> Vec<String> {
    register_from(SUPPLEMENTAL, entries, providers)
}

/// [`register`] for the models in `supplement` (the tests put the last
/// shipped one back, so the guards keep running while the list is empty).
pub(crate) fn register_from(
    supplement: &[(&str, u64)],
    entries: &mut HashMap<String, Entry>,
    providers: &mut Vec<(String, Vec<String>)>,
) -> Vec<String> {
    let mut added = Vec::new();
    for (name, max_input) in supplement {
        let id = format!("{}/{}", PROVIDER, name);
        if is_plan_entry(entries, &id) || is_plan_entry(entries, name) {
            continue;
        }
        entries.insert(id.clone(), entry(*max_input));
        if !providers.iter().any(|(p, _)| p == PROVIDER) {
            providers.push((PROVIDER.into(), Vec::new()));
        }
        if let Some((_, listed)) = providers.iter_mut().find(|(p, _)| p == PROVIDER) {
            if !listed.contains(&id) {
                listed.push(id.clone());
            }
        }
        added.push(id);
    }
    if !added.is_empty() {
        tracing::info!(
            "Registered {} ChatGPT plan model(s) the catalogue does not list: {}",
            added.len(),
            added.join(", ")
        );
    }
    added
}

const LIVE: &str = "live";
const FALLBACK: &str = "fallback";
const LIVE_TIME: Duration = Duration::from_secs(300);
const FAILURE_TIME: Duration = Duration::from_secs(60);
/// The most models one list offers.
const MAX_MODELS: usize = 200;
/// Longest slug and display name read.
const MAX_NAME: usize = 128;

const UNREACHABLE: &str =
    "OpenAlgo could not fetch the models of your ChatGPT plan, so it shows its own list.";
const REFUSED: &str = "ChatGPT did not allow OpenAlgo to list your plan's models, so it shows its own list. Check plan usage in ChatGPT Settings.";
const UNEXPECTED: &str =
    "ChatGPT answered the model list in an unexpected form, so OpenAlgo shows its own list.";

/// One model a plan offers.
#[derive(Debug, Clone, PartialEq)]
pub struct PlanModel {
    /// OpenAI's name for it, such as `gpt-5.4`.
    pub slug: String,
    pub display_name: String,
}

impl PlanModel {
    /// The id a plan row stores.
    pub fn id(&self) -> String {
        format!("{}/{}", PROVIDER, self.slug)
    }

    pub fn to_json(&self) -> Value {
        json!({"id": self.id(), "slug": self.slug, "display_name": self.display_name})
    }
}

/// The models to offer, where they came from, and why the fallback is shown
/// when OpenAI's list failed.
pub struct PlanModels {
    pub source: &'static str,
    pub models: Vec<PlanModel>,
    pub message: &'static str,
}

/// A list as OpenAI answered it, or the sentence for why it did not.
type Listed = Result<Arc<Vec<PlanModel>>, &'static str>;

/// The lists read lately, by the access token's digest.
pub struct PlanModelLists(TtlCache<[u8; 32], Listed>);

impl Default for PlanModelLists {
    fn default() -> Self {
        PlanModelLists(TtlCache::new(4, LIVE_TIME))
    }
}

impl PlanModelLists {
    pub fn clear(&self) {
        self.0.clear();
    }

    async fn read(&self, resource: &str, token: &Secret) -> Listed {
        let key: [u8; 32] = Sha256::digest(token.expose().as_bytes()).into();
        let (known, generation) = self.0.get_with_generation(&key, Instant::now());
        if let Some(listed) = known {
            return listed;
        }
        let listed = fetch(resource, token).await.map(Arc::new);
        let time = match &listed {
            Ok(models) => {
                tracing::info!("ChatGPT listed {} models for this plan", models.len());
                LIVE_TIME
            }
            Err(_) => FAILURE_TIME,
        };
        self.0
            .fill_for(key, listed.clone(), generation, Instant::now(), time);
        listed
    }
}

async fn fetch(resource: &str, token: &Secret) -> Result<Vec<PlanModel>, &'static str> {
    let request = oauth::client()
        .map_err(|_| UNREACHABLE)?
        .get(format!("{}/models", resource))
        .bearer_auth(token.expose());
    let reply = oauth::send(request).await.map_err(|_| UNREACHABLE)?;
    match reply.status {
        200 => parse(&reply.body).ok_or(UNEXPECTED),
        status => {
            tracing::warn!("ChatGPT answered the model list with HTTP {}", status);
            Err(if matches!(status, 401 | 403) {
                REFUSED
            } else {
                UNREACHABLE
            })
        }
    }
}

/// The models to list, in OpenAI's order: those it marks visible, with a
/// usable name, each once.
pub fn parse(body: &Map<String, Value>) -> Option<Vec<PlanModel>> {
    let mut seen = HashSet::new();
    let models = body
        .get("models")?
        .as_array()?
        .iter()
        .filter(|row| row.get("visibility").and_then(Value::as_str) == Some("list"))
        .filter_map(|row| {
            let slug = row.get("slug")?.as_str().filter(|s| is_slug(s))?;
            let shown = row.get("display_name").and_then(Value::as_str);
            Some(PlanModel {
                slug: slug.to_string(),
                display_name: shown.filter(|n| is_shown(n)).unwrap_or(slug).to_string(),
            })
        })
        .filter(|m| seen.insert(m.slug.clone()))
        .take(MAX_MODELS)
        .collect();
    Some(models)
}

fn is_slug(s: &str) -> bool {
    s.len() <= MAX_NAME
        && s.starts_with(|c: char| c.is_ascii_alphanumeric())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._:-".contains(&b))
}

fn is_shown(name: &str) -> bool {
    !name.is_empty() && name.chars().count() <= MAX_NAME && !name.chars().any(char::is_control)
}

/// OpenAlgo's own list: the catalogue's `chatgpt` models.
fn fallback(message: &'static str) -> PlanModels {
    let prefix = format!("{}/", PROVIDER);
    let models = catalog::current()
        .list_models(PROVIDER, true)
        .into_iter()
        .map(|m| m.id.strip_prefix(&prefix).unwrap_or(&m.id).to_string())
        .filter(|slug| is_slug(slug))
        .map(|slug| PlanModel {
            display_name: slug.clone(),
            slug,
        })
        .collect();
    PlanModels {
        source: FALLBACK,
        models,
        message,
    }
}

/// The models to offer now: OpenAI's list for a signed-in plan, else ours.
pub async fn plan_models(app: &Arc<AppState>) -> PlanModels {
    let Some(plan) = super::sign_in_of(app) else {
        return fallback("");
    };
    let token = match plan.custody.access(app).await {
        Ok(token) => token,
        // No plan to ask is not a failure to tell.
        Err(r) if r == words::SIGN_IN || r == words::CONSENT || r == words::UNREADABLE => {
            return fallback("")
        }
        Err(refused) => return fallback(refused.message),
    };
    let resource = &plan.custody.endpoints.resource;
    match plan.model_lists.read(resource, &token).await {
        Ok(models) => PlanModels {
            source: LIVE,
            models: models.to_vec(),
            message: "",
        },
        Err(message) => fallback(message),
    }
}

/// `GET /agent/api/catalog/models?provider=chatgpt`: the plan's models as
/// catalogue rows, with what the catalogue knows of each.
pub async fn catalog_answer(app: &Arc<AppState>) -> Value {
    let listing = plan_models(app).await;
    let catalog = catalog::current();
    let known: HashMap<String, ModelInfo> = catalog
        .list_models(PROVIDER, false)
        .into_iter()
        .map(|m| (m.id.clone(), m))
        .collect();
    let rows: Vec<Value> = listing
        .models
        .iter()
        .map(|m| {
            let id = m.id();
            let info = known.get(&id).cloned().unwrap_or(ModelInfo {
                id,
                provider: PROVIDER.into(),
                catalog_key: None,
                entry: None,
            });
            let mut row = info.to_json();
            row["display_name"] = json!(m.display_name);
            row
        })
        .collect();
    success(json!({
        "available": catalog.is_available(),
        "provider": catalog.get_provider(PROVIDER).map(|p| p.to_json()),
        "source": listing.source,
        "message": listing.message,
        "data": rows,
    }))
}
