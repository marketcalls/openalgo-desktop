//! A sign-in in the browser (the web's `start`, `callback`, `confirm`): the
//! page it opens, the browser coming back, and the code spent once the
//! trader presses Connect in OpenAlgo.
//!
//! The browser comes back to OpenAlgo's own server, at an address that does
//! not change, because the trader's own OAuth client names it at the service.
//! That route is public, as the browser the app opens has no session here, so
//! what it is given is not believed on its own. An answer belongs to a
//! sign-in when it carries its `state` (256 random bits, compared in constant
//! time, taken one time, for five minutes), and
//!
//! - begun on this computer, when it comes from this computer and asks for
//!   exactly the address the sign-in named ([`Back::ThisComputer`]);
//! - begun in a browser elsewhere, when that browser brings the same OpenAlgo
//!   session back, at OpenAlgo's public https address ([`Back::Public`]).
//!
//! An answer that names another service than the one asked is turned away
//! (RFC 9207), also one that names none where the service says it always does.
//!
//! The code is kept here, in memory, until the trader has seen in OpenAlgo
//! which service signed them in. Only then is it exchanged, in a task the app
//! owns: a page that goes away would otherwise drop the tokens of a code that
//! is spent. Sign-ins end when the app signs out, locks, resets or quits
//! ([`Flows::stop`]); at most [`MAX_FLOWS`] are kept, and for ten minutes.

use super::client::{self, OwnClient};
use super::discovery::{self, Service};
use super::reach::Reach;
use super::record::Record;
use super::{client::Client, words};
use crate::agent::chatgpt::custody::Began;
use crate::agent::chatgpt::oauth::random_text;
use crate::agent::chatgpt::signin::unix;
use crate::agent::mcp::store::{self, Draft, Version};
use crate::agent::mcp::{adding, manage};
use crate::agent::reply::Refusal;
use crate::security::Secret;
use crate::state::AppState;
use base64::Engine;
use parking_lot::Mutex;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::Arc;
use subtle::ConstantTimeEq;
use url::Url;

/// Where the browser comes back to.
pub const CALLBACK_PATH: &str = "/agent/mcp/oauth/callback";
/// How long the trader has to sign in, and then to press Connect.
const LIFETIME: f64 = 300.0;
/// How long a finished one is still answered to the page that asks.
const KEPT: f64 = 300.0;
const MAX_FLOWS: usize = 8;
const MAX_CODE: usize = 4096;
const MAX_PARAMETERS: usize = 32;

/// What is signed in.
pub enum What {
    /// A connector as it was saved when the sign-in began.
    Saved { key: String, version: Version },
    /// One that is saved only once its server answered to the sign-in.
    New(Box<Draft>),
}

impl What {
    fn key(&self) -> &str {
        match self {
            What::Saved { key, .. } => key,
            What::New(draft) => &draft.key,
        }
    }
}

/// Where the browser comes back to, and how OpenAlgo knows it again.
#[derive(Debug, Clone, PartialEq)]
pub enum Back {
    ThisComputer(u16),
    /// OpenAlgo's own https origin.
    Public(String),
}

impl Back {
    /// For a page opened on this computer, or at `host` from elsewhere.
    pub fn of(app: &AppState, local: bool, host: Option<&str>) -> Result<Back, Refusal> {
        let config = app.server_config();
        if local {
            return Ok(Back::ThisComputer(config.http_port));
        }
        config
            .host_server
            .as_deref()
            .and_then(|address| Url::parse(address).ok())
            .filter(|url| url.scheme() == "https")
            .map(|url| url.origin().ascii_serialization())
            .filter(|origin| {
                // At another address the browser would come back without its
                // session.
                host.is_some_and(|h| *origin == format!("https://{}", h.to_ascii_lowercase()))
            })
            .map(Back::Public)
            .ok_or_else(|| words::conflict(words::PLAIN_HTTP))
    }

    pub fn address(&self) -> String {
        match self {
            Back::ThisComputer(port) => format!("http://127.0.0.1:{}{}", port, CALLBACK_PATH),
            Back::Public(origin) => format!("{}{}", origin, CALLBACK_PATH),
        }
    }
}

/// A sign-in to begin.
pub struct Begin {
    pub what: What,
    /// The connector's address, as it is or will be saved.
    pub url: String,
    pub title: String,
    /// The client the trader entered now; else `saved`'s own one is used.
    pub client: Option<OwnClient>,
    pub saved: Option<Record>,
    pub back: Back,
    /// The OpenAlgo session it belongs to.
    pub owner: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Waiting,
    /// The browser came back; the trader has not pressed Connect yet.
    Returned,
    Finishing,
    Succeeded,
    Failed,
    Cancelled,
    Expired,
}

impl Phase {
    fn as_str(self) -> &'static str {
        match self {
            Phase::Waiting => "waiting",
            Phase::Returned => "returned",
            Phase::Finishing => "finishing",
            Phase::Succeeded => "succeeded",
            Phase::Failed => "failed",
            Phase::Cancelled => "cancelled",
            Phase::Expired => "expired",
        }
    }

    fn is_open(self) -> bool {
        matches!(self, Phase::Waiting | Phase::Returned)
    }
}

/// What the code is exchanged with. Gone once it is.
struct Kept {
    what: What,
    url: String,
    title: String,
    client: Client,
    service: Service,
    redirect: String,
    verifier: Secret,
    code: Option<Secret>,
    began: Began,
}

struct Flow {
    id: String,
    key: String,
    owner: String,
    back: Back,
    state: Secret,
    issuer: String,
    names_itself: bool,
    provider: String,
    token_host: String,
    page: Secret,
    /// Unix seconds an open one ends, and a finished one is forgotten.
    until: f64,
    phase: Phase,
    message: Option<String>,
    kept: Option<Box<Kept>>,
}

impl Flow {
    fn end(&mut self, phase: Phase, message: Option<&str>, now: f64) {
        self.phase = phase;
        self.message = message.map(str::to_string);
        self.kept = None;
        self.until = now + KEPT;
    }

    /// It as the page that began it reads it: never the code, and the
    /// address to open only while it is waited for.
    fn to_json(&self) -> Value {
        let until = chrono::DateTime::from_timestamp(self.until as i64, 0);
        let waiting = self.phase == Phase::Waiting;
        json!({
            "flow_id": self.id,
            "state": self.phase.as_str(),
            "authorization_url": waiting.then(|| self.page.expose()),
            "provider": self.provider,
            "token_host": self.token_host,
            "expires_at": until.map(|t| t.to_rfc3339()),
            "message": self.message,
        })
    }

    /// Whether the browser that came back is the one this sign-in waits for.
    fn is_back(&self, arrived: &Arrived<'_>) -> bool {
        match &self.back {
            Back::ThisComputer(port) => {
                arrived.local && arrived.host == Some(format!("127.0.0.1:{}", port).as_str())
            }
            Back::Public(_) => arrived.session == Some(self.owner.as_str()),
        }
    }
}

/// A browser that came back.
pub struct Arrived<'a> {
    pub query: &'a str,
    pub local: bool,
    pub host: Option<&'a str>,
    /// The OpenAlgo session it brought.
    pub session: Option<&'a str>,
}

/// The plain page it is answered with.
#[derive(Debug, PartialEq, Eq)]
pub struct Page {
    pub status: u16,
    pub text: &'static str,
}

const INVALID: Page = Page {
    status: 400,
    text: words::PAGE_INVALID,
};

/// Each parameter once, or nothing: two codes or two states are somebody's
/// doing.
fn parameters(query: &str) -> Option<HashMap<String, Secret>> {
    let mut seen = HashMap::new();
    for (name, value) in url::form_urlencoded::parse(query.as_bytes()) {
        let twice = seen.insert(name.into_owned(), Secret::new(value)).is_some();
        if twice || seen.len() > MAX_PARAMETERS {
            return None;
        }
    }
    Some(seen)
}

/// The sign-ins in the browser now.
#[derive(Default)]
pub struct Flows(Mutex<Vec<Flow>>);

impl Flows {
    /// End every one: the app signs out, locks or quits.
    pub fn stop(&self) {
        self.0.lock().clear();
    }

    fn settled(flows: &mut Vec<Flow>, now: f64) {
        for flow in flows.iter_mut() {
            if flow.phase.is_open() && flow.until <= now {
                flow.end(Phase::Expired, Some(words::EXPIRED), now);
            }
        }
        flows.retain(|flow| flow.until > now || flow.phase == Phase::Finishing);
    }

    /// Keep a new one in place of any other of the same connector.
    fn put(&self, flow: Flow, now: f64) -> Value {
        let mut flows = self.0.lock();
        Self::settled(&mut flows, now);
        flows.retain(|other| other.key != flow.key || other.phase == Phase::Finishing);
        if flows.len() >= MAX_FLOWS {
            flows.remove(0);
        }
        let shown = flow.to_json();
        flows.push(flow);
        shown
    }

    fn with<T>(
        &self,
        (owner, id): (&str, &str),
        now: f64,
        act: impl FnOnce(&mut Flow) -> Result<T, Refusal>,
    ) -> Result<T, Refusal> {
        let mut flows = self.0.lock();
        Self::settled(&mut flows, now);
        flows
            .iter_mut()
            .find(|flow| flow.id == id && flow.owner == owner)
            .ok_or_else(|| Refusal::new(404, words::GONE, None))
            .and_then(act)
    }

    /// Where a sign-in is, for the session that began it.
    pub fn status(&self, app: &AppState, owner: &str, id: &str) -> Result<Value, Refusal> {
        self.with((owner, id), unix(app), |flow| Ok(flow.to_json()))
    }

    pub fn cancel(&self, app: &AppState, owner: &str, id: &str) -> Result<Value, Refusal> {
        let now = unix(app);
        self.with((owner, id), now, |flow| {
            if flow.phase.is_open() {
                flow.end(Phase::Cancelled, Some(words::CANCELLED), now);
            }
            Ok(flow.to_json())
        })
    }

    /// End a connector's sign-in: it was changed, signed out or deleted.
    pub fn forget(&self, key: &str) {
        self.0.lock().retain(|flow| flow.key != key);
    }

    /// The browser came back. Nothing is asked of anybody: the code is kept
    /// with the sign-in it belongs to.
    pub fn arrived(&self, app: &AppState, arrived: &Arrived<'_>) -> Page {
        let now = unix(app);
        let Some(mut given) = parameters(arrived.query) else {
            return INVALID;
        };
        let Some(state) = given.remove("state") else {
            return INVALID;
        };
        let mut flows = self.0.lock();
        Self::settled(&mut flows, now);
        // Every one is compared, so the time it takes names none.
        let mut found = None;
        for (at, flow) in flows.iter().enumerate() {
            let same = flow
                .state
                .expose()
                .as_bytes()
                .ct_eq(state.expose().as_bytes());
            if bool::from(same) {
                found = Some(at);
            }
        }
        let Some(flow) = found.and_then(|at| flows.get_mut(at)) else {
            return INVALID;
        };
        if flow.phase != Phase::Waiting || !flow.is_back(arrived) {
            return INVALID;
        }
        match given.get("iss") {
            Some(from) if from.expose() != flow.issuer => return INVALID,
            None if flow.names_itself => return INVALID,
            _ => {}
        }
        match (given.remove("code"), given.contains_key("error")) {
            (None, true) => {
                flow.end(Phase::Failed, Some(words::NOT_APPROVED), now);
                Page {
                    status: 200,
                    text: words::PAGE_REFUSED,
                }
            }
            (Some(code), false) if (1..=MAX_CODE).contains(&code.expose().len()) => {
                if let Some(kept) = flow.kept.as_mut() {
                    kept.code = Some(code);
                }
                flow.phase = Phase::Returned;
                flow.until = now + LIFETIME;
                Page {
                    status: 200,
                    text: words::PAGE_BACK,
                }
            }
            _ => INVALID,
        }
    }

    /// The trader pressed Connect: what the code is spent with, one time.
    fn take(&self, now: f64, owner: &str, id: &str) -> Result<Box<Kept>, Refusal> {
        self.with((owner, id), now, |flow| {
            let kept = (flow.phase == Phase::Returned).then(|| flow.kept.take());
            let kept = kept.flatten().ok_or_else(|| words::conflict(words::GONE))?;
            flow.phase = Phase::Finishing;
            Ok(kept)
        })
    }

    fn finished(&self, id: &str, now: f64, refused: Option<&str>) {
        let mut flows = self.0.lock();
        if let Some(flow) = flows.iter_mut().find(|flow| flow.id == id) {
            let phase = match refused {
                None => Phase::Succeeded,
                Some(_) => Phase::Failed,
            };
            flow.end(phase, refused, now);
        }
    }
}

/// The servers the sign-in of the connector at `url` may reach.
pub fn reach_for(app: &AppState, url: &str) -> Result<Reach, Refusal> {
    let url = Url::parse(url).map_err(|_| words::conflict(words::NOT_OFFERED))?;
    Ok(Reach::new(
        url,
        app.server_config().http_port,
        app.agent.mcp().lookup(),
    ))
}

fn challenge(verifier: &Secret) -> String {
    let digest = Sha256::digest(verifier.expose().as_bytes());
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(digest)
}

/// The client a sign-in is made as. A saved one of the trader's own is used
/// at the service it was made at and nowhere else.
async fn client_for(
    reach: &Reach,
    service: &Service,
    begin: &mut Begin,
    redirect: &str,
) -> Result<Client, Refusal> {
    if let Some(own) = begin.client.take() {
        return Ok(own.at(service));
    }
    match begin.saved.take().filter(|record| record.client.own) {
        Some(saved) => same_service(&saved, service).map(|own| own.at(service)),
        None => client::register(reach, service, redirect, &begin.title).await,
    }
}

/// A saved client of the trader's, for the service it was made at.
pub fn same_service(saved: &Record, service: &Service) -> Result<OwnClient, Refusal> {
    if saved.issuer.trim_end_matches('/') != service.issuer.trim_end_matches('/') {
        let host = |issuer: &str| {
            let url = Url::parse(issuer).ok();
            let host = url.and_then(|u| u.host_str().map(str::to_string));
            host.unwrap_or_else(|| issuer.to_string())
        };
        let refused = words::other_service(&host(&saved.issuer), &host(&service.issuer));
        return Err(words::conflict(&refused));
    }
    Ok(OwnClient {
        id: saved.client.id.clone(),
        secret: saved.client.secret.clone(),
    })
}

/// Begin a sign-in: find the service, register with it where it takes that,
/// and answer the page to open.
pub async fn start(app: &Arc<AppState>, mut begin: Begin) -> Result<Value, Refusal> {
    let began = Began::now(app);
    let reach = reach_for(app, &begin.url)?;
    let service = discovery::discover(&reach)
        .await?
        .ok_or_else(|| words::conflict(words::NOT_OFFERED))?;
    let Some(mut page) = service.page.clone() else {
        return Err(words::conflict(words::NOT_IN_BROWSER));
    };
    let redirect = begin.back.address();
    let client = client_for(&reach, &service, &mut begin, &redirect).await?;
    let (state, verifier) = (random_text(32), random_text(48));
    page.query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", &client.id)
        .append_pair("redirect_uri", &redirect)
        .append_pair("state", state.expose())
        .append_pair("code_challenge", &challenge(&verifier))
        .append_pair("code_challenge_method", "S256")
        .extend_pairs(service.resource(&begin.url))
        .extend_pairs((!service.scopes.is_empty()).then(|| ("scope", service.scopes.join(" "))));
    let now = unix(app);
    let flow = Flow {
        id: random_text(16).expose().to_string(),
        key: begin.what.key().to_string(),
        owner: begin.owner,
        back: begin.back,
        state,
        issuer: service.issuer.clone(),
        names_itself: service.names_itself,
        provider: service.host(),
        token_host: service.token_host(),
        page: Secret::new(page.as_str()),
        until: now + LIFETIME,
        phase: Phase::Waiting,
        message: None,
        kept: Some(Box::new(Kept {
            what: begin.what,
            url: begin.url,
            title: begin.title,
            client,
            service,
            redirect,
            verifier,
            code: None,
            began,
        })),
    };
    let flows = app.agent.mcp().sign_ins();
    let shown = flows.put(flow, now);
    if !began.is_current(app) {
        // The app signed out while the service answered, when `stop` had
        // nothing to stop yet.
        flows.stop();
        return Err(words::conflict(words::SIGNED_OUT_MEANWHILE));
    }
    tracing::info!("A sign-in to a connector waits for the browser");
    Ok(shown)
}

/// Finish a sign-in the trader confirmed: spend its code, and save what came
/// of it. Answers the connector's key.
pub async fn finish(app: &Arc<AppState>, owner: &str, id: &str) -> Result<String, Refusal> {
    let flows = app.agent.mcp().sign_ins();
    let kept = flows.take(unix(app), owner, id)?;
    let (tell, told) = tokio::sync::oneshot::channel();
    let (task_app, id) = (app.clone(), id.to_string());
    app.spawn(async move {
        let done = complete(&task_app, *kept).await;
        let refused = done.as_ref().err().map(|r| r.message().to_string());
        let flows = task_app.agent.mcp().sign_ins();
        flows.finished(&id, unix(&task_app), refused.as_deref());
        let _ = tell.send(done);
    });
    told.await
        .unwrap_or_else(|_| Err(Refusal::new(500, words::NOT_SAVED, None)))
}

/// The tokens for a code.
async fn exchange(app: &AppState, reach: &Reach, kept: &Kept) -> Result<Record, Refusal> {
    let code = kept
        .code
        .as_ref()
        .ok_or_else(|| words::conflict(words::GONE))?;
    let mut fields = vec![
        ("grant_type", "authorization_code"),
        ("code", code.expose()),
        ("redirect_uri", kept.redirect.as_str()),
        ("code_verifier", kept.verifier.expose()),
    ];
    fields.extend(kept.service.resource(&kept.url));
    let answer = client::ask(reach, &kept.service.token, &kept.client, &fields)
        .await
        .map_err(|_| Refusal::new(502, words::UNREACHABLE, None))?;
    let asked = kept.service.scopes.join(" ");
    let asked = Some(asked.as_str()).filter(|scope| !scope.is_empty());
    let tokens = client::tokens(&answer, None, asked, unix(app))
        .filter(|_| answer.ok())
        .ok_or_else(|| {
            tracing::info!(
                "A connector's sign-in gave no access: HTTP {}",
                answer.status
            );
            client::refusal(&kept.title, "the sign-in", &answer)
        })?;
    Ok(Record::new(
        &kept.url,
        &kept.service,
        kept.client.clone(),
        Some(tokens),
    ))
}

async fn complete(app: &Arc<AppState>, kept: Kept) -> Result<String, Refusal> {
    let reach = reach_for(app, &kept.url)?;
    let record = exchange(app, &reach, &kept).await?;
    // Whatever keeps it from being saved, it is not left open at the service.
    let saved = match kept.began.is_current(app) {
        true => save(app, kept.began, kept.what, &record).await,
        false => Err(words::conflict(words::SIGNED_OUT_MEANWHILE)),
    };
    if saved.is_err() {
        client::revoke(&reach, &record).await;
    }
    saved
}

/// Save it, unless the app signed out or was locked since it began: the store
/// looks again as it commits.
async fn save(
    app: &Arc<AppState>,
    began: Began,
    what: What,
    record: &Record,
) -> Result<String, Refusal> {
    match what {
        What::New(draft) => adding::add_signed_in(app, began, *draft, record.clone()).await,
        What::Saved { key, version } => {
            // The one it replaces is forgotten and not ended at the service:
            // some end every sign-in of a program and its account at once.
            let (at, sign_in) = (key.clone(), record.clone());
            adding::off_runtime(app, move |app| {
                store::put_sign_in(app, began, (&at, version), &sign_in)
            })
            .await?;
            // What it lists for this account is what the page shows from now
            // on. A server that does not answer is no reason to undo it.
            let named = json!({"server": key});
            if manage::test(app, Some(&named)).await.is_err() {
                tracing::info!("A connector was signed in and could not be tested");
            }
            Ok(key)
        }
    }
}
