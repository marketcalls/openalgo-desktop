//! The plan's tokens in use: what a request sends, and every change to the
//! saved sign-in, one at a time.
//!
//! OpenAI accepts a refresh token once. So a renewal runs in a task the app
//! owns, never in the request that asked for it: a turn the trader stops
//! half way would otherwise drop the answer that carries the next refresh
//! token, and end the sign-in. However many requests need new access, one
//! renewal runs and all of them wait for it.
//!
//! One lock orders renewals, sign-ins, sign-outs and imports. A renewal the
//! database refused to save is kept in memory (`unsaved`), so the spent
//! token it replaced is not presented again; it goes when the app's keys
//! lock or change. A step that began under one login never writes into
//! another ([`Began`]).

use super::identity::{Expected, Identity, Keys};
use super::oauth::{self, Endpoints};
use super::record::{self, Record, Stored, Tokens};
use super::signin::unix;
use super::transfer::Upload;
use super::words::{self, Refused};
use crate::security::Secret;
use crate::state::AppState;
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::watch;

/// A token with less than this left is renewed before it is used.
const MARGIN_SECONDS: f64 = 60.0;
/// How long a request waits for the renewal it needs.
const RENEWAL_WAIT: Duration = Duration::from_secs(50);
/// A refresh token lasts 30 days (OpenAI's sign-in page).
const REFRESH_TOKEN_SECONDS: f64 = 30.0 * 86_400.0;

/// OpenAI's codes for a refresh token that will never work again.
const ENDED: &[&str] = &[
    "invalid_grant",
    "invalid_refresh_token",
    "token_expired",
    "refresh_token_expired",
    "refresh_token_invalidated",
    "refresh_token_reused",
];

type Renewed = Result<Secret, Refused>;

/// The app login a step began under. Its sign-out, lock, reset or fresh
/// start can all happen while OpenAI is answering.
#[derive(Clone, Copy)]
pub struct Began {
    epoch: u64,
    login: u64,
}

impl Began {
    pub fn now(app: &AppState) -> Began {
        Began {
            epoch: app.security.credentials_epoch(),
            login: app.security.account_generation(),
        }
    }

    /// No sign-out, lock or key change since.
    pub fn is_current(self, app: &AppState) -> bool {
        self.epoch == app.security.credentials_epoch()
    }

    /// Run `save` only while the login it began under is the app's, holding
    /// the lock every sign-out, lock and change of the login holds. `save`
    /// asks [`Self::is_current`] last, before it commits.
    pub fn save<T>(self, app: &AppState, save: impl FnOnce() -> T) -> Option<T> {
        app.security.while_generation(self.login, save)
    }
}

pub struct Custody {
    pub endpoints: Endpoints,
    /// Held across every change to the saved sign-in.
    one: tokio::sync::Mutex<()>,
    renewal: Mutex<Option<watch::Receiver<Option<Renewed>>>>,
    unsaved: Mutex<Option<(Began, Record)>>,
}

/// What a sign-out did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SignOut {
    pub removed: bool,
    pub revoked: bool,
    pub transferred: bool,
    pub message: &'static str,
}

impl SignOut {
    pub fn to_json(self) -> Value {
        json!({
            "removed": self.removed,
            "revoked": self.revoked,
            "transferred": self.transferred,
            "message": self.message,
        })
    }

    fn nothing(transferred: bool) -> SignOut {
        SignOut {
            removed: false,
            revoked: true,
            transferred,
            message: words::NOTHING_CONNECTED,
        }
    }
}

/// A sign-in whose code was exchanged and whose account was verified.
pub struct Approved {
    pub client_id: String,
    pub host_id: String,
    pub identity: Identity,
    pub tokens: Tokens,
    /// The registration and account the sign-in began with.
    pub began_with: Option<(String, String)>,
    pub began: Began,
}

impl Custody {
    pub fn new(endpoints: Endpoints) -> Custody {
        Custody {
            endpoints,
            one: tokio::sync::Mutex::new(()),
            renewal: Mutex::new(None),
            unsaved: Mutex::new(None),
        }
    }

    /// The saved sign-in, or the renewal the database would not take.
    pub fn stored(&self, app: &AppState) -> crate::error::Result<Stored> {
        let mut unsaved = self.unsaved.lock();
        if let Some((_, record)) = unsaved.as_ref().filter(|(b, _)| b.is_current(app)) {
            return Ok(Stored::Saved(Box::new(record.clone())));
        }
        *unsaved = None;
        drop(unsaved);
        record::load(&*app.sqlite.conn()?, &app.security)
    }

    async fn read(self: &Arc<Self>, app: &Arc<AppState>) -> Result<Stored, Refused> {
        let me = self.clone();
        app.blocking(move |c| me.stored(c)).await.map_err(|e| {
            tracing::error!("The ChatGPT sign-in could not be read: {}", e);
            words::READ_FAILED
        })
    }

    /// Save a sign-in; false when the database refused it, or the app has
    /// another login now.
    async fn write(self: &Arc<Self>, app: &Arc<AppState>, began: Began, record: Record) -> bool {
        let me = self.clone();
        let saved = app.blocking(move |c| {
            let saved = began.save(c, || record::save(c, &record)).unwrap_or(false);
            if saved {
                *me.unsaved.lock() = None;
            }
            Ok(saved)
        });
        saved.await.unwrap_or(false)
    }

    /// Save what must be used from now on even if it cannot be saved.
    async fn keep(self: &Arc<Self>, app: &Arc<AppState>, began: Began, record: Record) {
        if self.write(app, began, record.clone()).await {
            return;
        }
        let mut unsaved = self.unsaved.lock();
        if began.is_current(app) {
            tracing::error!("The renewed ChatGPT sign-in is kept in memory only");
            *unsaved = Some((began, record));
        }
    }

    /// The app signs out, locks or quits: nothing of the sign-in stays in
    /// memory.
    pub fn forget_memory(&self) {
        *self.unsaved.lock() = None;
    }

    /// The access token for one request, renewed first when it is about to
    /// expire. Never log it and never keep it.
    pub async fn access(self: &Arc<Self>, app: &Arc<AppState>) -> Renewed {
        let stored = self.read(app).await?;
        let (_, tokens) = stored.plan_tokens()?;
        if tokens.expires_at > unix(app) + MARGIN_SECONDS {
            return Ok(tokens.access.clone());
        }
        let mut renewal = self.join_renewal(app);
        let answer = async { renewal.wait_for(Option::is_some).await.ok()?.clone() };
        match tokio::time::timeout(RENEWAL_WAIT, answer).await {
            Err(_) => Err(words::RENEW_SLOW),
            // The task ended without an answer: the app is going away.
            Ok(None) => Err(words::RENEW_LATER),
            Ok(Some(renewed)) => renewed,
        }
    }

    /// The renewal running now, or a new one.
    fn join_renewal(self: &Arc<Self>, app: &Arc<AppState>) -> watch::Receiver<Option<Renewed>> {
        let mut slot = self.renewal.lock();
        // A closed channel is a renewal that ended without an answer.
        if let Some(running) = slot.as_ref().filter(|r| r.has_changed().is_ok()) {
            return running.clone();
        }
        let (tell, renewal) = watch::channel(None);
        *slot = Some(renewal.clone());
        let (me, ctx) = (self.clone(), app.clone());
        app.spawn(async move {
            let result = me.renew(&ctx).await;
            *me.renewal.lock() = None;
            let _ = tell.send(Some(result));
        });
        renewal
    }

    async fn renew(self: &Arc<Self>, app: &Arc<AppState>) -> Renewed {
        let _one = self.one.lock().await;
        let began = Began::now(app);
        let stored = self.read(app).await?;
        let (record, tokens) = stored.plan_tokens()?;
        let now = unix(app);
        if tokens.expires_at > now + MARGIN_SECONDS {
            return Ok(tokens.access.clone());
        }
        if tokens.earliest_refresh_at.is_some_and(|at| at > now) {
            return match tokens.expires_at > now {
                true => Ok(tokens.access.clone()),
                false => Err(words::RENEW_NOT_YET),
            };
        }
        // The keys first: were they unavailable once the refresh token was
        // spent, the answer could not be checked and the sign-in would end.
        let keys = oauth::signing_keys(&self.endpoints).await?;
        let reply = oauth::renew(&self.endpoints, &record.client_id, &tokens.refresh).await?;
        if reply.status != 200 {
            return Err(self.renewal_refused(app, began, record, &reply).await);
        }
        let renewed = Tokens::from_reply(&reply.body, Some(tokens), None, unix(app));
        let ours = renewed.filter(|_| self.same_account(app, &keys, record, &reply));
        let Some(renewed) = ours else {
            tracing::warn!("ChatGPT's renewed sign-in could not be verified; it was dropped");
            self.keep(app, began, signed_out(record)).await;
            return Err(words::RENEW_UNVERIFIED);
        };
        let (access, allowed) = (renewed.access.clone(), renewed.plan_allowed());
        let record = Record {
            tokens: Some(renewed),
            ..record.clone()
        };
        self.keep(app, began, record).await;
        tracing::info!("ChatGPT plan access renewed");
        allowed.then_some(access).ok_or(words::CONSENT)
    }

    async fn renewal_refused(
        self: &Arc<Self>,
        app: &Arc<AppState>,
        began: Began,
        record: &Record,
        reply: &oauth::Reply,
    ) -> Refused {
        tracing::warn!("ChatGPT refused to renew access (HTTP {})", reply.status);
        match reply.error_code() {
            Some(code) if ENDED.contains(&code) => {
                self.keep(app, began, signed_out(record)).await;
                words::SIGN_IN_AGAIN
            }
            Some("invalid_client") => words::REGISTRATION_REFUSED,
            _ => words::RENEW_LATER,
        }
    }

    /// A renewed ID token, when one came, names the same account.
    fn same_account(
        &self,
        app: &AppState,
        keys: &Keys,
        record: &Record,
        reply: &oauth::Reply,
    ) -> bool {
        let Some(token) = reply.body.get("id_token").and_then(Value::as_str) else {
            return true;
        };
        self.verify(app, keys, token, &record.client_id, None, true)
            .is_some_and(|who| who.subject == record.subject)
    }

    pub fn verify(
        &self,
        app: &AppState,
        keys: &Keys,
        token: &str,
        client_id: &str,
        nonce: Option<&str>,
        unexpired: bool,
    ) -> Option<Identity> {
        let want = Expected {
            issuer: &self.endpoints.issuer,
            client_id,
            nonce,
            now: unix(app),
            unexpired,
        };
        keys.verify(token, &want)
    }

    /// Keep a finished sign-in, unless it was cancelled, or the saved one
    /// changed or is another account's. True when the plan may be used.
    pub async fn commit(
        self: &Arc<Self>,
        app: &Arc<AppState>,
        new: Approved,
        cancelled: impl Fn() -> bool + Send,
    ) -> Result<bool, Refused> {
        let _one = self.one.lock().await;
        let saved = self.read(app).await?.record();
        if saved.as_ref().map(Record::owner) != new.began_with {
            return Err(words::CHANGED_DURING);
        }
        if saved.is_some_and(|r| r.subject != new.identity.subject) {
            return Err(words::DIFFERENT_ACCOUNT);
        }
        if cancelled() {
            return Err(words::NOT_APPROVED);
        }
        let allowed = new.tokens.plan_allowed();
        let record = Record {
            client_id: new.client_id,
            subject: new.identity.subject,
            email: new.identity.email,
            host_id: new.host_id,
            transferred: false,
            tokens: Some(new.tokens),
        };
        self.store_new(app, new.began, record).await?;
        Ok(allowed)
    }

    async fn store_new(
        self: &Arc<Self>,
        app: &Arc<AppState>,
        began: Began,
        record: Record,
    ) -> Result<(), Refused> {
        if !self.write(app, began, record).await {
            return Err(words::SAVE_FAILED);
        }
        let noted = app.blocking(|c| record::reconnected(&*c.sqlite.conn()?));
        if noted.await.is_err() {
            tracing::warn!("The notice about the earlier ChatGPT sign-in could not be cleared");
        }
        Ok(())
    }

    /// Sign the plan out: end the refresh token at OpenAI, then drop the
    /// tokens here whatever OpenAI said. `account` drops the registration
    /// and the account too, so the next sign-in may be anyone's.
    pub async fn sign_out(
        self: &Arc<Self>,
        app: &Arc<AppState>,
        account: bool,
    ) -> Result<SignOut, Refused> {
        let _one = self.one.lock().await;
        let began = Began::now(app);
        let record = match self.read(app).await? {
            Stored::Saved(record) => *record,
            Stored::Nothing => return Ok(SignOut::nothing(false)),
            Stored::Unreadable => {
                self.remove(app).await?;
                return Ok(SignOut {
                    removed: true,
                    revoked: false,
                    transferred: false,
                    message: words::NOT_REVOKED,
                });
            }
        };
        let transferred = record.transferred;
        if record.tokens.is_none() && !account {
            return Ok(SignOut::nothing(transferred));
        }
        let (revoked, message) = self.end_at_openai(&record).await;
        if account {
            self.remove(app).await?;
        } else if !self.write(app, began, signed_out(&record)).await {
            return Err(words::SAVE_FAILED);
        }
        tracing::info!("ChatGPT disconnected; revoked at OpenAI: {}", revoked);
        Ok(SignOut {
            removed: true,
            revoked,
            transferred,
            message,
        })
    }

    /// Whether OpenAI has nothing left to honour, and what to tell.
    async fn end_at_openai(&self, record: &Record) -> (bool, &'static str) {
        match &record.tokens {
            None => (true, words::ACCOUNT_REMOVED),
            Some(_) if record.transferred => (false, words::TRANSFERRED),
            Some(t) if t.refresh.is_empty() => (true, words::REVOKED),
            Some(t) => match oauth::revoke(&self.endpoints, &record.client_id, &t.refresh).await {
                true => (true, words::REVOKED),
                false => (false, words::NOT_REVOKED),
            },
        }
    }

    async fn remove(self: &Arc<Self>, app: &Arc<AppState>) -> Result<(), Refused> {
        let me = self.clone();
        let gone = app.blocking(move |c| {
            let gone = record::delete(c);
            if gone {
                *me.unsaved.lock() = None;
            }
            Ok(gone)
        });
        match gone.await.unwrap_or(false) {
            true => Ok(()),
            false => Err(words::SAVE_FAILED),
        }
    }

    /// Verify a sign-in made on another computer and keep it. Nothing in it
    /// is believed but what OpenAI signed: the account is the ID token's,
    /// and one whose ID token has expired is renewed first, which proves
    /// that its refresh token still lives.
    pub async fn import(
        self: &Arc<Self>,
        app: &Arc<AppState>,
        upload: Upload,
    ) -> Result<(), Refused> {
        let _one = self.one.lock().await;
        let began = Began::now(app);
        let keys = oauth::signing_keys(&self.endpoints).await?;
        let id = upload.tokens.id.expose();
        let who = self
            .verify(app, &keys, id, &upload.client_id, None, false)
            .filter(|who| upload.subject.as_ref().is_none_or(|s| *s == who.subject))
            .ok_or(words::UNVERIFIED)?;
        let now = unix(app);
        if who.issued_at < now - REFRESH_TOKEN_SECONDS {
            return Err(words::IMPORT_ENDED);
        }
        let saved = self.read(app).await?.record();
        if saved.is_some_and(|r| r.subject != who.subject) {
            return Err(words::DIFFERENT_ACCOUNT);
        }
        let host_id = app
            .blocking(|c| record::host_id(&*c.sqlite.conn()?))
            .await
            .map_err(|_| words::SAVE_FAILED)?;
        let expired = who.expires_at <= now;
        let mut record = Record {
            client_id: upload.client_id,
            subject: who.subject,
            email: who.email,
            host_id,
            transferred: true,
            tokens: Some(upload.tokens),
        };
        if expired {
            record.tokens = Some(self.renew_import(app, &keys, &record).await?);
        }
        self.store_new(app, began, record).await?;
        tracing::info!("A ChatGPT sign-in from another computer was verified and kept");
        Ok(())
    }

    async fn renew_import(
        &self,
        app: &AppState,
        keys: &Keys,
        record: &Record,
    ) -> Result<Tokens, Refused> {
        let old = record.tokens.as_ref().ok_or(words::IMPORT_INVALID)?;
        let reply = oauth::renew(&self.endpoints, &record.client_id, &old.refresh).await?;
        if reply.status != 200 {
            return Err(match reply.error_code() {
                Some(code) if code == "invalid_client" || ENDED.contains(&code) => {
                    words::IMPORT_ENDED
                }
                _ => words::IMPORT_CHECK_LATER,
            });
        }
        let renewed = Tokens::from_reply(&reply.body, Some(old), None, unix(app))
            .filter(|_| self.same_account(app, keys, record, &reply))
            .ok_or(words::UNVERIFIED)?;
        match renewed.plan_allowed() {
            true => Ok(renewed),
            false => Err(words::IMPORT_NO_PLAN),
        }
    }
}

/// The same registration and account, without tokens.
fn signed_out(record: &Record) -> Record {
    Record {
        tokens: None,
        ..record.clone()
    }
}
