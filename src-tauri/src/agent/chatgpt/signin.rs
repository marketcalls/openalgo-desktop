//! The one sign-in this app runs at a time (the web's `start_login`,
//! `cancel_login`, `login_status` and its sign-in thread).
//!
//! A start opens the callback listener and returns OpenAI's page at once; a
//! task the app owns waits for the browser, up to fifteen minutes, then
//! exchanges the code. A second start while one is pending returns the one
//! in flight; `force` replaces it. A start still opening its listener holds a
//! claim, so a double click opens one. A replaced sign-in can never
//! overwrite the newer one's snapshot: every write names its flight.
//!
//! The listener closes with the first valid callback, when the trader
//! cancels or signs the plan out, and when the app signs out, locks, resets
//! or quits ([`SignIn::stop`]).

use super::callback::{Callback, Listener};
use super::custody::{Approved, Began, Custody, SignOut};
use super::models::PlanModelLists;
use super::oauth::{self, Endpoints};
use super::record::{self, issued_client_id, Returning, Tokens};
use super::transfer::{ImportCode, Upload};
use super::words::{self, Refused};
use crate::security::Secret;
use crate::state::AppState;
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::sync::{Arc, Weak};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

/// How long OpenAI's page may take the trader.
pub const LIFETIME: Duration = Duration::from_secs(15 * 60);
/// How long a cancel waits for the sign-in to stop.
const CANCEL_WAIT: Duration = Duration::from_secs(5);
/// The longest authorization code read.
const MAX_CODE: usize = 4096;

/// Where a sign-in is. `Pending` is the only state that is not final.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginState {
    Idle,
    Pending,
    Authorised,
    Expired,
    Failed,
    Cancelled,
}

impl LoginState {
    fn as_str(self) -> &'static str {
        match self {
            LoginState::Idle => "idle",
            LoginState::Pending => "pending",
            LoginState::Authorised => "authorised",
            LoginState::Expired => "expired",
            LoginState::Failed => "failed",
            LoginState::Cancelled => "cancelled",
        }
    }
}

/// A snapshot of the sign-in, without the page it opened (that address
/// carries the state and the nonce).
#[derive(Debug, Clone, PartialEq)]
pub struct LoginStatus {
    pub state: LoginState,
    /// Names this sign-in; empty when there is none.
    pub flow_id: String,
    /// Unix seconds.
    pub started_at: Option<f64>,
    pub expires_at: Option<f64>,
    pub message: &'static str,
}

impl LoginStatus {
    fn idle() -> LoginStatus {
        LoginStatus {
            state: LoginState::Idle,
            flow_id: String::new(),
            started_at: None,
            expires_at: None,
            message: "",
        }
    }

    pub fn to_json(&self) -> Value {
        json!({
            "state": self.state.as_str(),
            "flow_id": self.flow_id,
            "started_at": self.started_at,
            "expires_at": self.expires_at,
            "message": self.message,
        })
    }
}

/// A started sign-in: what to show, and the page to open.
pub struct Started {
    pub login: LoginStatus,
    /// None while another start is still opening its listener.
    pub page: Option<Secret>,
    pub reused: bool,
}

/// One running sign-in.
#[derive(Clone)]
struct Flight {
    id: String,
    /// Set to stop it.
    cancel: CancellationToken,
    /// Set when it has finished, however it finished.
    done: CancellationToken,
    page: Secret,
}

struct Inner {
    login: LoginStatus,
    /// A start is opening its listener.
    claimed: bool,
    flight: Option<Flight>,
    /// The client id OpenAI issued to a first sign-in that then failed: the
    /// next try uses it rather than registering once more.
    issued: Option<String>,
}

/// What a flight needs to finish.
struct Attempt {
    client_id: Option<String>,
    host_id: String,
    began_with: Option<(String, String)>,
    began: Began,
    state: Secret,
    nonce: Secret,
    verifier: Secret,
    redirect_uri: String,
}

/// The plan's sign-in and everything it keeps in memory.
pub struct SignIn {
    pub custody: Arc<Custody>,
    pub import_code: ImportCode,
    pub model_lists: PlanModelLists,
    lifetime: Duration,
    inner: Mutex<Inner>,
}

/// Seconds since the epoch on the app's clock.
pub fn unix(app: &AppState) -> f64 {
    app.now().timestamp_millis() as f64 / 1000.0
}

/// Releases a start's claim on every path out. A start whose page went away
/// before its listener opened leaves nothing pending.
struct Claim<'a>(&'a SignIn);

impl Drop for Claim<'_> {
    fn drop(&mut self) {
        let mut g = self.0.inner.lock();
        g.claimed = false;
        if g.flight.is_none() && g.login.state == LoginState::Pending {
            g.login = LoginStatus::idle();
        }
    }
}

impl SignIn {
    pub fn new(endpoints: Endpoints, lifetime: Duration) -> SignIn {
        SignIn {
            custody: Arc::new(Custody::new(endpoints)),
            import_code: ImportCode::default(),
            model_lists: PlanModelLists::default(),
            lifetime,
            inner: Mutex::new(Inner {
                login: LoginStatus::idle(),
                claimed: false,
                flight: None,
                issued: None,
            }),
        }
    }

    /// The snapshot now: a copy, no database and no network.
    pub fn snapshot(&self) -> LoginStatus {
        self.inner.lock().login.clone()
    }

    /// Claim a start, or answer what a start must hand back: one already
    /// opening, or (without `force`) a pending sign-in. `Err(None)` asks the
    /// caller to stop the running one first.
    fn claim(&self, force: bool) -> Result<Claim<'_>, Option<Started>> {
        let mut g = self.inner.lock();
        let again = |g: &Inner, page| Started {
            login: g.login.clone(),
            page,
            reused: true,
        };
        if g.claimed {
            return Err(Some(again(&g, None)));
        }
        if let Some(f) = g
            .flight
            .as_ref()
            .filter(|_| g.login.state == LoginState::Pending)
        {
            let page = f.page.clone();
            return Err((!force).then(|| again(&g, Some(page))));
        }
        g.claimed = true;
        g.login = LoginStatus {
            state: LoginState::Pending,
            message: words::PREPARING,
            ..LoginStatus::idle()
        };
        drop(g);
        Ok(Claim(self))
    }

    /// Start a sign-in: the page to open, at once, with no request sent.
    pub async fn start(
        self: &Arc<Self>,
        app: &Arc<AppState>,
        force: bool,
    ) -> Result<Started, Refused> {
        let _claim = match self.claim(force) {
            Ok(claim) => claim,
            Err(Some(running)) => return Ok(running),
            Err(None) => {
                self.cancel().await;
                match self.claim(false) {
                    Ok(claim) => claim,
                    Err(running) => return running.ok_or(words::UNEXPECTED),
                }
            }
        };
        match self.open(app).await {
            Ok(started) => Ok(started),
            Err(refused) => {
                let mut g = self.inner.lock();
                g.login.state = LoginState::Failed;
                g.login.message = refused.message;
                Err(refused)
            }
        }
    }

    async fn open(self: &Arc<Self>, app: &Arc<AppState>) -> Result<Started, Refused> {
        let began = Began::now(app);
        let custody = self.custody.clone();
        let (returning, host_id) = app
            .blocking(move |c| {
                let returning = Returning::of(custody.stored(c)?);
                Ok((returning, record::host_id(&*c.sqlite.conn()?)?))
            })
            .await
            .map_err(|e| {
                tracing::error!("The ChatGPT sign-in could not be prepared: {}", e);
                words::READ_FAILED
            })?;
        let listener = Listener::open().await?;
        let issued = self.inner.lock().issued.clone();
        let attempt = Attempt {
            client_id: returning.owner.as_ref().map(|o| o.0.clone()).or(issued),
            host_id,
            began_with: returning.owner,
            began,
            state: oauth::random_text(32),
            nonce: oauth::random_text(32),
            verifier: oauth::random_text(64),
            redirect_uri: listener.redirect_uri(),
        };
        let page = oauth::page_url(
            &self.custody.endpoints,
            &oauth::PageRequest {
                client_id: attempt.client_id.as_deref(),
                host_id: &attempt.host_id,
                login_hint: returning.email.as_deref(),
                ask_consent: returning.ask_consent,
                redirect_uri: &attempt.redirect_uri,
                state: &attempt.state,
                nonce: &attempt.nonce,
                verifier: &attempt.verifier,
            },
        );
        let (login, flight) = self.publish(unix(app), page.clone());
        if !began.is_current(app) {
            // The app signed out while the listener opened, when `stop` had
            // nothing to stop yet.
            self.stop();
            return Err(words::READ_FAILED);
        }
        let (me, weak) = (self.clone(), Arc::downgrade(app));
        app.spawn(async move { me.run(weak, flight, listener, attempt).await });
        tracing::info!("Sign in with ChatGPT started; waiting for the browser");
        Ok(Started {
            login,
            page: Some(page),
            reused: false,
        })
    }

    fn publish(&self, started: f64, page: Secret) -> (LoginStatus, Flight) {
        let flight = Flight {
            id: uuid::Uuid::new_v4().simple().to_string(),
            cancel: CancellationToken::new(),
            done: CancellationToken::new(),
            page,
        };
        let mut g = self.inner.lock();
        g.login = LoginStatus {
            state: LoginState::Pending,
            flow_id: flight.id.clone(),
            started_at: Some(started),
            expires_at: Some(started + self.lifetime.as_secs_f64()),
            message: "",
        };
        g.flight = Some(flight.clone());
        (g.login.clone(), flight)
    }

    /// Wait for the browser, finish the sign-in, say how it ended.
    async fn run(
        self: Arc<Self>,
        app: Weak<AppState>,
        flight: Flight,
        listener: Listener,
        attempt: Attempt,
    ) {
        let _done = flight.done.clone().drop_guard();
        // The listener belongs to this wait alone: it closes with it.
        let callback = tokio::select! {
            biased;
            _ = flight.cancel.cancelled() => return,
            _ = tokio::time::sleep(self.lifetime) => None,
            c = listener.wait(&attempt.state) => Some(c),
        };
        let ending = match callback {
            None => {
                tracing::info!("Sign in with ChatGPT expired unanswered");
                (LoginState::Expired, words::EXPIRED)
            }
            Some(callback) => match self.finish(&app, &flight, callback, attempt).await {
                None => return,
                Some(Ok(true)) => {
                    tracing::info!("Sign in with ChatGPT finished; plan usage allowed");
                    (LoginState::Authorised, "")
                }
                Some(Ok(false)) => {
                    tracing::info!("Sign in with ChatGPT finished without plan usage");
                    (LoginState::Failed, words::CONSENT.message)
                }
                Some(Err(refused)) => {
                    tracing::warn!("Sign in with ChatGPT did not finish: {}", refused.message);
                    (LoginState::Failed, refused.message)
                }
            },
        };
        self.end(&flight.id, ending.0, ending.1);
    }

    /// The code for tokens, then the tokens into the vault. `None` when it
    /// was cancelled on the way. Saving is never cut short: from there on a
    /// cancel finds the sign-in made, and leaves it.
    async fn finish(
        &self,
        app: &Weak<AppState>,
        flight: &Flight,
        callback: Callback,
        attempt: Attempt,
    ) -> Option<Result<bool, Refused>> {
        let app = app.upgrade()?;
        let approved = tokio::select! {
            biased;
            _ = flight.cancel.cancelled() => return None,
            r = self.approve(&app, callback, attempt) => r,
        };
        let approved = match approved {
            Ok(a) => a,
            Err(refused) => return Some(Err(refused)),
        };
        let cancel = flight.cancel.clone();
        let kept = self
            .custody
            .commit(&app, approved, move || cancel.is_cancelled())
            .await;
        if kept.is_ok() {
            self.inner.lock().issued = None;
            self.model_lists.clear();
        } else if flight.cancel.is_cancelled() {
            return None;
        }
        Some(kept)
    }

    /// Exchange the code and verify whose account it is.
    async fn approve(
        &self,
        app: &Arc<AppState>,
        callback: Callback,
        attempt: Attempt,
    ) -> Result<Approved, Refused> {
        let client_id = self.client_id_of(&callback, &attempt)?;
        let code = callback
            .code
            .filter(|c| !c.is_empty() && c.len() <= MAX_CODE)
            .ok_or(words::INCOMPLETE)?;
        let endpoints = &self.custody.endpoints;
        let keys = oauth::signing_keys(endpoints).await?;
        let (verifier, uri) = (&attempt.verifier, attempt.redirect_uri.as_str());
        let reply = oauth::exchange_code(endpoints, &client_id, &code, verifier, uri).await?;
        if reply.status != 200 {
            tracing::error!("ChatGPT refused the sign-in's code (HTTP {})", reply.status);
            return Err(words::EXCHANGE_FAILED);
        }
        let scope = callback.scope.as_deref();
        let tokens =
            Tokens::from_reply(&reply.body, None, scope, unix(app)).ok_or(words::INCOMPLETE)?;
        let nonce = Some(attempt.nonce.expose());
        let identity = self
            .custody
            .verify(app, &keys, tokens.id.expose(), &client_id, nonce, true)
            .ok_or(words::UNVERIFIED)?;
        Ok(Approved {
            client_id,
            host_id: attempt.host_id,
            identity,
            tokens,
            began_with: attempt.began_with,
            began: attempt.began,
        })
    }

    /// The client id the exchange uses: the one this sign-in began with, or
    /// the one OpenAI issued to a first sign-in. Another one than it began
    /// with is refused.
    fn client_id_of(&self, callback: &Callback, attempt: &Attempt) -> Result<String, Refused> {
        let issued = callback.client_id.as_deref();
        let usable = issued.filter(|id| issued_client_id(id));
        if attempt.client_id.is_none() {
            if let Some(id) = usable {
                self.inner.lock().issued = Some(id.to_string());
            }
        }
        if callback.denied {
            return Err(words::NOT_APPROVED);
        }
        match &attempt.client_id {
            None => usable
                .map(str::to_string)
                .ok_or(words::REGISTRATION_INCOMPLETE),
            Some(ours) if issued.is_none_or(|id| id == ours) => Ok(ours.clone()),
            Some(_) => {
                if attempt.began_with.is_none() {
                    self.inner.lock().issued = None;
                }
                Err(words::REGISTRATION_MISMATCH)
            }
        }
    }

    /// End the sign-in, but only if it is still this flight's.
    fn end(&self, flight: &str, state: LoginState, message: &'static str) {
        let mut g = self.inner.lock();
        if g.flight.as_ref().is_some_and(|f| f.id == flight) {
            g.flight = None;
            g.login.state = state;
            g.login.message = message;
        }
    }

    /// Stop a sign-in in flight and wait for its listener to close; true
    /// when a pending one stopped. One that was finished in the meantime
    /// stays finished.
    pub async fn cancel(&self) -> bool {
        let Some(flight) = self.inner.lock().flight.clone() else {
            return false;
        };
        flight.cancel.cancel();
        if tokio::time::timeout(CANCEL_WAIT, flight.done.cancelled())
            .await
            .is_err()
        {
            tracing::warn!("The ChatGPT sign-in did not stop within the cancel wait");
        }
        let pending = self
            .inner
            .lock()
            .flight
            .as_ref()
            .is_some_and(|f| f.id == flight.id);
        self.end(&flight.id, LoginState::Cancelled, words::CANCELLED);
        if pending {
            tracing::info!("Sign in with ChatGPT cancelled");
        }
        pending
    }

    /// The app signs out, locks, resets or quits: the listener closes now,
    /// without waiting, and nothing of the sign-in stays in memory.
    pub fn stop(&self) {
        let flight = self.inner.lock().flight.clone();
        if let Some(f) = flight {
            f.cancel.cancel();
            self.end(&f.id, LoginState::Cancelled, words::CANCELLED);
        }
        self.inner.lock().issued = None;
        self.import_code.drop_code();
        self.model_lists.clear();
        self.custody.forget_memory();
    }

    /// Sign the plan out ([`Custody::sign_out`]), in a task of its own: a
    /// page that closes half way must not leave a revoked sign-in stored.
    pub async fn sign_out(
        self: &Arc<Self>,
        app: &Arc<AppState>,
        account: bool,
    ) -> Result<SignOut, Refused> {
        self.cancel().await;
        let (me, ctx) = (self.clone(), app.clone());
        let result = owned(app, async move { me.custody.sign_out(&ctx, account).await }).await?;
        self.model_lists.clear();
        let mut g = self.inner.lock();
        if account {
            g.issued = None;
        }
        if g.login.state != LoginState::Pending {
            g.login = LoginStatus::idle();
        }
        Ok(result)
    }

    /// Keep a sign-in made on another computer ([`Custody::import`]), in a
    /// task of its own: its refresh token may be spent on the way.
    pub async fn import(
        self: &Arc<Self>,
        app: &Arc<AppState>,
        upload: Upload,
    ) -> Result<(), Refused> {
        let (me, ctx) = (self.clone(), app.clone());
        owned(app, async move { me.custody.import(&ctx, upload).await }).await?;
        self.model_lists.clear();
        Ok(())
    }
}

/// Run `work` to its end in a task the app owns, whoever stops waiting.
async fn owned<T: Send + 'static>(
    app: &Arc<AppState>,
    work: impl std::future::Future<Output = Result<T, Refused>> + Send + 'static,
) -> Result<T, Refused> {
    let (tell, told) = tokio::sync::oneshot::channel();
    app.spawn(async move {
        let _ = tell.send(work.await);
    });
    told.await.unwrap_or(Err(words::UNEXPECTED))
}
