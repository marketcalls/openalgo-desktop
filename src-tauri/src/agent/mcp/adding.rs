//! Adding a connector in two steps, and changing how one proves who it is
//! (the web's `mcp/adding.py` and `change_auth` in `manage.py`).
//!
//! - [`probe`] saves nothing: it checks an address as a save would, starts
//!   a session with no credential, and says whether an MCP server answers
//!   there, whether it wants a key or a sign-in, and what it calls itself.
//! - [`add`] saves a connector, switched on, only after a test with exactly
//!   those settings passed. One the trader signs in to is signed in first
//!   ([`sign_in_new`]) and saved the same way with what that gave
//!   ([`add_signed_in`]).
//! - [`change_auth`] holds an existing one to the same. Only a sign-in in the
//!   browser, which the trader has yet to make, is saved before it is known
//!   to work; the connector is off until then.

use super::address::{self, OwnServer};
use super::client::ServerCheck;
use super::errors::{self, Kind, McpError};
use super::headers::{self, Credentials, Given, Header};
use super::manage;
use super::oauth::client::OwnClient;
use super::oauth::flow::{self, reach_for, Back, Begin, What};
use super::oauth::record::Record;
use super::oauth::{client as sign_in_client, discovery, tokens, words};
use super::permissions::Permissions;
use super::registry::{custom_spec, Connector, McpServerSpec, Source};
use super::server_info::plain;
use super::store::{self, AuthMethod, Draft, Edit, Proven, Row, Version};
use super::{credentials_for, modules};
use crate::agent::chatgpt::custody::Began;
use crate::agent::reply::Refusal;
use crate::security::Secret;
use crate::state::AppState;
use serde_json::{json, Map, Value};
use std::sync::Arc;
use url::Url;

pub(super) const MAX_TITLE_CHARS: usize = 80;
pub(super) const MAX_DESCRIPTION_CHARS: usize = 500;
pub(super) const MAX_USE_FOR_CHARS: usize = 300;
const MAX_KEY_CHARS: usize = 32;

/// Names a connector may not take: the Agent uses them for something else.
const RESERVED_KEYS: [&str; 3] = ["openalgo", "nse_bhavcopy", "nse_cm_market"];

const NOT_MCP: &str = "This address did not answer as an MCP server. Check that it is the server's MCP address, often ending in /mcp.";
const SIGN_IN_FIRST: &str =
    "Sign in to the service first. OpenAlgo saves the connector once it answered.";
const OWN_HEADER: &str = "A connector you sign in to sends its own Authorization header. Remove the one you entered, or choose a key instead.";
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
        auth: None,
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
    let began = Began::now(app);
    let url = checked_url(app, body.get("url")).await?;
    let edit = Edit {
        version: connector.spec.version,
        ..fields(body, url, &connector.spec.header_names)?
    };
    if edit.title.is_empty() {
        return refuse(400, "Enter a title.");
    }
    if let Some(method) = connector.row.as_ref().and_then(|r| r.auth_method) {
        fits(method, &edit.headers)?;
    }
    // A sign-in made for one address is not for another.
    let left = match connector.spec.signs_in && edit.url != connector.spec.url {
        true => saved_sign_in(app, connector).await?,
        false => None,
    };
    let key = connector.spec.key.clone();
    off_runtime(app, move |app| store::update(app, began, &key, &edit)).await?;
    app.agent.mcp().sign_ins().forget(&connector.spec.key);
    if let Some(left) = left {
        end_at_service(app, &left).await;
    }
    Ok(())
}

/// `DELETE /agent/api/mcp/servers/{key}`: a connector the trader added, the
/// values saved for it, its sign-in and its client.
pub async fn delete(app: &Arc<AppState>, key: String) -> Refused<Value> {
    let left = off_runtime(app, move |app| manage::delete(app, &key)).await?;
    if let Some(left) = left {
        end_at_service(app, &left).await;
    }
    Ok(json!({"status": "success"}))
}

fn auth_method(body: &Map<String, Value>) -> Refused<AuthMethod> {
    match body.get("auth_method").and_then(Value::as_str) {
        Some("header") => Ok(AuthMethod::Header),
        Some("none") => Ok(AuthMethod::None),
        Some("oauth") => Ok(AuthMethod::Browser),
        Some("auto") => Ok(AuthMethod::Auto),
        _ => refuse(
            400,
            "Choose how OpenAlgo signs in: oauth, auto, header or none.",
        ),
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
pub(super) fn free_key(title: &str, taken: &[String]) -> String {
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
fn unsaved(
    (key, title, url): (&str, &str, &str),
    header_names: Vec<String>,
    auth_method: Option<AuthMethod>,
) -> Arc<McpServerSpec> {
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
        auth_method,
        permissions: Permissions::default(),
        config_rev: 0,
        tested_rev: None,
        last_test_ok: None,
        last_tested_at: None,
        last_test_message: None,
        tools: Vec::new(),
        server_info: Map::new(),
        shows_views: true,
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
/// when the server answered; when it wants a credential, `oauth` for a
/// sign-in in the browser its service describes, `auto` when that service
/// only takes a client ID and secret, and else `header`. `registration` says
/// that OpenAlgo can register itself there. `token_host` gets the client ID
/// and secret, and `sign_in_refused` says why a sign-in the server describes
/// is not used. `callback` is where a browser
/// opened by this page comes back to, which the trader's own OAuth client has
/// to name.
pub async fn probe(
    app: &AppState,
    body: &Map<String, Value>,
    back: Option<Back>,
) -> Refused<Value> {
    let url = checked_url(app, body.get("url")).await?;
    let host = url.host_str().unwrap_or_default().to_string();
    let spec = unsaved(("probe", &host, url.as_str()), Vec::new(), None);
    let check = trial(app, &spec, &Credentials::default()).await;
    let mut refused = None;
    let (service, info) = match check.result {
        Ok(answered) => (Some(None), answered.server_info),
        Err(McpError {
            kind: Kind::Refused { .. },
            ..
        }) => {
            let reach = reach_for(app, url.as_str())?;
            let found = discovery::discover(&reach).await.unwrap_or_else(|apart| {
                refused = Some(apart.message().to_string());
                None
            });
            (found.map(Some), Map::new())
        }
        Err(McpError {
            kind: Kind::Protocol(_),
            ..
        }) => return refuse(422, NOT_MCP),
        Err(e) => return refuse(422, e.message),
    };
    let detected = match &service {
        Some(None) => "none",
        Some(Some(service)) if service.page.is_some() => "oauth",
        Some(Some(_)) => "auto",
        None => "header",
    };
    let service = service.flatten();
    let own_name = |field: &str| info.get(field).and_then(Value::as_str);
    Ok(json!({
        "url": url.as_str(),
        "host": host,
        "detected": detected,
        "registration": service
            .as_ref()
            .is_some_and(|s| s.page.is_some() && s.registration.is_some()),
        "client_credentials": service.as_ref().is_some_and(|s| s.own_access),
        "provider": service.as_ref().map(|s| s.host()),
        "token_host": service.as_ref().map(|s| s.token_host()),
        "sign_in_refused": refused,
        "callback": back.map(|back| back.address()),
        "name": own_name("title").or_else(|| own_name("name")).unwrap_or(&host),
        "server_info": manage::server_info_json(&info),
    }))
}

/// A connector to add, every field checked, with the name it gets.
async fn draft(
    app: &Arc<AppState>,
    body: &Map<String, Value>,
    method: AuthMethod,
) -> Refused<Draft> {
    let url = checked_url(app, body.get("url")).await?;
    let host = plain(url.host_str().unwrap_or_default(), MAX_TITLE_CHARS);
    let mut edit = fields(body, url, &[])?;
    if edit.title.is_empty() {
        edit.title = host;
    }
    fits(method, &edit.headers)?;
    let given = body.get("key").cloned();
    let title = edit.title.clone();
    let key = off_runtime(app, move |app| {
        let key = chosen_key(app, given.as_ref(), &title)?;
        store::check_room(app, &key).map(|()| key)
    })
    .await?;
    Ok(Draft {
        key,
        title: edit.title,
        url: edit.url,
        description: edit.description,
        use_for: edit.use_for,
        headers: new_values(edit.headers),
        auth_method: method,
        sign_in: None,
    })
}

/// Whether the headers go with a way to sign in.
fn fits(method: AuthMethod, headers: &[Header]) -> Refused<()> {
    let own = |h: &Header| h.name.eq_ignore_ascii_case(headers::AUTHORIZATION);
    match method {
        AuthMethod::Header if headers.is_empty() => refuse(400, NEEDS_HEADER),
        _ if method.signs_in() && headers.iter().any(own) => refuse(409, OWN_HEADER),
        _ => Ok(()),
    }
}

/// Save a connector its server has just answered to.
async fn save_new(app: &Arc<AppState>, began: Began, draft: Draft) -> Refused<String> {
    let key = draft.key.clone();
    let names = draft.headers.iter().map(|(name, _)| name.clone()).collect();
    let at = (draft.key.as_str(), draft.title.as_str(), draft.url.as_str());
    let spec = unsaved(at, names, Some(draft.auth_method));
    let mut sent = Credentials::new(draft.headers.clone());
    if let Some(tokens) = draft.sign_in.as_ref().and_then(|s| s.tokens.as_ref()) {
        sent = sent.with_access(tokens.access.clone());
    }
    let tested = passed(&spec, trial(app, &spec, &sent).await)?;
    off_runtime(app, move |app| store::create(app, began, &draft, &tested)).await?;
    Ok(key)
}

/// `POST /agent/api/mcp/servers`: test a new connector, then save it
/// switched on. Answers the name it was saved under.
pub async fn add(app: &Arc<AppState>, body: &Map<String, Value>) -> Refused<String> {
    let began = Began::now(app);
    let method = auth_method(body)?;
    if method == AuthMethod::Browser {
        return refuse(409, SIGN_IN_FIRST);
    }
    let own = OwnClient::given(body)?;
    let mut draft = draft(app, body, method).await?;
    if method != AuthMethod::Auto {
        return save_new(app, began, draft).await;
    }
    let own = own.ok_or_else(|| Refusal::bad_request(words::NEEDS_SECRET))?;
    let record = tokens::connect(app, (&draft.url, &draft.title), own, None).await?;
    draft.sign_in = Some(record.clone());
    let saved = save_new(app, began, draft).await;
    if saved.is_err() {
        end_at_service(app, &record).await;
    }
    saved
}

/// Access that was given and is not kept does not stay open at the service.
async fn end_at_service(app: &AppState, record: &Record) {
    if let Ok(reach) = reach_for(app, &record.url) {
        sign_in_client::revoke(&reach, record).await;
    }
}

/// `POST /agent/api/mcp/sign-ins`: sign in to a connector that is not saved
/// yet. Nothing is saved until the trader came back and the server answered.
pub async fn sign_in_new(
    app: &Arc<AppState>,
    body: &Map<String, Value>,
    (owner, back): (String, Back),
) -> Refused<Value> {
    let client = OwnClient::given(body)?;
    let draft = draft(app, body, AuthMethod::Browser).await?;
    let begin = Begin {
        url: draft.url.clone(),
        title: draft.title.clone(),
        what: What::New(Box::new(draft)),
        client,
        saved: None,
        back,
        owner,
    };
    flow::start(app, begin).await
}

/// Save a new connector with the sign-in just made for it. Called in a task
/// of its own (`oauth::flow::finish`), which ends the sign-in when this does
/// not succeed.
pub async fn add_signed_in(
    app: &Arc<AppState>,
    began: Began,
    draft: Draft,
    record: Record,
) -> Refused<String> {
    let draft = Draft {
        sign_in: Some(record),
        ..draft
    };
    save_new(app, began, draft).await
}

/// `POST /agent/api/mcp/servers/{key}/sign-in`: sign in to a saved connector,
/// or reconnect it. One with a client ID and secret of its own is connected
/// at once; the status then says it succeeded.
pub async fn sign_in(
    app: &Arc<AppState>,
    connector: &Connector,
    (owner, back): (String, Back),
) -> Refused<Value> {
    let began = Began::now(app);
    let row = signing_in(connector)?;
    checked_url(app, Some(&json!(row.url))).await?;
    let saved = saved_sign_in(app, connector).await?;
    if row.auth_method == Some(AuthMethod::Auto) {
        let saved = saved.ok_or_else(|| words::conflict(words::NEEDS_SECRET))?;
        let own = OwnClient {
            id: saved.client.id.clone(),
            secret: saved.client.secret.clone(),
        };
        let record = tokens::connect(app, (&row.url, &row.title), own, Some(&saved)).await?;
        let (key, version, given) = (row.key.clone(), row.version(), record.clone());
        let kept = off_runtime(app, move |app| {
            store::put_sign_in(app, began, (&key, version), &given)
        });
        if let Err(refused) = kept.await {
            end_at_service(app, &record).await;
            return Err(refused);
        }
        manage::test(app, Some(&json!({"server": row.key}))).await?;
        return Ok(json!({"flow_id": "", "state": "succeeded", "message": null}));
    }
    let begin = Begin {
        what: What::Saved {
            key: row.key.clone(),
            version: row.version(),
        },
        url: row.url,
        title: row.title,
        client: None,
        saved,
        back,
        owner,
    };
    flow::start(app, begin).await
}

/// The row of a connector the trader signs in to.
pub fn signing_in(connector: &Connector) -> Refused<Row> {
    let signs_in = |row: &Row| row.auth_method.is_some_and(AuthMethod::signs_in);
    connector.row.clone().filter(signs_in).ok_or_else(|| {
        words::conflict(&format!(
            "{} is not a connector you sign in to. Change how it signs in on its Configuration tab.",
            connector.spec.title
        ))
    })
}

async fn saved_sign_in(app: &Arc<AppState>, connector: &Connector) -> Refused<Option<Record>> {
    let spec = connector.spec.clone();
    off_runtime(app, move |app| match store::sign_in(app, &spec) {
        store::SignedIn::Is(stored) => Ok(stored.record()),
        store::SignedIn::Changed => Err(words::conflict(store::CHANGED)),
    })
    .await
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

/// `PUT /agent/api/mcp/servers/{key}/auth`: change how a connector proves who
/// it is, once its server has answered to the new way. Its switch stays as it
/// was; with a sign-in in the browser it goes off until that is made. The
/// sign-in it had is ended.
pub async fn change_auth(
    app: &Arc<AppState>,
    connector: &Connector,
    body: &Map<String, Value>,
) -> Refused<()> {
    let began = Began::now(app);
    let Some(row) = connector.row.clone().filter(|r| r.source == Source::Custom) else {
        let fixed = format!("{} signs in as OpenAlgo set it up.", connector.spec.title);
        return refuse(409, fixed);
    };
    let method = auth_method(body)?;
    checked_url(app, Some(&json!(row.url))).await?;
    let headers =
        headers::checked(body.get("headers"), &row.header_names).map_err(Refusal::bad_request)?;
    fits(method, &headers)?;
    let client = OwnClient::given(body)?;
    let before = match connector.spec.signs_in {
        true => saved_sign_in(app, connector).await?,
        false => None,
    };
    let (record, proven) = match method {
        AuthMethod::Browser => (to_sign_in(app, &row, client).await?, false),
        AuthMethod::Auto => {
            let own = client.ok_or_else(|| Refusal::bad_request(words::NEEDS_SECRET))?;
            let at = (row.url.as_str(), row.title.as_str());
            (Some(tokens::connect(app, at, own, None).await?), true)
        }
        AuthMethod::Header | AuthMethod::None => (None, true),
    };
    let given = record.clone();
    let auth = (method, record);
    let changed = save_auth(app, began, connector, row, headers, auth, proven).await;
    match &changed {
        Ok(()) => {
            app.agent.mcp().sign_ins().forget(&connector.spec.key);
            if let Some(before) = before {
                end_at_service(app, &before).await;
            }
        }
        Err(_) => {
            if let Some(given) = given {
                end_at_service(app, &given).await;
            }
        }
    }
    changed
}

/// A sign-in in the browser still to make, with the trader's own client when
/// they entered one.
async fn to_sign_in(
    app: &AppState,
    row: &Row,
    client: Option<OwnClient>,
) -> Refused<Option<Record>> {
    let service = discovery::discover(&reach_for(app, &row.url)?)
        .await?
        .ok_or_else(|| words::conflict(words::NOT_OFFERED))?;
    if service.page.is_none() {
        return Err(words::conflict(words::NOT_IN_BROWSER));
    }
    if client.is_none() && service.registration.is_none() {
        return Err(words::conflict(words::NO_REGISTRATION));
    }
    Ok(client.map(|own| Record::new(&row.url, &service, own.at(&service), None)))
}

/// Save a new way to prove who a connector is, tested first when `proven`.
async fn save_auth(
    app: &Arc<AppState>,
    began: Began,
    connector: &Connector,
    row: Row,
    headers: Vec<Header>,
    auth: (AuthMethod, Option<Record>),
    proven: bool,
) -> Refused<()> {
    let spec = connector.spec.clone();
    let (headers, sent) = off_runtime(app, move |app| {
        let sent = values_to_send(app, &spec, &headers)?;
        Ok((headers, sent))
    })
    .await?;
    let proven = if proven {
        let names = headers.iter().map(|h| h.name.clone()).collect();
        let spec = unsaved((&row.key, &row.title, &row.url), names, Some(auth.0));
        let sent = match auth.1.as_ref().and_then(|record| record.tokens.as_ref()) {
            Some(tokens) => sent.with_access(tokens.access.clone()),
            None => sent,
        };
        Some(Proven {
            tested: passed(&spec, trial(app, &spec, &sent).await)?,
            enabled: row.enabled,
        })
    } else {
        None
    };
    let edit = Edit {
        version: row.version(),
        title: row.title,
        url: row.url,
        description: row.description,
        use_for: row.use_for,
        headers,
        auth: Some(auth),
        proven,
    };
    off_runtime(app, move |app| store::update(app, began, &row.key, &edit)).await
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
