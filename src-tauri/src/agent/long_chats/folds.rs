//! The summaries being written now, one a chat (the web's `_Folds`).
//!
//! One is written for the browser session that asked for it, or whose
//! question it follows, and ends with that session, as an answer does
//! ([`crate::agent::run::registry`]): a signed-out trader pays for no model
//! call. It also ends when its chat is deleted or edited, and with every
//! other at a sign-out, a lock, an account reset and a quit. An entry lives
//! as long as its [`Folding`] guard.

use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

/// Why no summary may be written.
#[derive(Debug, PartialEq, Eq)]
pub enum NotClaimed {
    /// One is being written in this chat.
    Busy,
    /// The session that asked has ended.
    SignedOut,
}

struct Writing {
    session: String,
    stop: CancellationToken,
    done: CancellationToken,
}

#[derive(Default)]
pub struct Folds(Mutex<HashMap<i64, Writing>>);

/// A chat held for one summary, or for a fresh start; dropping it frees the
/// chat.
pub struct Folding {
    folds: Arc<Folds>,
    conversation: i64,
    stop: CancellationToken,
}

impl Folding {
    /// Cancelled once the summary is no longer wanted.
    pub fn stop(&self) -> &CancellationToken {
        &self.stop
    }
}

impl Drop for Folding {
    fn drop(&mut self) {
        if let Some(writing) = self.folds.0.lock().remove(&self.conversation) {
            writing.done.cancel();
        }
    }
}

impl Folds {
    /// Hold a chat for one summary. `signed_in` is asked under the lock the
    /// end of a session needs, so a summary is refused here or stopped by
    /// [`Folds::sessions_ended`].
    pub fn claim(
        self: &Arc<Self>,
        conversation: i64,
        session: &str,
        signed_in: &(dyn Fn() -> bool + Send + Sync),
    ) -> Result<Folding, NotClaimed> {
        let mut writing = self.0.lock();
        if !signed_in() {
            return Err(NotClaimed::SignedOut);
        }
        if writing.contains_key(&conversation) {
            return Err(NotClaimed::Busy);
        }
        let stop = CancellationToken::new();
        writing.insert(
            conversation,
            Writing {
                session: session.into(),
                stop: stop.clone(),
                done: CancellationToken::new(),
            },
        );
        Ok(Folding {
            folds: self.clone(),
            conversation,
            stop,
        })
    }

    /// Cancelled when the summary a chat is writing now is over; none when it
    /// writes none.
    pub fn writing(&self, conversation: i64) -> Option<CancellationToken> {
        self.0.lock().get(&conversation).map(|w| w.done.clone())
    }

    /// Stop a chat's summary: the chat is being deleted, or its turns edited.
    pub fn stop(&self, conversation: i64) {
        self.stop_where(|id, _| id == conversation);
    }

    /// Stop every one (sign-out, lock, reset, quit).
    pub fn stop_all(&self) {
        self.stop_where(|_, _| true);
    }

    /// Browser sessions ended: what was being written for them stops.
    pub fn sessions_ended(&self, ended: &[String]) {
        self.stop_where(|_, w| ended.contains(&w.session));
    }

    fn stop_where(&self, which: impl Fn(i64, &Writing) -> bool) {
        for (id, writing) in self.0.lock().iter() {
            if which(*id, writing) {
                writing.stop.cancel();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(folds: &Arc<Folds>, conversation: i64, session: &str) -> Folding {
        folds
            .claim(conversation, session, &|| true)
            .unwrap_or_else(|e| panic!("{:?}", e))
    }

    #[test]
    fn a_chat_has_one_at_a_time_and_is_free_after_it() {
        let folds = Arc::new(Folds::default());
        assert!(folds.writing(1).is_none());
        let first = held(&folds, 1, "a");
        let done = folds.writing(1).expect("being written");
        assert_eq!(
            folds.claim(1, "a", &|| true).err(),
            Some(NotClaimed::Busy),
            "the same chat"
        );
        let other = held(&folds, 2, "a");
        assert!(!done.is_cancelled());
        drop(first);
        assert!(done.is_cancelled(), "whoever waits goes on");
        assert!(folds.writing(1).is_none());
        drop((held(&folds, 1, "a"), other));
        assert!(folds.0.lock().is_empty());
    }

    #[test]
    fn it_ends_with_the_session_it_is_written_for() {
        let folds = Arc::new(Folds::default());
        let (mine, other) = (held(&folds, 1, "a"), held(&folds, 2, "b"));
        folds.sessions_ended(&["a".into()]);
        assert!(mine.stop().is_cancelled());
        assert!(!other.stop().is_cancelled());
        assert_eq!(
            folds.claim(3, "a", &|| false).err(),
            Some(NotClaimed::SignedOut),
            "and none begins for it"
        );
    }

    #[test]
    fn a_deleted_or_edited_chat_and_a_lock_stop_it() {
        let folds = Arc::new(Folds::default());
        let (first, second) = (held(&folds, 1, "a"), held(&folds, 2, "a"));
        folds.stop(1);
        assert!(first.stop().is_cancelled());
        assert!(!second.stop().is_cancelled());
        folds.stop_all();
        assert!(second.stop().is_cancelled());
    }
}
