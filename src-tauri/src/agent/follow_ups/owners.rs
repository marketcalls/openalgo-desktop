//! Which browser session sent each waiting message. In memory only: after a
//! sign-out, a lock, the daily boundary or a restart nobody has sent them,
//! so none starts by itself; the trader sends it again.

use parking_lot::Mutex;
use std::collections::HashMap;

/// Chats share a few locks for their starts: bounded, with nothing to evict.
const START_LOCKS: usize = 16;

/// Chat, then message, to the session that sent it. Bounded by the waiting
/// list itself: an entry goes with its message, its chat or its session.
#[derive(Debug, Default)]
pub struct Owners {
    senders: Mutex<HashMap<i64, HashMap<i64, String>>>,
    starts: [tokio::sync::Mutex<()>; START_LOCKS],
}

impl Owners {
    /// Held while a chat's next question is chosen and started, so that two
    /// that look at once ask its messages in their order.
    pub async fn one_start(&self, conversation: i64) -> tokio::sync::MutexGuard<'_, ()> {
        let lock = usize::try_from(conversation.rem_euclid(START_LOCKS as i64)).unwrap_or(0);
        self.starts[lock].lock().await
    }

    /// `session` sends these messages.
    pub fn own(&self, conversation: i64, ids: &[i64], session: &str) {
        let mut chats = self.senders.lock();
        let chat = chats.entry(conversation).or_default();
        for id in ids {
            chat.insert(*id, session.to_string());
        }
    }

    /// Who sent each message of a chat, where anybody has.
    pub fn of(&self, conversation: i64) -> HashMap<i64, String> {
        self.senders
            .lock()
            .get(&conversation)
            .cloned()
            .unwrap_or_default()
    }

    /// Take the right to start these messages: one caller gets it, once.
    /// False when another has taken it, or their session has ended.
    pub fn take(&self, conversation: i64, ids: &[i64], session: &str) -> bool {
        let mut chats = self.senders.lock();
        let Some(chat) = chats.get_mut(&conversation) else {
            return false;
        };
        if !ids
            .iter()
            .all(|id| chat.get(id).is_some_and(|s| s == session))
        {
            return false;
        }
        chat.retain(|id, _| !ids.contains(id));
        if chat.is_empty() {
            chats.remove(&conversation);
        }
        true
    }

    /// These messages are gone.
    pub fn forget(&self, conversation: i64, ids: &[i64]) {
        let mut chats = self.senders.lock();
        if let Some(chat) = chats.get_mut(&conversation) {
            chat.retain(|id, _| !ids.contains(id));
            if chat.is_empty() {
                chats.remove(&conversation);
            }
        }
    }

    pub fn forget_chat(&self, conversation: i64) {
        self.senders.lock().remove(&conversation);
    }

    /// Browser sessions ended: what they sent starts no more by itself.
    pub fn sessions_ended(&self, ended: &[String]) {
        self.senders.lock().retain(|_, chat| {
            chat.retain(|_, session| !ended.contains(session));
            !chat.is_empty()
        });
    }

    /// How many messages have a sender.
    #[cfg(test)]
    pub fn count(&self) -> usize {
        self.senders.lock().values().map(HashMap::len).sum()
    }
}
