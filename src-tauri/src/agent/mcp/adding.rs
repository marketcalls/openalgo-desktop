//! Adding a connector in two steps, and changing the headers one sends
//! (the web's `mcp/adding.py` and `change_auth` in `manage.py`, less the
//! browser sign-in the desktop does not have for connectors yet).
//!
//! - [`probe`] saves nothing: it checks an address as a save would, starts
//!   a session with no credential, and says whether an MCP server answers
//!   there, whether it wants a key, and what it calls itself.
//! - [`add`] saves a connector, switched on, only after a test with exactly
//!   those settings passed. [`change_auth`] holds an existing one to the
//!   same.
//!
//! So nothing is saved before the server answered with it.

use super::address::{self, OwnServer};
use super::client::ServerCheck;
use super::errors::{self, Kind, McpError};
use super::headers::{self, Credentials, Given, Header};
use super::manage;
use super::permissions::Permissions;
use super::registry::{custom_spec, Connector, McpServerSpec, Source};
use super::server_info::plain;
use super::store::{self, AuthMethod, Draft, Edit, Proven, Row, Version};
use super::{credentials_for, modules};
use crate::agent::reply::Refusal;
use crate::security::Secret;
use crate::state::AppState;
use serde_json::{json, Map, Value};
use std::sync::Arc;
use url::Url;

const MAX_TITLE_CHARS: usize = 80;
const MAX_DESCRIPTION_CHARS: usize = 500;
const MAX_USE_FOR_CHARS: usize = 300;
const MAX_KEY_CHARS: usize = 32;

/// Names a connector may not take: the Agent uses them for something else.
const RESERVED_KEYS: [&str; 3] = ["openalgo", "nse_bhavcopy", "nse_cm_market"];

const NOT_MCP: &str = "This address did not answer as an MCP server. Check that it is the server's MCP address, often ending in /mcp.";
const NO_BROWSER_SIGN_IN: &str = "OpenAlgo cannot sign in to a connector in the browser yet. Use a key if the service offers one.";
const NEEDS_HEADER: &str = "Enter the header that carries the key, and its value.";

type Refused<T> = Result<T, Refusal>;

fn refuse<T>(status: u16, message: impl Into<String>) -> Refused<T> {
    Err(Refusal::new(status, message, None))
}

/// One line of the form, on one line and within its limit.
fn line(body: &Map<String, Value>, name: &str, label: &str, limit: usize) -> Refused<String> {
    let given = body.get(name).and_then(Value::as_str).unwrap_or_default();
    let text = plain(given, given.chars().count());
    if text.chars().count() > limit {
        return refuse(
            400,
            format!("The {} may be at most {} characters.", label, limit),
        );
    }
    Ok(text)
}

/// The address of a connector, checked as text and by what its name
/// resolves to now.
async fn checked_url(app: &AppState, raw: Option<&Value>) -> Refused<Url> {
    let url = address::checked(raw.and_then(Value::as_str), &OwnServer::of(app))
        .map_err(Refusal::bad_request)?;
    if address::resolves_to_refused(&url).await {
        return refuse(400, address::REFUSED);
    }
    Ok(url)
}

/// The fields of the form, checked, for a connector at `url`.
fn fields(body: &Map<String, Value>, url: Url, saved_headers: &[String]) -> Refused<Edit> {
    Ok(Edit {
        version: Version::default(),
        title: line(body, "title", "title", MAX_TITLE_CHARS)?,
        url: url.into(),
        description: line(body, "description", "description", MAX_DESCRIPTION_CHARS)?,
        use_for: line(body, "use_for", "note on when to use it", MAX_USE_FOR_CHARS)?,
        headers: headers::checked(body.get("headers"), saved_headers)
            .map_err(Refusal::bad_request)?,
        auth_method: None,
        proven: None,
    })
}

/// `PUT /agent/api/mcp/servers/{key}`: edit a connector. It goes off and has
/// to pass a test again.
pub async fn update(
    app: &Arc<AppState>,
    connector: &Connector,
    body: &Map<String, Value>,
) -> Refused<()> {
    let url = checked_url(app, body.get("url")).await?;
    let edit = Edit {
        version: connector.spec.version,
        ..fields(body, url, &connector.spec.header_names)?
    };
    if edit.title.is_empty() {
        return refuse(400, "Enter a title.");
    }
    let key = connector.spec.key.clone();
    off_runtime(app, move |app| store::update(app, &key, &edit)).await
}

fn auth_method(body: &Map<String, Value>) -> Refused<AuthMethod> {
    match body.get("auth_method").and_then(Value::as_str) {
        Some("header") => Ok(AuthMethod::Header),
        Some("none") => Ok(AuthMethod::None),
        Some("oauth" | "auto") => refuse(409, NO_BROWSER_SIGN_IN),
        _ => refuse(400, "Choose how OpenAlgo signs in: header or none."),
    }
}

/// A connector's own name: the one given, else one made from its title.
fn chosen_key(app: &AppState, given: Option<&Value>, title: &str) -> Refused<String> {
    let key = given.and_then(Value::as_str).unwrap_or_default().trim();
    if key.is_empty() {
        return Ok(free_key(title, &store::taken_keys(app)));
    }
    let named = (2..=MAX_KEY_CHARS).contains(&key.len())
        && key.starts_with(|c: char| c.is_ascii_lowercase())
        && key
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    if !named {
        return refuse(400, "The name the agent uses must be 2 to 32 lower-case letters, digits or underscores, starting with a letter.");
    }
    if RESERVED_KEYS.contains(&key) || modules::server(key).is_some() {
        return refuse(
            409,
            format!(
                "{} is reserved for a connector that ships with OpenAlgo.",
                key
            ),
        );
    }
    Ok(key.to_string())
}

/// A name nobody holds, made from a title or a host.
fn free_key(title: &str, taken: &[String]) -> String {
    let words: String = title
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { ' ' })
        .collect();
    let joined = words.split_whitespace().collect::<Vec<_>>().join("_");
    let base: String = joined
        .trim_start_matches(|c: char| !c.is_ascii_lowercase())
        .chars()
        .take(26)
        .collect();
    let base = match base.trim_end_matches('_') {
        "" => "connector".to_string(),
        short if short.len() < 2 => format!("{}_mcp", short),
        long => long.to_string(),
    };
    let free = |key: &String| !taken.contains(key) && !RESERVED_KEYS.contains(&key.as_str());
    (1..)
        .map(|n| match n {
            1 => base.clone(),
            n => format!("{}_{}", base, n),
        })
        .find(free)
        .unwrap_or_default()
}

/// A connector that is not saved, as its client needs it.
fn unsaved(key: &str, title: &str, url: &str, header_names: Vec<String>) -> Arc<McpServerSpec> {
    Arc::new(custom_spec(&Row {
        id: 0,
        key: key.into(),
        source: Source::Custom,
        title: title.into(),
        url: url.into(),
        description: String::new(),
        use_for: String::new(),
        enabled: false,
        header_names,
        auth_method: None,
        permissions: Permissions::default(),
        config_rev: 0,
        tested_rev: None,
        last_test_ok: None,
        last_tested_at: None,
        last_test_message: None,
        tools: Vec::new(),
        server_info: Map::new(),
    }))
}

/// Test a connector with values that are not saved.
async fn trial(app: &AppState, spec: &Arc<McpServerSpec>, sent: &Credentials) -> ServerCheck {
    match app.agent.mcp().trial(spec) {
        Some(client) => client.check(sent).await,
        None => ServerCheck {
            latency_ms: 0,
            result: Err(errors::unreachable(spec, "no transport")),
        },
    }
}

/// `POST /agent/api/mcp/probe`: what is at an address. `detected` is `none`
/// when the server answered, `header` when it wants a credential;
/// `browser_sign_in` when that credential is a sign-in in the browser,
/// which only a key can stand in for now.
pub async fn probe(app: &AppState, body: &Map<String, Value>) -> Refused<Value> {
    let url = checked_url(app, body.get("url")).await?;
    let host = url.host_str().unwrap_or_default().to_string();
    let spec = unsaved("probe", &host, url.as_str(), Vec::new());
    let check = trial(app, &spec, &Credentials::default()).await;
    let (detected, browser_sign_in, info) = match check.result {
        Ok(answered) => ("none", false, answered.server_info),
        Err(McpError {
            kind: Kind::Refused { sign_in },
            ..
        }) => ("header", sign_in, Map::new()),
        Err(McpError {
            kind: Kind::Protocol(_),
            ..
        }) => return refuse(422, NOT_MCP),
        Err(e) => return refuse(422, e.message),
    };
    let own_name = |field: &str| info.get(field).and_then(Value::as_str);
    Ok(json!({
        "url": url.as_str(),
        "host": host,
        "detected": detected,
        "browser_sign_in": browser_sign_in,
        "name": own_name("title").or_else(|| own_name("name")).unwrap_or(&host),
        "server_info": manage::server_info_json(&info),
    }))
}

/// `POST /agent/api/mcp/servers`: test a new connector, then save it
/// switched on. Answers the name it was saved under.
pub async fn add(app: &Arc<AppState>, body: &Map<String, Value>) -> Refused<String> {
    let method = auth_method(body)?;
    let url = checked_url(app, body.get("url")).await?;
    let host = plain(url.host_str().unwrap_or_default(), MAX_TITLE_CHARS);
    let mut edit = fields(body, url, &[])?;
    if edit.title.is_empty() {
        edit.title = host;
    }
    if method == AuthMethod::Header && edit.headers.is_empty() {
        return refuse(400, NEEDS_HEADER);
    }
    let given = body.get("key").cloned();
    let title = edit.title.clone();
    let key = off_runtime(app, move |app| {
        let key = chosen_key(app, given.as_ref(), &title)?;
        store::check_room(app, &key).map(|()| key)
    })
    .await?;
    let draft = Draft {
        key: key.clone(),
        title: edit.title,
        url: edit.url,
        description: edit.description,
        use_for: edit.use_for,
        headers: new_values(edit.headers),
        auth_method: method,
    };
    let names = draft.headers.iter().map(|(name, _)| name.clone()).collect();
    let spec = unsaved(&draft.key, &draft.title, &draft.url, names);
    let check = trial(app, &spec, &Credentials::new(draft.headers.clone())).await;
    let tested = passed(&spec, check)?;
    off_runtime(app, move |app| store::create(app, &draft, &tested)).await?;
    Ok(key)
}

/// The values of headers none of which is kept (a new connector has none
/// to keep, which `headers::checked` has refused already).
fn new_values(headers: Vec<Header>) -> Vec<(String, Secret)> {
    headers
        .into_iter()
        .filter_map(|h| match h.value {
            Given::New(value) => Some((h.name, value)),
            Given::Kept => None,
        })
        .collect()
}

/// A trial that passed, as it is saved; one that did not is the refusal.
fn passed(spec: &McpServerSpec, check: ServerCheck) -> Refused<store::Tested> {
    let tested = manage::tested(spec, &check);
    if !tested.ok {
        return refuse(422, tested.message);
    }
    Ok(tested)
}

/// `PUT /agent/api/mcp/servers/{key}/auth`: change the headers a connector
/// sends once the server has answered with the new ones. Its switch stays
/// as it was.
pub async fn change_auth(
    app: &Arc<AppState>,
    connector: &Connector,
    body: &Map<String, Value>,
) -> Refused<()> {
    let Some(row) = connector.row.clone().filter(|r| r.source == Source::Custom) else {
        let fixed = format!("{} signs in as OpenAlgo set it up.", connector.spec.title);
        return refuse(409, fixed);
    };
    let method = auth_method(body)?;
    checked_url(app, Some(&json!(row.url))).await?;
    let headers =
        headers::checked(body.get("headers"), &row.header_names).map_err(Refusal::bad_request)?;
    if method == AuthMethod::Header && headers.is_empty() {
        return refuse(400, NEEDS_HEADER);
    }
    let spec = connector.spec.clone();
    let (headers, sent) = off_runtime(app, move |app| {
        let sent = values_to_send(app, &spec, &headers)?;
        Ok((headers, sent))
    })
    .await?;
    let names = headers.iter().map(|h| h.name.clone()).collect();
    let spec = unsaved(&row.key, &row.title, &row.url, names);
    let tested = passed(&spec, trial(app, &spec, &sent).await)?;
    let edit = Edit {
        version: row.version(),
        title: row.title,
        url: row.url,
        description: row.description,
        use_for: row.use_for,
        headers,
        auth_method: Some(method),
        proven: Some(Proven {
            tested,
            enabled: row.enabled,
        }),
    };
    off_runtime(app, move |app| store::update(app, &row.key, &edit)).await
}

/// What a test of changed headers sends: each new value, and the saved one
/// of each header kept.
fn values_to_send(
    app: &AppState,
    spec: &McpServerSpec,
    headers: &[Header],
) -> Refused<Credentials> {
    let keeps = headers.iter().any(|h| matches!(h.value, Given::Kept));
    let saved = if keeps {
        credentials_for(app, spec).map_err(|e| Refusal::new(409, e.message, None))?
    } else {
        Credentials::default()
    };
    let value_of = |header: &Header| match &header.value {
        Given::New(value) => Some(value.clone()),
        Given::Kept => saved
            .headers()
            .find(|(name, _)| *name == header.name)
            .map(|(_, value)| value.clone()),
    };
    Ok(Credentials::new(
        headers
            .iter()
            .filter_map(|h| Some((h.name.clone(), value_of(h)?)))
            .collect(),
    ))
}

/// Database work of one of these operations, on the blocking pool.
pub async fn off_runtime<T: Send + 'static>(
    app: &Arc<AppState>,
    work: impl FnOnce(&AppState) -> Refused<T> + Send + 'static,
) -> Refused<T> {
    app.off_runtime(work)
        .await
        .unwrap_or_else(|_| refuse(500, "OpenAlgo could not change the connector. Try again."))
}
