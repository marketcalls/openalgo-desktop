//! The access a connector's requests send (the web's `access_token`,
//! `token_refused` and `sign_out`): read for each operation, renewed shortly
//! before it ends and once when the connector's server turns it away.
//!
//! One renewal runs for a sign-in at a time, in a task the app owns, and
//! everybody who needs it waits for that one: an answer the trader stops half
//! way would otherwise drop the next refresh token with it. It is shared under
//! the connector's key and version, which a new sign-in and a new address both
//! move, and what it gives is used only while the connector is still at that
//! version: the access of one service never goes to another. The refresh token
//! is marked as spent in the saved row before it leaves. The mark goes only
//! when the service provably did not use it: the request never left, the
//! service was busy or failing, or it answered with new access. Without that
//! proof the sign-in has ended, and the trader reconnects.

use super::client::{self, OwnClient};
use super::discovery::{self, resource_for};
use super::flow::{reach_for, same_service};
use super::reach::{Answer, Failed, Reach};
use super::record::{digest, Record, Stored, Why};
use super::words;
use crate::agent::chatgpt::signin::unix;
use crate::agent::mcp::adding::off_runtime;
use crate::agent::mcp::errors::{self, McpError};
use crate::agent::mcp::registry::McpServerSpec;
use crate::agent::mcp::store::{self, SignedIn, Version};
use crate::agent::reply::Refusal;
use crate::security::Secret;
use crate::state::AppState;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::watch;

/// Access that ends sooner than this is renewed before it is used.
const MARGIN: f64 = 120.0;
/// Access turned away this soon after a renewal is not renewed again.
const JUST_RENEWED: f64 = 60.0;
const RENEWAL_WAIT: Duration = Duration::from_secs(30);
/// How often an operation reads a sign-in that changed under it.
const READS: usize = 3;

/// How a renewal ended without access.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lost {
    /// The sign-in is over.
    Ended,
    /// Not now: the service, or the database, did not answer.
    Later,
    /// The sign-in is not the one it began with any more.
    Changed,
}

type Renewed = Result<Secret, Lost>;
type Renewal = watch::Receiver<Option<Renewed>>;

/// A connector's key, and the version of it a sign-in belongs to.
type Held = (String, Version);

/// The renewals running now: one a sign-in, gone when it ends.
#[derive(Default)]
pub struct Renewals(Mutex<HashMap<Held, Renewal>>);

#[cfg(test)]
impl Renewals {
    pub fn is_idle(&self) -> bool {
        self.0.lock().is_empty()
    }
}

async fn read(app: &Arc<AppState>, spec: &Arc<McpServerSpec>) -> Result<Record, McpError> {
    let wanted = spec.clone();
    let stored = app
        .off_runtime(move |app| store::sign_in(app, &wanted))
        .await
        .unwrap_or(SignedIn::Is(Stored::Unreadable));
    match stored {
        SignedIn::Changed => Err(errors::changed(spec)),
        SignedIn::Is(Stored::Unreadable) => Err(errors::key_unreadable(spec)),
        SignedIn::Is(Stored::Nothing) => Err(errors::sign_in(spec, false)),
        SignedIn::Is(Stored::Saved(record)) => Ok(*record),
    }
}

/// The access one operation sends now. Never log it and never keep it.
pub async fn access(app: &Arc<AppState>, spec: &Arc<McpServerSpec>) -> Result<Secret, McpError> {
    for _ in 0..READS {
        let record = read(app, spec).await?;
        let Some(tokens) = &record.tokens else {
            return Err(errors::sign_in(spec, record.ended.is_some()));
        };
        if tokens.expires_at.is_none_or(|at| at > unix(app) + MARGIN) {
            return Ok(tokens.access.clone());
        }
        let renewed = renewed(app, spec, record, false).await;
        if let Some(done) = told(app, spec, renewed).await {
            return done;
        }
    }
    Err(errors::not_renewed(spec))
}

/// The connector's server turned `sent` away: the access to try once more
/// with. Access a renewal like this gave a moment ago is not renewed again:
/// that sign-in is over.
pub async fn turned_away(
    app: &Arc<AppState>,
    spec: &Arc<McpServerSpec>,
    sent: &Secret,
) -> Result<Secret, McpError> {
    for _ in 0..READS {
        let record = read(app, spec).await?;
        let Some(tokens) = &record.tokens else {
            return Err(errors::sign_in(spec, record.ended.is_some()));
        };
        if tokens.access.expose() != sent.expose() {
            return Ok(tokens.access.clone());
        }
        let renewed = match record.forced_at {
            Some(at) if unix(app) - at < JUST_RENEWED => {
                let over = end(app, &spec.key, &record, Why::TurnedAway).await;
                if let (Lost::Ended, Ok(reach)) = (over, reach_for(app, &record.url)) {
                    client::revoke(&reach, &record).await;
                }
                Err(over)
            }
            _ => renewed(app, spec, record, true).await,
        };
        if let Some(done) = told(app, spec, renewed).await {
            return done;
        }
    }
    Err(errors::not_renewed(spec))
}

/// A renewal as the operation that waited for it is told; nothing when the
/// sign-in has to be read again. Access it gave, or that is good for a little
/// longer, is used only when the connector is still the one that asked: a
/// renewal takes seconds, and it also answers what it could not save.
async fn told(
    app: &Arc<AppState>,
    spec: &Arc<McpServerSpec>,
    renewed: Renewed,
) -> Option<Result<Secret, McpError>> {
    match renewed {
        Ok(access) => Some(read(app, spec).await.map(|_| access)),
        Err(Lost::Ended) => Some(Err(errors::sign_in(spec, true))),
        Err(Lost::Later) => Some(Err(errors::not_renewed(spec))),
        Err(Lost::Changed) => None,
    }
}

/// What the renewal running now for this connector gives, or a new one of
/// `record`.
async fn renewed(
    app: &Arc<AppState>,
    spec: &McpServerSpec,
    record: Record,
    forced: bool,
) -> Renewed {
    let mut renewal = join(app, (spec.key.clone(), spec.version), record, forced);
    let answer = async {
        let answer = renewal.wait_for(Option::is_some).await.ok()?;
        answer.clone()
    };
    // The task may end without an answer only when the app goes away.
    match tokio::time::timeout(RENEWAL_WAIT, answer).await {
        Ok(Some(renewed)) => renewed,
        _ => Err(Lost::Later),
    }
}

fn join(app: &Arc<AppState>, held: Held, record: Record, forced: bool) -> Renewal {
    let mut running = app.agent.mcp().renewals().0.lock();
    // A closed channel is a renewal that ended without an answer.
    if let Some(one) = running.get(&held).filter(|one| one.has_changed().is_ok()) {
        return one.clone();
    }
    let (tell, renewal) = watch::channel(None);
    running.insert(held.clone(), renewal.clone());
    drop(running);
    let owned = app.clone();
    app.spawn(async move {
        let result = renew(&owned, &held.0, record, forced).await;
        owned.agent.mcp().renewals().0.lock().remove(&held);
        let _ = tell.send(Some(result));
    });
    renewal
}

/// Save `now` over `was` and answer it as it is saved; `Changed` when another
/// one is there by now.
async fn replace(
    app: &Arc<AppState>,
    key: &str,
    was: &Record,
    now: Record,
) -> Result<Record, Lost> {
    let (key, was) = (key.to_string(), was.clone());
    off_runtime(app, move |app| {
        store::replace_sign_in(app, &key, &was, &now)
    })
    .await
    .map_err(|_| Lost::Later)?
    .ok_or(Lost::Changed)
}

/// The sign-in stopped working: its client stays, its tokens go.
async fn end(app: &Arc<AppState>, key: &str, record: &Record, why: Why) -> Lost {
    tracing::info!("The sign-in of connector {} ended: {}", key, why.as_str());
    let ended = record.ended(unix(app), why);
    match replace(app, key, record, ended).await {
        Ok(_) => Lost::Ended,
        Err(lost) => lost,
    }
}

/// One renewal of `record`.
async fn renew(app: &Arc<AppState>, key: &str, record: Record, forced: bool) -> Renewed {
    let Some(tokens) = &record.tokens else {
        return Err(Lost::Changed);
    };
    let reach = reach_for(app, &record.url).map_err(|_| Lost::Later)?;
    // What it has is good for a little longer, unless it was turned away.
    let valid = !forced && tokens.expires_at.is_none_or(|at| at > unix(app));
    let task = Task {
        app,
        key,
        reach,
        kept: valid.then(|| tokens.access.clone()),
        forced,
    };
    if record.own_access {
        return task.own_access(record).await;
    }
    let Some(refresh) = tokens.refresh.clone() else {
        return task.over(&record, Why::NotRenewable).await;
    };
    let mark = digest(&refresh);
    if record.spent.as_ref() == Some(&mark) {
        return task.over(&record, Why::NotRenewable).await;
    }
    let marked = Record {
        spent: Some(mark),
        ..record.clone()
    };
    let record = replace(app, key, &record, marked).await?;
    let mut fields = vec![
        ("grant_type", "refresh_token"),
        ("refresh_token", refresh.expose()),
    ];
    fields.extend(resource_for(&record.issuer, &record.url));
    let answer = client::ask(&task.reach, &record.token, &record.client, &fields).await;
    task.settle(record, answer).await
}

/// One renewal as it goes on.
struct Task<'a> {
    app: &'a Arc<AppState>,
    key: &'a str,
    reach: Reach,
    kept: Option<Secret>,
    forced: bool,
}

impl Task<'_> {
    async fn own_access(self, record: Record) -> Renewed {
        let scope = record.tokens.as_ref().and_then(|t| t.scope.clone());
        let at = (record.issuer.as_str(), &record.token);
        let answer = client::own_access(&self.reach, at, &record.client, scope.as_deref()).await;
        self.settle(record, answer).await
    }

    fn later(self) -> Renewed {
        self.kept.ok_or(Lost::Later)
    }

    /// It cannot be renewed: what it has is used up first.
    async fn over(self, record: &Record, why: Why) -> Renewed {
        match self.kept {
            Some(access) => Ok(access),
            None => Err(end(self.app, self.key, record, why).await),
        }
    }

    /// The refresh token was not used: it may be sent another time.
    async fn unspent(self, record: Record) -> Renewed {
        if record.spent.is_some() {
            let unmarked = Record {
                spent: None,
                ..record.clone()
            };
            replace(self.app, self.key, &record, unmarked).await?;
        }
        self.later()
    }

    async fn settle(self, record: Record, answer: Result<Answer, Failed>) -> Renewed {
        let answer = match answer {
            Ok(answer) => answer,
            Err(Failed::NotSent) => return self.unspent(record).await,
            Err(Failed::NoAnswer) => return self.later(),
        };
        if answer.status == 429 || answer.status >= 500 {
            return self.unspent(record).await;
        }
        let now = unix(self.app);
        let fresh = client::tokens(&answer, record.tokens.as_ref(), None, now);
        let Some(fresh) = fresh.filter(|_| answer.ok()) else {
            let why = match answer.ok() {
                true => Why::NotRenewable,
                false => Why::Refused,
            };
            return Err(end(self.app, self.key, &record, why).await);
        };
        let access = fresh.access.clone();
        let renewed = Record {
            tokens: Some(fresh),
            spent: None,
            forced_at: self.forced.then_some(now),
            ..record.clone()
        };
        match replace(self.app, self.key, &record, renewed.clone()).await {
            Ok(_) => {
                tracing::info!("The sign-in of connector {} was renewed", self.key);
                Ok(access)
            }
            Err(Lost::Changed) => {
                // Signed out meanwhile: what came after it is ended too.
                client::revoke(&self.reach, &renewed).await;
                Err(Lost::Changed)
            }
            // Good for this time. The next one finds the token spent.
            Err(_) => {
                tracing::error!(
                    "A renewed sign-in of connector {} could not be saved",
                    self.key
                );
                Ok(access)
            }
        }
    }
}

/// Access of OpenAlgo's own for the connector at `url`, with the trader's
/// client ID and secret: nothing is saved. `saved` is the record the client
/// comes from, when they did not enter it now.
pub async fn connect(
    app: &AppState,
    (url, title): (&str, &str),
    own: OwnClient,
    saved: Option<&Record>,
) -> Result<Record, Refusal> {
    if own.secret.is_none() {
        return Err(Refusal::bad_request(words::NEEDS_SECRET));
    }
    let reach = reach_for(app, url)?;
    let service = discovery::discover(&reach)
        .await?
        .ok_or_else(|| words::conflict(words::NO_OWN_ACCESS))?;
    let own = match saved {
        Some(saved) => same_service(saved, &service)?,
        None => own,
    };
    let client = own.at(&service);
    let scope = Some(service.scopes.join(" ")).filter(|scope| !scope.is_empty());
    let at = (service.issuer.as_str(), &service.token);
    let answer = client::own_access(&reach, at, &client, scope.as_deref())
        .await
        .map_err(|_| Refusal::new(502, words::UNREACHABLE, None))?;
    let tokens = client::tokens(&answer, None, scope.as_deref(), unix(app))
        .filter(|_| answer.ok())
        .ok_or_else(|| client::refusal(title, "this client ID and secret", &answer))?;
    let mut record = Record::new(url, &service, client, Some(tokens));
    record.own_access = true;
    Ok(record)
}

/// Sign a connector out: its tokens go here, and then at the service where it
/// offers that. The trader's own client stays for the next sign-in.
pub async fn sign_out(app: &Arc<AppState>, spec: &Arc<McpServerSpec>) -> Result<(), Refusal> {
    app.agent.mcp().sign_ins().forget(&spec.key);
    let (key, version): (String, Version) = (spec.key.clone(), spec.version);
    let wanted = spec.clone();
    let held = off_runtime(app, move |app| {
        let kept = match store::sign_in(app, &wanted) {
            SignedIn::Is(Stored::Saved(record)) => record.without_tokens(),
            _ => None,
        };
        store::take_sign_in(app, (&key, version), kept.as_ref())
    })
    .await?;
    if let Some(held) = held {
        client::revoke(&reach_for(app, &held.url)?, &held).await;
    }
    Ok(())
}
