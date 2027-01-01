//! The model calls made for a chat outside its answers, now: one summary a
//! chat (the web's `_Folds`), and one noticing pass
//! ([`crate::agent::bots::notice`]) beside it.
//!
//! One is made for the browser session that asked for it, or whose question
//! it follows, and ends with that session, as an answer does
//! ([`crate::agent::run::registry`]): a signed-out trader pays for no model
//! call, and nothing of theirs is kept. It also ends when its chat is deleted
//! or edited, and with every other at a sign-out, a lock, an account reset and
//! a quit. Both kinds are in one registry, so neither can be forgotten there.
//! An entry lives as long as its [`Folding`] guard, which is let go only once
//! nothing of its call is on its way to the database, so a quit can wait for
//! it ([`Folds::wait_idle`]).

use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

/// What a chat is held for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Call {
    /// A summary of its earlier turns, or a fresh start.
    Summary,
    /// Noticing what the trader said about themselves.
    Noticing,
}

/// Why no call may be made.
#[derive(Debug, PartialEq, Eq)]
pub enum NotClaimed {
    /// One of its kind is being made for this chat.
    Busy,
    /// The session that asked has ended.
    SignedOut,
}

struct Writing {
    session: String,
    stop: CancellationToken,
    done: CancellationToken,
}

type Key = (i64, Call);

#[derive(Default)]
pub struct Folds(Mutex<HashMap<Key, Writing>>);

/// A chat held for one call; dropping it frees the chat.
pub struct Folding {
    folds: Arc<Folds>,
    key: Key,
    stop: CancellationToken,
}

impl Folding {
    /// Cancelled once its result is no longer wanted.
    pub fn stop(&self) -> &CancellationToken {
        &self.stop
    }
}

impl Drop for Folding {
    fn drop(&mut self) {
        if let Some(writing) = self.folds.0.lock().remove(&self.key) {
            writing.done.cancel();
        }
    }
}

impl Folds {
    /// Hold a chat for one call. `signed_in` is asked under the lock the end
    /// of a session needs, so a call is refused here or stopped by
    /// [`Folds::sessions_ended`].
    pub fn claim(
        self: &Arc<Self>,
        conversation: i64,
        call: Call,
        session: &str,
        signed_in: &(dyn Fn() -> bool + Send + Sync),
    ) -> Result<Folding, NotClaimed> {
        let mut writing = self.0.lock();
        if !signed_in() {
            return Err(NotClaimed::SignedOut);
        }
        let key = (conversation, call);
        if writing.contains_key(&key) {
            return Err(NotClaimed::Busy);
        }
        let stop = CancellationToken::new();
        writing.insert(
            key,
            Writing {
                session: session.into(),
                stop: stop.clone(),
                done: CancellationToken::new(),
            },
        );
        Ok(Folding {
            folds: self.clone(),
            key,
            stop,
        })
    }

    /// Cancelled when the summary a chat is writing now is over; none when it
    /// writes none.
    pub fn writing(&self, conversation: i64) -> Option<CancellationToken> {
        let key = (conversation, Call::Summary);
        self.0.lock().get(&key).map(|w| w.done.clone())
    }

    /// Stop a chat's calls: the chat is being deleted, or its turns edited.
    pub fn stop(&self, conversation: i64) {
        self.stop_where(|id, _| id == conversation);
    }

    /// Stop every one (sign-out, lock, reset, quit).
    pub fn stop_all(&self) {
        self.stop_where(|_, _| true);
    }

    /// Browser sessions ended: what was being made for them stops.
    pub fn sessions_ended(&self, ended: &[String]) {
        self.stop_where(|_, w| ended.contains(&w.session));
    }

    /// Wait until no call is being made and none is being stored.
    pub async fn wait_idle(&self) {
        while let Some(done) = self.first() {
            done.cancelled().await;
        }
    }

    /// The end of one of the calls made now.
    fn first(&self) -> Option<CancellationToken> {
        self.0.lock().values().next().map(|w| w.done.clone())
    }

    #[cfg(test)]
    pub fn is_idle(&self) -> bool {
        self.0.lock().is_empty()
    }

    fn stop_where(&self, which: impl Fn(i64, &Writing) -> bool) {
        for ((id, _), writing) in self.0.lock().iter() {
            if which(*id, writing) {
                writing.stop.cancel();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held_for(call: Call, folds: &Arc<Folds>, conversation: i64, session: &str) -> Folding {
        folds
            .claim(conversation, call, session, &|| true)
            .unwrap_or_else(|e| panic!("{:?}", e))
    }

    fn held(folds: &Arc<Folds>, conversation: i64, session: &str) -> Folding {
        held_for(Call::Summary, folds, conversation, session)
    }

    #[test]
    fn a_chat_has_one_at_a_time_and_is_free_after_it() {
        let folds = Arc::new(Folds::default());
        assert!(folds.writing(1).is_none());
        let first = held(&folds, 1, "a");
        let done = folds.writing(1).expect("being written");
        assert_eq!(
            folds.claim(1, Call::Summary, "a", &|| true).err(),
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
            folds.claim(3, Call::Summary, "a", &|| false).err(),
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

    /// A stop only marks a call. The wait is over when the last of them has
    /// let go, which is after what it stores.
    #[tokio::test]
    async fn the_wait_goes_on_until_every_call_has_let_go() {
        let folds = Arc::new(Folds::default());
        folds.wait_idle().await;
        let calls = [Call::Summary, Call::Noticing].map(|call| held_for(call, &folds, 1, "a"));
        let waiting = folds.clone();
        let wait = tokio::spawn(async move { waiting.wait_idle().await });
        folds.stop_all();
        for call in calls {
            tokio::task::yield_now().await;
            assert!(!wait.is_finished());
            drop(call);
        }
        let most = std::time::Duration::from_secs(20);
        tokio::time::timeout(most, wait).await.unwrap().unwrap();
    }

    /// A noticing pass neither waits for a summary nor is one, and ends with
    /// everything a summary ends with.
    #[test]
    fn a_noticing_pass_runs_beside_a_summary_and_ends_with_it() {
        let ends: [fn(&Folds); 3] = [
            |folds| folds.stop(1),
            |folds| folds.sessions_ended(&["a".into()]),
            |folds| folds.stop_all(),
        ];
        for end in ends {
            let folds = Arc::new(Folds::default());
            let pass = held_for(Call::Noticing, &folds, 1, "a");
            assert!(folds.writing(1).is_none(), "no question waits for it");
            let summary = held(&folds, 1, "a");
            let busy = folds.claim(1, Call::Noticing, "a", &|| true).err();
            assert_eq!(busy, Some(NotClaimed::Busy), "one pass a chat");
            end(&folds);
            assert!(pass.stop().is_cancelled() && summary.stop().is_cancelled());
            drop(pass);
            assert!(folds.writing(1).is_some(), "the summary is still there");
            drop(summary);
            assert!(folds.is_idle());
        }
    }
}
