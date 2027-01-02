//! The media addresses connectors answered with, for each chat (the web's
//! `media_links.py`). `show_media` shows one of these and nothing else: what
//! it is given has to be one of them, character for character, so an address
//! the model made up, or read anywhere else, is never fetched.
//!
//! Kept in memory: [`MAX_CHATS`] chats, [`MAX_PER_CHAT`] addresses each, for a
//! day. They go with their chat, and when the app signs out, locks, is reset
//! or quits. An answer that was under way then records nothing: it carries
//! the [`Links::generation`] it began in.

use super::found::Found;
use parking_lot::Mutex;
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

pub const MAX_PER_CHAT: usize = 64;
/// Fewer than the web's 512, which serves several people.
pub const MAX_CHATS: usize = 64;
const KEPT: Duration = Duration::from_secs(24 * 3600);

/// An address a connector named, and the description it is shown with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offered {
    pub found: Found,
    pub alt: String,
}

struct Chat {
    offered: VecDeque<Offered>,
    at: Instant,
}

#[derive(Default)]
struct Held {
    generation: u64,
    chats: HashMap<i64, Chat>,
}

#[derive(Default)]
pub struct Links(Mutex<Held>);

impl Links {
    /// Read before a connector is asked, for [`Links::record`].
    pub fn generation(&self) -> u64 {
        self.0.lock().generation
    }

    /// Add what an answer named. The newest stay, and one named again is
    /// among them with its newest description.
    pub fn record(&self, generation: u64, chat: i64, offered: Vec<Offered>, now: Instant) {
        if offered.is_empty() {
            return;
        }
        let mut held = self.0.lock();
        if held.generation != generation {
            return;
        }
        let chats = &mut held.chats;
        chats.retain(|_, c| now.saturating_duration_since(c.at) < KEPT);
        if !chats.contains_key(&chat) && chats.len() >= MAX_CHATS {
            let oldest = chats.iter().min_by_key(|(_, c)| c.at).map(|(id, _)| *id);
            if let Some(id) = oldest {
                chats.remove(&id);
            }
        }
        let of_chat = chats.entry(chat).or_insert_with(|| Chat {
            offered: VecDeque::new(),
            at: now,
        });
        of_chat.at = now;
        for one in offered {
            of_chat.offered.retain(|o| o.found != one.found);
            of_chat.offered.push_back(one);
        }
        let over = of_chat.offered.len().saturating_sub(MAX_PER_CHAT);
        of_chat.offered.drain(..over);
    }

    /// The address `written` in this chat, when a connector named exactly it.
    pub fn find(&self, chat: i64, written: &str, now: Instant) -> Option<Offered> {
        let held = self.0.lock();
        let chat = held.chats.get(&chat)?;
        if now.saturating_duration_since(chat.at) >= KEPT {
            return None;
        }
        let same = |o: &&Offered| o.found.address() == Some(written);
        chat.offered.iter().find(same).cloned()
    }

    pub fn forget(&self, chat: i64) {
        self.0.lock().chats.remove(&chat);
    }

    /// Forget every chat's: the app signs out, locks, is reset or quits.
    pub fn clear(&self) {
        let mut held = self.0.lock();
        held.generation += 1;
        held.chats.clear();
    }
}
