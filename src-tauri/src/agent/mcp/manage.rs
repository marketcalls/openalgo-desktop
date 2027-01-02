//! The connectors as the settings page shows, tests and switches them (the
//! web's `mcp/manage.py`). Adding one and changing its headers are in
//! [`super::adding`]. The external data switch over all of them is the
//! `mcp_enabled` setting, written through `PUT /agent/api/settings`.
//!
//! No answer here carries a header value: a header is its name, whether a
//! value is saved and its fingerprint. What a server says about itself or
//! its tools is third-party text, sent as text and never as markup.

use super::adding::off_runtime;
use super::client::{Evidence, ServerCheck};
use super::errors::{self, Kind};
use super::listing::tool_name;
use super::modules::{self, Module};
use super::oauth::record::Record;
use super::oauth::tokens;
use super::permissions::{self, saved_fingerprint};
use super::registry::{Connector, McpServerSpec, Source};
use super::saved_tools;
use super::server_info::{icon_of, website_host};
use super::store::{self, AuthMethod, Tested, MAX_CUSTOM};
use super::{address, credentials_for};
use crate::agent::conversations::store::iso;
use crate::agent::reply::Refusal;
use crate::agent::settings::{schema::MCP_ENABLED, Snapshot};
use crate::state::AppState;
use serde_json::{json, Map, Value};
use std::sync::Arc;

type Refused<T> = Result<T, Refusal>;

/// `GET /agent/api/mcp`: the switch, every connector and the modules. No
/// server is contacted.
pub fn listing(app: &AppState) -> Value {
    let connectors = app.agent.mcp().connectors(app);
    json!({
        "status": "success",
        "enabled": Snapshot::read(app).flag(MCP_ENABLED),
        "servers": connectors.iter().map(|c| connector_json(app, c)).collect::<Vec<_>>(),
        "modules": modules::all().iter().map(module_json).collect::<Vec<_>>(),
        "max_custom": MAX_CUSTOM,
    })
}

/// The connector saved under `key`.
pub fn require(app: &AppState, key: &str) -> Refused<Connector> {
    app.agent
        .mcp()
        .connector(app, key)
        .ok_or_else(|| Refusal::new(404, store::GONE, None))
}

/// `{"status": "success", "data": <the connector now>}`.
pub fn saved(app: &AppState, key: &str) -> Refused<Value> {
    require(app, key).map(|c| json!({"status": "success", "data": connector_json(app, &c)}))
}

/// One module, for its card and page.
fn module_json(module: &Module) -> Value {
    let mut hosts: Vec<&str> = module.servers.iter().map(|s| s.host.as_str()).collect();
    hosts.sort_unstable();
    hosts.dedup();
    let highlights: Vec<Value> = module
        .highlights
        .iter()
        .map(|h| json!({"title": h.title, "text": h.text}))
        .collect();
    json!({
        "slug": module.slug,
        "name": module.name,
        "vendor": module.vendor,
        "summary": module.summary,
        "description": module.description,
        "highlights": highlights,
        "category": module.category,
        "homepage": module.homepage,
        "version": module.module_version,
        "terms_url": module.terms_url,
        "privacy_url": module.privacy_url,
        "data_disclaimer": module.data_disclaimer,
        "keys": module.servers.iter().map(|s| s.key.as_str()).collect::<Vec<_>>(),
        "hosts": hosts,
    })
}

/// One connector for its card and page.
fn connector_json(app: &AppState, connector: &Connector) -> Value {
    let Connector {
        spec, source, row, ..
    } = connector;
    let module = modules::server(&spec.key).map(|(module, _)| module);
    let (status, status_message) = status(app, connector);
    let unavailable: Vec<Value> = connector
        .withheld()
        .map(|tool| json!({"name": tool_name(tool), "title": tool.get("title")}))
        .collect();
    let row = row.as_ref();
    let custom = row.filter(|_| *source == Source::Custom);
    let host = url::Url::parse(&spec.url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string));
    json!({
        "key": spec.key,
        "source": source.as_str(),
        "title": spec.title,
        "description": spec.description,
        "use_for": spec.use_for,
        "url": spec.url,
        "host": host.unwrap_or_default(),
        "enabled": connector.enabled,
        "status": status,
        "status_message": status_message,
        "vendor": module.map(|m| &m.vendor),
        "module_slug": module.map(|m| &m.slug),
        "auth_method": custom.and_then(|r| r.auth_method).map(AuthMethod::as_str),
        "headers": store::header_states(app, &spec.key, &spec.header_names),
        "sign_in": spec.signs_in.then(|| sign_in_json(app, spec)),
        "default_permission": spec.permissions.default,
        "tools": connector.tools().iter().map(|tool| saved_tools::shown(connector, tool)).collect::<Vec<_>>(),
        "unavailable_tools": unavailable,
        "last_test_ok": row.and_then(|r| r.last_test_ok),
        "last_tested_at": row.and_then(|r| r.last_tested_at.as_deref()).map(iso),
        "last_test_message": row.and_then(|r| r.last_test_message.as_ref()),
        "test_current": row.is_some_and(|r| r.test_current()),
        "server_info": custom.map(|r| server_info_json(&r.server_info)),
        "has_views": connector.has_views(),
        "show_views": connector.shows_views(),
    })
}

fn sign_in_of(app: &AppState, spec: &McpServerSpec) -> Option<Record> {
    match store::sign_in(app, spec) {
        store::SignedIn::Is(stored) => stored.record(),
        store::SignedIn::Changed => None,
    }
}

/// Whether nothing is sent to a connector before the trader signed in to it.
pub fn needs_sign_in(app: &AppState, spec: &McpServerSpec) -> bool {
    spec.signs_in && sign_in_of(app, spec).is_none_or(|record| record.tokens.is_none())
}

/// Where a connector's sign-in is. Never a token.
fn sign_in_json(app: &AppState, spec: &McpServerSpec) -> Value {
    let record = sign_in_of(app, spec);
    let signed_in = record.as_ref().is_some_and(|r| r.tokens.is_some());
    let ended = record.as_ref().and_then(|r| r.ended);
    let at = ended.and_then(|(at, _)| chrono::DateTime::from_timestamp(at as i64, 0));
    json!({
        "state": match (signed_in, ended) {
            (true, _) => "signed_in",
            (false, Some(_)) => "expired",
            (false, None) => "needs_sign_in",
        },
        "ended_at": at.map(|at| at.to_rfc3339()),
        "reason": ended.map(|(_, why)| why.as_str()),
        "own_client": record.as_ref().is_some_and(|r| r.client.own),
    })
}

/// The most recent evidence: the client's last operation, else the saved
/// test of what is saved now.
fn status(app: &AppState, connector: &Connector) -> (&'static str, Option<String>) {
    let client = app.agent.mcp().used_client(&connector.spec);
    match client.map_or(Evidence::Unknown, |c| c.evidence()) {
        Evidence::Failing(message) => return ("unavailable", Some(message)),
        Evidence::Answering => return ("available", None),
        Evidence::Unknown => {}
    }
    let failed = connector
        .row
        .as_ref()
        .filter(|r| r.last_test_ok == Some(false) && r.tested_rev == Some(r.config_rev));
    match failed {
        Some(row) => ("unavailable", row.last_test_message.clone()),
        None => ("available", None),
    }
}

/// What a connector's server said about itself, for its page.
pub fn server_info_json(info: &Map<String, Value>) -> Value {
    let text = |name: &str| info.get(name).and_then(Value::as_str).unwrap_or_default();
    let website = Some(text("website_url")).filter(|w| !w.is_empty());
    json!({
        "name": text("name"),
        "title": text("title"),
        "version": text("version"),
        "description": text("description"),
        "website_url": website,
        "website_host": website.and_then(website_host),
        "has_icon": icon_of(info).is_some(),
    })
}

/// A connector's icon as its server sent it.
pub fn icon(app: &AppState, key: &str) -> Option<(&'static str, Vec<u8>)> {
    let connector = app.agent.mcp().connector(app, key)?;
    let row = connector.row.filter(|r| r.source == Source::Custom)?;
    icon_of(&row.server_info)
}

/// What a passing test found, for the trader, from the tools as they are
/// saved: how many there are, how many of them the Agent never calls, how
/// many ask before each use, and how many the trader has not allowed as they
/// are now.
fn offers(spec: &McpServerSpec, tools: &[Value]) -> String {
    let (mut all, mut kept, mut locked, mut review) = (0, 0, 0, 0);
    let tools = tools.iter().filter_map(Value::as_object);
    for tool in tools.filter(|tool| spec.offers(tool_name(tool))) {
        let standing = permissions::standing(spec, tool, saved_fingerprint(tool));
        all += 1;
        kept += usize::from(saved_tools::app_only(tool));
        locked += usize::from(standing.locked.is_some());
        review += usize::from(standing.review.is_some());
    }
    let mut words = format!("It offers {} tools.", all);
    if kept > 0 {
        words += &format!(
            " It keeps {} of them for its own page, so the Agent never calls those.",
            kept
        );
    }
    if locked > 0 {
        words += &format!(
            " You are always asked before each use of {} of them.",
            locked
        );
    }
    // Nothing was allowed yet of a connector that is not saved.
    if review > 0 && spec.version.row != 0 {
        words += &format!(
            " Not allowed yet, or changed since you allowed them: {}. You are asked before each use of these until you allow them on the Permissions tab.",
            review
        );
    }
    words
}

/// How a test ended, as it is saved and told to the trader.
pub fn tested(spec: &McpServerSpec, check: &ServerCheck) -> Tested {
    let answered = match &check.result {
        Ok(answered) => answered,
        Err(e) => {
            return Tested {
                message: e.message.clone(),
                ..Tested::default()
            }
        }
    };
    let tools = saved_tools::rows(&answered.tools);
    Tested {
        ok: true,
        message: format!("Connected to {}. {}", spec.title, offers(spec, &tools)),
        tools,
        server_info: answered.server_info.clone(),
    }
}

/// `POST /agent/api/mcp/test`: one connector, on or off, or every one that
/// is on when none is named, tested one after another with a fresh session.
/// One that fails is `ok: false` with a sentence, in a 200.
pub async fn test(app: &Arc<AppState>, body: Option<&Value>) -> Refused<Value> {
    // The web reads the body silently: none, or one that is not JSON, tests
    // every connector.
    let named = match body {
        None | Some(Value::Null) => None,
        Some(Value::Object(m)) => m.get("server").cloned(),
        Some(_) => {
            return Err(Refusal::bad_request(
                "The request body must be a JSON object",
            ))
        }
    };
    let connectors: Vec<Connector> = match named {
        None | Some(Value::Null) => off_runtime(app, |app| Ok(app.agent.mcp().connectors(app)))
            .await?
            .into_iter()
            .filter(|c| c.enabled)
            .collect(),
        Some(Value::String(key)) => {
            vec![off_runtime(app, move |app| require(app, &key)).await?]
        }
        Some(_) => return Err(Refusal::bad_request("Unknown connector")),
    };
    let mut results = Vec::with_capacity(connectors.len());
    for connector in &connectors {
        results.push(test_one(app, connector).await?);
    }
    Ok(json!({"status": "success", "results": results}))
}

/// Test one connector, save the outcome and describe it.
async fn test_one(app: &Arc<AppState>, connector: &Connector) -> Refused<Value> {
    let spec = connector.spec.clone();
    let check = check_now(app, &spec).await;
    let outcome = tested(&spec, &check);
    tracing::info!(
        "Connection test of {}: ok={} latency_ms={} tools={}",
        spec.key,
        outcome.ok,
        check.latency_ms,
        outcome.tools.len()
    );
    let result = json!({
        "key": spec.key,
        "title": spec.title,
        "ok": outcome.ok,
        "latency_ms": check.latency_ms,
        "tool_count": check
            .result
            .as_ref()
            .map_or(0, |a| a.tools.count()),
        "message": outcome.message,
    });
    // Nothing is saved for a connector changed or deleted meanwhile: the
    // test was of what is no longer there.
    off_runtime(app, move |app| store::record_test(app, &spec, &outcome)).await?;
    Ok(result)
}

/// Run a connection test of a connector as it is saved.
async fn check_now(app: &Arc<AppState>, spec: &Arc<McpServerSpec>) -> ServerCheck {
    let failed = |e| ServerCheck {
        latency_ms: 0,
        result: Err(e),
    };
    if let Ok(url) = url::Url::parse(&spec.url) {
        if address::resolves_to_refused(&url).await {
            return failed(errors::address_refused(spec));
        }
    }
    let wanted = spec.clone();
    let credentials = app
        .off_runtime(move |app| credentials_for(app, &wanted))
        .await
        .unwrap_or_else(|_| Err(errors::key_unreadable(spec)));
    let (credentials, client) = match (credentials, app.agent.mcp().client(spec)) {
        (Ok(credentials), Some(client)) => (credentials, client),
        (Err(e), _) => return failed(e),
        (Ok(_), None) => return failed(errors::unreachable(spec, "no transport")),
    };
    if !spec.signs_in {
        return client.check(&credentials).await;
    }
    let sent = match tokens::access(app, spec).await {
        Ok(access) => access,
        Err(e) => return failed(e),
    };
    let credentials = credentials.with_access(sent.clone());
    let check = client.check(&credentials).await;
    let kind = check.result.as_ref().err().map(|e| &e.kind);
    if !matches!(kind, Some(Kind::Refused { status: 401, .. })) {
        return check;
    }
    // Turned away: once more with renewed access.
    match tokens::turned_away(app, spec, &sent).await {
        Ok(access) => client.check(&credentials.with_access(access)).await,
        Err(e) => failed(e),
    }
}

/// A switch in a PATCH; none when the body does not name it.
fn switch(body: &Map<String, Value>, name: &str) -> Refused<Option<bool>> {
    match body.get(name) {
        None => Ok(None),
        Some(Value::Bool(on)) => Ok(Some(*on)),
        Some(_) => {
            let message = format!("{} must be true or false.", name);
            Err(Refusal::bad_request(message))
        }
    }
}

/// `PATCH /agent/api/mcp/servers/{key}` with `{default_permission?,
/// permissions?, show_views?, enabled?}`, in that order. `permissions` maps a tool to
/// `allow`, `ask` or `block`, or to null to put it back on the default;
/// tools left out keep their setting. The desktop's page also sends
/// `tested_at`, the test whose tools it showed.
pub fn patch(app: &AppState, key: &str, body: &Map<String, Value>) -> Refused<Value> {
    let connector = require(app, key)?;
    let key = connector.spec.key.as_str();
    let permitting = [permissions::DEFAULT_FIELD, permissions::TOOLS_FIELD]
        .iter()
        .any(|field| body.contains_key(*field));
    let (shown, enabled) = (switch(body, "show_views")?, switch(body, "enabled")?);
    if !permitting && shown.is_none() && enabled.is_none() {
        return Err(Refusal::bad_request(
            "Nothing to change: send enabled, default_permission, permissions or show_views.",
        ));
    }
    if permitting {
        store::set_permissions(app, key, |now| permissions::changed(now, body))?;
    }
    if let Some(shown) = shown {
        store::views::set_shown(app, key, shown)?;
    }
    if let Some(enabled) = enabled {
        store::set_enabled(app, key, enabled)?;
    }
    saved(app, key)
}

/// Delete a connector the trader added, the values saved for it and its
/// client. Answers the sign-in it had, for the caller to end at its service
/// ([`super::adding::delete`]).
pub fn delete(app: &AppState, key: &str) -> Refused<Option<Record>> {
    let left = store::delete(app, key)?;
    app.agent.mcp().forget(key);
    Ok(left)
}
