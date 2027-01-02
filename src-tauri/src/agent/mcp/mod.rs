//! Connectors: outside servers the Agent reads data from over the Model
//! Context Protocol (the web's `services/agent/mcp`). The Agent is the
//! client here; the desktop's own MCP server for outside assistants is
//! `crate::mcp`.
//!
//! Which there are:
//! - [`modules`]: the reviewed ones that ship with the app (NSE India's two).
//! - [`store`]: the trader's own, and what is saved about every one.
//! - [`registry`]: both joined, and what each tool may be used for.
//! - [`permissions`]: what the trader lets a tool do without asking.
//! - [`tool_names`]: the names no connector may offer.
//! - [`apps`]: which tools a connector keeps for its own page in the chat.
//!
//! Reaching one:
//! - [`address`]: where a connector may point.
//! - [`headers`]: the headers it sends, and their values in memory.
//! - [`client`]: its session, retry, deadline, circuit breaker and tool-list
//!   cache, over [`transport`] and [`wire`]; [`errors`] has the failures and
//!   their trader sentences.
//! - [`oauth`]: signing in to one at its service.
//! - [`taint`]: the arguments sent, built from the trader's own words.
//! - `agent::views::connector`: a view's read of one.
//!
//! What is shown:
//! - [`catalogue`]: what the Agent is told of a tool; [`saved_tools`]: the
//!   same words saved for the page, where the trader allows them.
//! - [`manage`] and [`adding`]: the settings page's operations, answered by
//!   `server::routes::agent::external`.
//! - [`imported`]: one that came in a file, saved off.
//! - [`server_info`]: what a server says about itself, cleaned.
//! - [`prompt`]: the EXTERNAL DATA prompt section.
//!
//! The model reaches connectors through two tools (`agent::tools::mcp`).
//! [`ExternalData`], owned by the Agent, holds one client per connector,
//! the cache of long answers being paged, what the views of the chats were
//! answered ([`view_reads`]), and the connectors as last read,
//! which every write to them clears: a turn is built on the runtime, where
//! it may not wait for the database.

pub mod adding;
pub mod address;
pub mod apps;
pub mod catalogue;
pub mod client;
pub mod errors;
pub mod headers;
pub mod imported;
pub mod listing;
pub mod manage;
pub mod modules;
pub mod oauth;
pub mod permissions;
pub mod prompt;
pub mod registry;
pub mod saved_tools;
pub mod server_info;
pub mod store;
pub mod taint;
pub mod tool_names;
pub mod transport;
pub mod view_reads;
pub mod wire;

#[cfg(test)]
pub(crate) mod testing;
#[cfg(test)]
mod tests;

use crate::agent::contract::tool::{BotScope, Surface};
use crate::agent::providers::egress::{Lookup, SystemLookup};
use crate::cache::TtlCache;
use crate::state::AppState;
use client::McpClient;
use errors::{Kind, McpError};
use headers::Credentials;
use oauth::flow::Flows;
use oauth::tokens::{self, Renewals};
use parking_lot::{Mutex, RwLock};
use registry::{Connector, McpServerSpec};
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};
use store::Keys;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use transport::{Clock, HttpTransport, SystemClock, Transport};
use view_reads::ViewReads;

/// How long a full answer is kept for paging (the web's
/// `RESULT_CACHE_TTL_S`), and the most characters kept at once
/// (`RESULT_CACHE_CHARS`): bounded by size, since one answer may run to two
/// million characters.
pub const RESULT_CACHE_TTL: Duration = Duration::from_secs(300);
pub const RESULT_CACHE_CHARS: usize = 1_000_000;

/// How long the connectors as last read are kept, with no write to them.
const SAVED_TTL: Duration = Duration::from_secs(600);

/// Makes the transport for a connector (the real HTTP client; a test's
/// fake).
pub type Dialer = Arc<dyn Fn(&McpServerSpec) -> Option<Arc<dyn Transport>> + Send + Sync>;

/// Full answers kept for paging: oldest out first, and by expiry.
#[derive(Default)]
struct Answers {
    entries: HashMap<String, (Arc<String>, Duration)>,
    order: VecDeque<String>,
    chars: usize,
}

impl Answers {
    fn get(&mut self, key: &str, now: Duration) -> Option<Arc<String>> {
        self.expire(now);
        self.entries.get(key).map(|(text, _)| text.clone())
    }

    fn put(&mut self, key: String, text: Arc<String>, now: Duration) {
        let size = text.chars().count();
        // An answer larger than the whole cache is not kept; a later page
        // of it calls the server again.
        if size > RESULT_CACHE_CHARS {
            return;
        }
        self.expire(now);
        self.remove(&key);
        while self.chars + size > RESULT_CACHE_CHARS {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            if let Some((t, _)) = self.entries.remove(&oldest) {
                self.chars -= t.chars().count();
            }
        }
        self.chars += size;
        self.order.push_back(key.clone());
        self.entries.insert(key, (text, now + RESULT_CACHE_TTL));
    }

    fn remove(&mut self, key: &str) {
        if let Some((t, _)) = self.entries.remove(key) {
            self.chars -= t.chars().count();
            self.order.retain(|k| k != key);
        }
    }

    fn expire(&mut self, now: Duration) {
        while let Some(front) = self.order.front() {
            match self.entries.get(front) {
                Some((_, until)) if *until > now => break,
                _ => {
                    let key = self.order.pop_front().unwrap_or_default();
                    if let Some((t, _)) = self.entries.remove(&key) {
                        self.chars -= t.chars().count();
                    }
                }
            }
        }
    }
}

/// The queries over kept answers that run at the same time.
const AT_ONCE: usize = 2;

/// The connectors' clients and the answers being paged.
pub struct ExternalData {
    /// The connectors as last read: one entry, `None` never kept.
    saved: TtlCache<(), Option<Arc<Vec<Connector>>>>,
    clients: Mutex<HashMap<String, Arc<McpClient>>>,
    answers: Mutex<Answers>,
    /// What the views of the chats were answered.
    views: ViewReads,
    /// The queries over kept answers that run ([`AT_ONCE`]).
    queries: Arc<Semaphore>,
    /// The sign-ins in the browser that wait, and the renewals that run.
    sign_ins: Flows,
    renewals: Renewals,
    dialer: RwLock<Dialer>,
    clock: RwLock<Arc<dyn Clock>>,
    /// Looks up the servers a sign-in names.
    lookup: RwLock<Arc<dyn Lookup>>,
    /// Stand-in connectors in place of the saved ones.
    #[cfg(test)]
    fixed: RwLock<Option<Vec<Connector>>>,
}

fn http(spec: &McpServerSpec) -> Option<Arc<dyn Transport>> {
    match HttpTransport::new(spec.connect_timeout) {
        Ok(t) => Some(Arc::new(t)),
        Err(e) => {
            tracing::error!("Connector {} cannot be reached: {}", spec.key, e);
            None
        }
    }
}

impl Default for ExternalData {
    fn default() -> Self {
        ExternalData {
            saved: TtlCache::new(1, SAVED_TTL),
            clients: Mutex::new(HashMap::new()),
            answers: Mutex::new(Answers::default()),
            views: view_reads::view_reads(),
            queries: Arc::new(Semaphore::new(AT_ONCE)),
            sign_ins: Flows::default(),
            renewals: Renewals::default(),
            dialer: RwLock::new(Arc::new(http) as Dialer),
            clock: RwLock::new(Arc::new(SystemClock::default()) as Arc<dyn Clock>),
            lookup: RwLock::new(Arc::new(SystemLookup)),
            #[cfg(test)]
            fixed: RwLock::new(None),
        }
    }
}

impl ExternalData {
    /// Serve through another transport and clock, and `connectors` in place
    /// of the saved ones when given (a test's).
    #[cfg(test)]
    pub fn install(
        &self,
        connectors: Option<Vec<Connector>>,
        dialer: Dialer,
        clock: Arc<dyn Clock>,
    ) {
        *self.fixed.write() = connectors;
        *self.dialer.write() = dialer;
        *self.clock.write() = clock;
        self.clients.lock().clear();
        *self.answers.lock() = Answers::default();
    }

    /// Every connector as it is saved now: the modules' first, then the
    /// trader's. Reads the database unless nothing was saved since it was
    /// last read; when it cannot be read, every connector is off.
    pub fn connectors(&self, app: &AppState) -> Vec<Connector> {
        #[cfg(test)]
        if let Some(fixed) = self.fixed.read().clone() {
            return fixed;
        }
        let read = || store::read(app).map(|rows| Arc::new(registry::join(Some(rows))));
        self.saved
            .get_or_load((), Instant::now(), read, Option::is_some)
            .map_or_else(|| registry::join(None), |saved| saved.to_vec())
    }

    /// The saved connectors changed, or the keys were locked: read them
    /// again, and keep nothing a view was answered. Called after the write is
    /// committed.
    pub fn reload(&self) {
        self.saved.clear();
        self.views.clear();
    }

    /// What the views of the chats were answered.
    pub fn view_reads(&self) -> &ViewReads {
        &self.views
    }

    /// The connector saved under exactly `key`.
    pub fn connector(&self, app: &AppState, key: &str) -> Option<Connector> {
        self.connectors(app).into_iter().find(|c| c.spec.key == key)
    }

    /// The connectors switched on and offered on one surface.
    pub fn for_surface(&self, app: &AppState, surface: Surface) -> Vec<Arc<McpServerSpec>> {
        self.connectors(app)
            .into_iter()
            .filter(|c| c.enabled && c.spec.surfaces.contains(surface))
            .map(|c| c.spec)
            .collect()
    }

    /// The connectors a run on `surface` may reach: those of
    /// [`ExternalData::for_surface`] its bot is given.
    pub fn offered(
        &self,
        app: &AppState,
        surface: Surface,
        scope: &BotScope,
    ) -> Vec<Arc<McpServerSpec>> {
        let mut servers = self.for_surface(app, surface);
        servers.retain(|s| scope.may_reach(&s.key));
        servers
    }

    /// The sign-ins in the browser that wait for the trader.
    pub fn sign_ins(&self) -> &Flows {
        &self.sign_ins
    }

    pub fn lookup(&self) -> Arc<dyn Lookup> {
        self.lookup.read().clone()
    }

    /// Look names up another way (a test's).
    #[cfg(test)]
    pub fn look_up_with(&self, lookup: Arc<dyn Lookup>) {
        *self.lookup.write() = lookup;
    }

    pub fn renewals(&self) -> &Renewals {
        &self.renewals
    }

    /// Ask a connector's server something it may be asked twice. When it
    /// turns the access of the connector's sign-in away, it is asked once
    /// more with renewed access. A request the trader approved goes out
    /// through [`ExternalData::open`] alone: it is sent one time.
    pub async fn ask<T, F>(
        &self,
        app: &Arc<AppState>,
        spec: &Arc<McpServerSpec>,
        ask: impl Fn(Arc<McpClient>, Arc<Credentials>) -> F,
    ) -> Result<T, McpError>
    where
        F: std::future::Future<Output = Result<T, McpError>>,
    {
        let (client, sent) = self.open(app, spec).await?;
        let sent = Arc::new(sent);
        let answered = ask(client, sent.clone()).await;
        let turned_away =
            matches!(&answered, Err(e) if matches!(e.kind, Kind::Refused { status: 401, .. }));
        let Some(access) = sent.access().filter(|_| turned_away) else {
            return answered;
        };
        tokens::turned_away(app, spec, access).await?;
        let (client, sent) = self.open(app, spec).await?;
        ask(client, Arc::new(sent)).await
    }

    /// The client and header values for one operation of a turn. Refused
    /// when the connector saved now is not the one the turn began with, or
    /// is off, so a turn never sends anything to a connector the trader has
    /// changed since.
    pub async fn open(
        &self,
        app: &Arc<AppState>,
        spec: &Arc<McpServerSpec>,
    ) -> Result<(Arc<McpClient>, Credentials), McpError> {
        let wanted = spec.clone();
        let credentials = app
            .off_runtime(move |app| {
                app.agent
                    .mcp()
                    .connector(app, &wanted.key)
                    .filter(|now| now.enabled && now.spec == wanted)
                    .ok_or_else(|| errors::changed(&wanted))
                    .and_then(|_| credentials_for(app, &wanted))
            })
            .await
            .unwrap_or_else(|_| Err(errors::key_unreadable(spec)))?;
        let credentials = match spec.signs_in {
            true => credentials.with_access(tokens::access(app, spec).await?),
            false => credentials,
        };
        let client = self
            .client(spec)
            .ok_or_else(|| errors::unreachable(spec, "no transport"))?;
        Ok((client, credentials))
    }

    /// The shared client of a connector, built on first use and again once
    /// its settings changed. Bounded by the connectors: only a saved one is
    /// asked for, and a deleted one is [forgotten](Self::forget).
    pub fn client(&self, spec: &Arc<McpServerSpec>) -> Option<Arc<McpClient>> {
        let mut clients = self.clients.lock();
        if let Some(client) = clients.get(&spec.key).filter(|c| c.spec == *spec) {
            return Some(client.clone());
        }
        let client = Arc::new(self.trial(spec)?);
        clients.insert(spec.key.clone(), client.clone());
        Some(client)
    }

    /// A client of its own, for a connector that is not saved.
    pub fn trial(&self, spec: &Arc<McpServerSpec>) -> Option<McpClient> {
        let dial = self.dialer.read().clone();
        let transport = dial.as_ref()(spec)?;
        Some(McpClient::new(
            spec.clone(),
            transport,
            self.clock.read().clone(),
        ))
    }

    /// The client of a connector as it is saved now, if anything has been
    /// sent to it.
    pub fn used_client(&self, spec: &Arc<McpServerSpec>) -> Option<Arc<McpClient>> {
        let clients = self.clients.lock();
        clients.get(&spec.key).filter(|c| c.spec == *spec).cloned()
    }

    /// Drop a deleted connector's client, and a sign-in to it that waits.
    pub fn forget(&self, key: &str) {
        self.clients.lock().remove(key);
        self.sign_ins.forget(key);
    }

    /// A full answer kept for paging.
    pub fn answer(&self, key: &str) -> Option<Arc<String>> {
        let now = self.clock.read().now();
        self.answers.lock().get(key, now)
    }

    /// A place among the queries over kept answers, free again once dropped.
    pub async fn querying(&self) -> Option<OwnedSemaphorePermit> {
        // The places are never closed, so this only waits.
        self.queries.clone().acquire_owned().await.ok()
    }

    /// Keep a full answer for paging.
    pub fn keep_answer(&self, key: String, text: Arc<String>) {
        let now = self.clock.read().now();
        self.answers.lock().put(key, text, now);
    }
}

/// The header values a connector sends as it is saved now. Reads the
/// database.
///
/// The access of a sign-in is not among them: it may have to be renewed
/// first ([`ExternalData::open`]).
pub fn credentials_for(app: &AppState, spec: &McpServerSpec) -> Result<Credentials, McpError> {
    if spec.header_names.is_empty() {
        return Ok(Credentials::default());
    }
    match store::credentials(app, spec) {
        Keys::Ready(credentials) => Ok(credentials),
        Keys::Changed => Err(errors::changed(spec)),
        Keys::Unreadable => Err(errors::key_unreadable(spec)),
    }
}
