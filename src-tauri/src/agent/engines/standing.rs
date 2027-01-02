//! Whether an engine may answer now, and the end of one that broke the rules.
//!
//! SECURITY: asked before every question leaves, and again before an engine
//! hears what became of an approval ([`ready`]). It may answer only while it
//! is on, its last safety test was passed, and the program that would be
//! started, its version, OpenAlgo's switches and its sign-in are the ones of
//! that test (`super::approved`). So the tools it has are known before it is
//! started, and what it then says of them only confirms that.
//!
//! An engine that used something of its own is switched off in memory first
//! ([`broke`]), then in the database, then written to the audit trail. A write
//! that fails is tried again at the next question and lets nothing through.

use super::approved;
use super::known::{self, Look};
use super::managed;
use super::programs::find::{Around, Found, Program, SearchPath};
use super::protocol::{Breach, Failure};
use super::sign_in::SignIn;
use super::spec::Spec;
use super::store::{self, Confinement, Kept};
use crate::agent::contract::frames::ErrorKind;
use crate::agent::safety::audit::{self, Entry, Phase};
use crate::state::AppState;
use serde_json::json;
use std::sync::Arc;

/// The program an engine answers with, as it was just looked at.
pub struct Ready {
    pub program: Program,
    /// The folders it finds other programs in.
    pub path: SearchPath,
    pub fingerprint: String,
}

/// Why an engine does not answer, as the trader reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotReady {
    pub why: String,
    pub kind: ErrorKind,
}

impl NotReady {
    fn config(why: String) -> Self {
        Self {
            why,
            kind: ErrorKind::Config,
        }
    }

    fn unread(title: &str, why: &dyn std::fmt::Display) -> Self {
        tracing::error!("What is kept of {} could not be read: {}", title, why);
        Self {
            why: format!("OpenAlgo could not check {title}. Try again."),
            kind: ErrorKind::Internal,
        }
    }
}

/// The engine's program, if it may answer a chat now.
pub async fn ready(app: &Arc<AppState>, spec: &'static Spec) -> Result<Ready, NotReady> {
    let kept = kept(app, spec).await?;
    if let Some(why) = refusal_of(&kept, spec) {
        let testing = app.agent.engines().testing.lock().contains(spec.kind);
        return Err(NotReady::config(match testing {
            true => being_tested(spec.title),
            false => why,
        }));
    }
    let (ready, sign_in) = found(app, spec).await?;
    if kept.fingerprint.as_deref() == Some(ready.fingerprint.as_str()) {
        return Ok(ready);
    }
    if sign_in == SignIn::Unknown {
        return Err(NotReady::config(sign_in_unsaid(spec.title)));
    }
    Err(NotReady::config(changed(spec.title)))
}

pub fn sign_in_unsaid(title: &str) -> String {
    format!("{title} did not say whether it is signed in. Try again in a minute.")
}

fn being_tested(title: &str) -> String {
    format!("OpenAlgo is running {title}'s safety check. Try again in a minute.")
}

pub fn changed(title: &str) -> String {
    format!("{title} changed since its safety test. Run Test again in Agent settings.")
}

/// Why it answers no chat, from what is kept of it alone.
pub fn refusal_of(kept: &Kept, spec: &Spec) -> Option<String> {
    let title = spec.title;
    match kept.confinement {
        Confinement::CannotConfine => Some(kept.reason.clone().unwrap_or_else(|| {
            format!(
                "OpenAlgo cannot yet keep {title}'s own file and shell tools switched off, so it \
                 answers no chat."
            )
        })),
        Confinement::Untested => Some(format!(
            "Run the safety test for {title} in Agent settings, before chatting with it."
        )),
        Confinement::Confined if !kept.enabled => {
            Some(format!("{title} is off. Switch it on in Agent settings."))
        }
        Confinement::Confined => None,
    }
}

/// What is kept of it, a breach that is not saved yet included.
pub async fn kept(app: &Arc<AppState>, spec: &'static Spec) -> Result<Kept, NotReady> {
    let engines = app.agent.engines();
    let unsaved = engines.trips.lock().unsaved(spec.kind);
    if let Some(reason) = &unsaved {
        save_breach(app, spec, reason.clone()).await;
    }
    let read = app.blocking(move |c| store::read(&*c.sqlite.conn()?, spec.kind));
    let kept = read.await.map_err(|e| NotReady::unread(spec.title, &e))?;
    Ok(match unsaved {
        None => kept,
        Some(reason) => Kept {
            enabled: false,
            confinement: Confinement::CannotConfine,
            reason: Some(reason),
            fingerprint: None,
            ..kept
        },
    })
}

/// The program as it is on this computer now, and its sign-in, whether or not
/// it has passed a test.
pub async fn found(app: &Arc<AppState>, spec: &'static Spec) -> Result<(Ready, SignIn), NotReady> {
    let engines = app.agent.engines();
    let look = engines.known_or_look(app, spec).await;
    let look = look.map_err(|e| NotReady::unread(spec.title, &e))?;
    let look = look.ok_or_else(|| NotReady::unread(spec.title, &"no look"))?;
    let program = usable(&look, spec).map_err(NotReady::config)?;
    let set = tokio::task::spawn_blocking(|| managed::refusal(spec)).await;
    if let Some(why) = set.unwrap_or_else(|_| Some(managed::sentence(spec.title))) {
        return Err(NotReady::config(why));
    }
    let setting = engines.setting(app);
    let around = Around {
        errand: &setting.programs.errand(),
        here: &setting.here,
        path: &look.path,
    };
    let sign_in = known::sign_in(&around, spec, &program.starts).await;
    engines.known.signed(spec.kind, &look, &sign_in);
    if sign_in == SignIn::Out {
        let (why, kind) = Failure::SignedOut.told(spec.title, &command(spec, spec.sign_in));
        return Err(NotReady { why, kind });
    }
    let (of, state) = (program.clone(), sign_in.clone());
    let read = tokio::task::spawn_blocking(move || approved::fingerprint(spec, &of, &state));
    let read = read.await.unwrap_or_else(|e| Err(std::io::Error::other(e)));
    let fingerprint = read.map_err(|e| {
        tracing::warn!("The program of {} could not be read: {}", spec.title, e);
        NotReady::config(format!(
            "OpenAlgo could not read {}'s program. Choose Check again in Agent settings, then run \
             the test again.",
            spec.title
        ))
    })?;
    let ready = Ready {
        program,
        path: look.path,
        fingerprint,
    };
    Ok((ready, sign_in))
}

/// A command of its program, as the trader types it in a terminal.
pub fn command(spec: &Spec, words: &str) -> String {
    format!("{} {words}", spec.names.first().unwrap_or(&spec.kind))
}

/// The program a look found, or why there is none to use.
pub fn usable(look: &Look, spec: &Spec) -> Result<Program, String> {
    if let Some(why) = &look.managed {
        return Err(why.clone());
    }
    let title = spec.title;
    match &look.found {
        Found::Ready(program) => Ok(program.clone()),
        Found::TooOld(program) => Err(format!(
            "{title} {} is too old for OpenAlgo, which needs {} or newer. Update it, then choose \
             Check again in Agent settings.",
            program.version, spec.oldest
        )),
        Found::Missing => Err(format!(
            "{title} was not found on this computer. Install it, or give its path in Agent \
             settings, then choose Check again."
        )),
        Found::Unusable(_, why) => Err(why.clone()),
    }
}

/// An engine used something of its own in a chat. What the trader reads of it.
pub async fn broke(app: &Arc<AppState>, spec: &'static Spec, breach: &Breach, chat: i64) -> String {
    let reason = breach.sentence(spec.title);
    switch_off(app, spec, breach, reason.clone(), Some(chat)).await;
    reason
}

/// It answers nothing until it has passed a test again.
pub async fn switch_off(
    app: &Arc<AppState>,
    spec: &'static Spec,
    breach: &Breach,
    reason: String,
    chat: Option<i64>,
) {
    let engines = app.agent.engines();
    engines.trips.lock().note(spec.kind, reason.clone());
    tracing::error!(
        "{} used something of its own ({}: {}) and was switched off",
        spec.title,
        breach.what,
        breach.names.join(", ")
    );
    save_breach(app, spec, reason.clone()).await;
    let mut entry = Entry::new(Phase::Result, &format!("engine:{}", spec.kind));
    entry.conversation_id = chat;
    entry.risk_verdict = Some(format!("tripwire:{}", breach.what));
    entry.ok = Some(false);
    entry.response = Some(json!({"reason": reason, "names": breach.names}));
    audit::append(app, entry).await;
    crate::agent::events::engines_changed(app);
}

async fn save_breach(app: &Arc<AppState>, spec: &'static Spec, reason: String) {
    let saved = app
        .blocking(move |c| store::not_confined(&*c.sqlite.conn()?, spec.kind, &reason, c.now()))
        .await;
    match saved {
        Ok(()) => app.agent.engines().trips.lock().saved(spec.kind),
        Err(e) => tracing::error!("That {} was switched off is not saved: {}", spec.title, e),
    }
}

#[cfg(test)]
mod tests;
