//! The ChatGPT plan as a second billing path (the web's
//! `services/agent/chatgpt_oauth.py`, `chatgpt_plan.py`, `chatgpt_models.py`
//! and `chatgpt_transfer.py`).
//!
//! A model registered as `chatgpt/<name>` runs on the trader's ChatGPT plan,
//! signed in through OpenAI's own page ("Sign in with ChatGPT", with plan
//! usage), and its turns report tokens and no cost; the same model as
//! `openai/<name>` spends API credits. The prefix of the resolved row is the
//! only thing that decides which (D-026).
//!
//! - `oauth`: OpenAI's page and the requests for keys, tokens, revocation.
//! - `identity`: the checks an ID token has to pass.
//! - `callback`: the listener the browser comes back to.
//! - `signin`: the one sign-in at a time.
//! - `custody`: the tokens in use: renewal, sign-out, import.
//! - `record`: the saved sign-in (`oauth:chatgpt_plan`) and its migration.
//! - `transfer`: a sign-in made on another computer (the server build).
//! - `models`: the models the plan offers.
//! - `request`: the request a plan turn sends.
//! - `words`: what a trader reads.
//! - `service`: what the `/agent/api/chatgpt/*` routes answer.
//!
//! [`ChatGptPlan`] is installed as the Agent's [`PlanSignIn`]: the setup
//! gate, the model resolver and the model test ask it, and none of those
//! questions touches the network or starts a sign-in.

mod callback;
pub(crate) mod custody;
mod identity;
pub(crate) mod models;
pub(crate) mod oauth;
pub(crate) mod record;
pub(crate) mod request;
pub(crate) mod service;
pub(crate) mod signin;
mod transfer;
pub(crate) mod words;

/// The name the run's model client shapes a request by.
pub(crate) use request as codex;

#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) use oauth::Endpoints;

use crate::agent::contract::model::{ModelError, ProviderAuth, ProviderCredentials};
use crate::agent::plan::PlanSignIn;
use crate::state::AppState;
use signin::SignIn;
use std::sync::{Arc, Weak};

/// The plan's sign-in, as the Agent sees it.
pub struct ChatGptPlan {
    sign_in: Arc<SignIn>,
}

impl Default for ChatGptPlan {
    fn default() -> Self {
        ChatGptPlan {
            sign_in: Arc::new(SignIn::new(oauth::Endpoints::default(), signin::LIFETIME)),
        }
    }
}

#[cfg(test)]
impl ChatGptPlan {
    /// A plan whose sign-in goes to a test's own server.
    pub(crate) fn at(endpoints: Endpoints, lifetime: std::time::Duration) -> ChatGptPlan {
        ChatGptPlan {
            sign_in: Arc::new(SignIn::new(endpoints, lifetime)),
        }
    }
}

impl PlanSignIn for ChatGptPlan {
    fn is_authorised(&self, app: &AppState) -> bool {
        self.ensure_ready(app).is_ok()
    }

    /// A database read, no network: an access token that expired is renewed
    /// by the request that needs it.
    fn ensure_ready(&self, app: &AppState) -> Result<(), String> {
        let stored = self.sign_in.custody.stored(app).map_err(|e| {
            tracing::error!("The ChatGPT sign-in could not be read: {}", e);
            words::READ_FAILED.message.to_string()
        })?;
        match stored.plan_tokens() {
            Ok(_) => Ok(()),
            Err(refused) => Err(refused.message.to_string()),
        }
    }

    fn credentials(&self, app: &Arc<AppState>) -> Arc<dyn ProviderCredentials> {
        Arc::new(PlanCredentials {
            app: Arc::downgrade(app),
            sign_in: self.sign_in.clone(),
        })
    }

    fn stop(&self) {
        self.sign_in.stop();
    }
}

/// What each plan request authenticates with, asked for request by request:
/// a turn that outlives its access token goes on with a renewed one.
struct PlanCredentials {
    app: Weak<AppState>,
    sign_in: Arc<SignIn>,
}

#[async_trait::async_trait]
impl ProviderCredentials for PlanCredentials {
    async fn fetch(&self) -> Result<ProviderAuth, ModelError> {
        let refused = |r: words::Refused| ModelError::MissingCredential(r.message.into());
        let app = self.app.upgrade().ok_or(refused(words::READ_FAILED))?;
        let access = self.sign_in.custody.access(&app).await.map_err(refused)?;
        Ok(ProviderAuth {
            key: Some(access),
            headers: vec![("User-Agent".into(), "OpenAlgo".into())],
        })
    }
}

/// The installed plan's sign-in, when the installed plan is this one (a
/// test may install another).
fn sign_in_of(app: &AppState) -> Option<Arc<SignIn>> {
    let plan = app.agent.plan();
    let any: &dyn std::any::Any = &*plan;
    any.downcast_ref::<ChatGptPlan>().map(|p| p.sign_in.clone())
}
