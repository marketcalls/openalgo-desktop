//! The passes running now, one a chat.
//!
//! One runs for the browser session whose question it follows and ends with
//! that session, as an answer does ([`crate::agent::run::registry`]): a
//! signed-out trader pays for no model call, and nothing of theirs is kept.
//! It also ends when its chat is deleted or edited, and with every other at a
//! sign-out, a lock, an account reset and a quit. An entry lives as long as
//! its [`Pass`].

use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

struct Running {
    session: String,
    stop: CancellationToken,
}

#[derive(Default)]
pub struct Passes(Mutex<HashMap<i64, Running>>);

/// A chat held for one pass; dropping it lets the next one begin.
pub struct Pass {
    passes: Arc<Passes>,
    conversation: i64,
    stop: CancellationToken,
}

impl Pass {
    /// Cancelled once nothing may be kept any more.
    pub fn stop(&self) -> &CancellationToken {
        &self.stop
    }
}

impl Drop for Pass {
    fn drop(&mut self) {
        self.passes.0.lock().remove(&self.conversation);
    }
}

impl Passes {
    /// Hold a chat for one pass; none while one runs there, and for a session
    /// that has ended. `signed_in` is asked under the lock the end of a
    /// session needs, so a pass is refused here or stopped by
    /// [`Passes::sessions_ended`].
    pub fn claim(
        self: &Arc<Self>,
        conversation: i64,
        session: &str,
        signed_in: &(dyn Fn() -> bool + Send + Sync),
    ) -> Option<Pass> {
        let mut running = self.0.lock();
        if !signed_in() || running.contains_key(&conversation) {
            return None;
        }
        let stop = CancellationToken::new();
        let pass = Running {
            session: session.into(),
            stop: stop.clone(),
        };
        running.insert(conversation, pass);
        Some(Pass {
            passes: self.clone(),
            conversation,
            stop,
        })
    }

    /// Stop a chat's pass: the chat is deleted, or its messages are edited.
    pub fn stop(&self, conversation: i64) {
        self.stop_where(|id, _| id == conversation);
    }

    /// Stop every one (sign-out, lock, reset, quit).
    pub fn stop_all(&self) {
        self.stop_where(|_, _| true);
    }

    /// Browser sessions ended: what ran for them stops.
    pub fn sessions_ended(&self, ended: &[String]) {
        self.stop_where(|_, pass| ended.contains(&pass.session));
    }

    #[cfg(test)]
    pub fn is_idle(&self) -> bool {
        self.0.lock().is_empty()
    }

    fn stop_where(&self, which: impl Fn(i64, &Running) -> bool) {
        for (id, pass) in self.0.lock().iter() {
            if which(*id, pass) {
                pass.stop.cancel();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(passes: &Arc<Passes>, conversation: i64, session: &str) -> Pass {
        passes
            .claim(conversation, session, &|| true)
            .expect("the chat is free")
    }

    #[test]
    fn a_chat_has_one_at_a_time_and_is_free_after_it() {
        let passes = Arc::new(Passes::default());
        let first = held(&passes, 1, "a");
        assert!(passes.claim(1, "a", &|| true).is_none(), "the same chat");
        let other = held(&passes, 2, "a");
        drop(first);
        drop((held(&passes, 1, "a"), other));
        assert!(passes.0.lock().is_empty());
    }

    #[test]
    fn it_ends_with_the_session_it_runs_for() {
        let passes = Arc::new(Passes::default());
        let (mine, other) = (held(&passes, 1, "a"), held(&passes, 2, "b"));
        passes.sessions_ended(&["a".into()]);
        assert!(mine.stop().is_cancelled());
        assert!(!other.stop().is_cancelled());
        assert!(
            passes.claim(3, "a", &|| false).is_none(),
            "and none begins for it"
        );
    }

    #[test]
    fn a_deleted_or_edited_chat_and_a_lock_stop_it() {
        let passes = Arc::new(Passes::default());
        let (first, second) = (held(&passes, 1, "a"), held(&passes, 2, "a"));
        passes.stop(1);
        assert!(first.stop().is_cancelled());
        assert!(!second.stop().is_cancelled());
        passes.stop_all();
        assert!(second.stop().is_cancelled());
    }
}
