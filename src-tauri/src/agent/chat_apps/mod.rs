//! The chat apps the trader talks to their bots from (the web's
//! `services/agent/channels.py`, `chat_bridge.py` and the apps' own modules,
//! openalgo#2694 and after). In all that arrives here, only one sender is the
//! trader: the account they paired, writing in the private chat it was paired
//! in. Nobody else is answered, and nothing they send changes anything.
//!
//! - `store`: the paired accounts, one for each app, and their switches
//!   (migration `168_agent_chat_apps`).
//! - `codes`: the one-time codes that pair them.
//! - `pairing`: what the settings page asks and what pairs an account.
//! - `commands`: what an account tells OpenAlgo with a command, and the reply.
//!
//! Nothing is answered while nobody is signed in to OpenAlgo: a code is taken,
//! and a bot answers, in the app's own session
//! ([`crate::session::of_the_app`]), which ends with the last browser's.

pub mod codes;
pub(crate) mod commands;
pub mod pairing;
pub mod store;

/// The chat apps' state, owned by the Agent.
#[derive(Default)]
pub struct ChatApps {
    codes: codes::Codes,
}

impl ChatApps {
    /// The one-time codes that wait to be sent.
    pub(crate) fn codes(&self) -> &codes::Codes {
        &self.codes
    }

    /// Forget what waits in memory: a sign-out, a password change, a fresh
    /// start or an account reset.
    pub fn forget(&self) {
        self.codes.forget();
    }
}

#[cfg(test)]
mod tests;
