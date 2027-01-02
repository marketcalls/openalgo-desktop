//! Images, videos and sound a connector made, kept on this computer and shown
//! in the chat (the web's `services/agent/media_*.py`, openalgo#2709 and
//! openalgo#2733).
//!
//! - [`found`]: what an answer carries, and which addresses it names.
//! - [`links`]: those addresses, for the Agent to choose from.
//! - [`fetch`]: fetching one from the internet, checked and bounded.
//! - [`file`] and [`store`]: where it is kept, and for how long.
//! - [`serving`]: how the chat's page gets it.
//!
//! The chat loads an item from OpenAlgo and never from the host it came from:
//! that host sees one plain request and no page, no cookie and no reader. The
//! connector toolkit (`tools::mcp::media`) is the only caller.

pub mod fetch;
pub mod file;
pub mod found;
pub mod links;
pub mod serving;
pub mod store;
#[cfg(test)]
mod tests;

use crate::state::AppState;
use fetch::{download, Reach};
use file::Part;
use found::{is_what_it_says, Found, Kind, Source};
use links::Links;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use std::time::{Duration, Instant};
use store::{Kept, New};
use tokio::sync::Semaphore;

const MB: u64 = 1024 * 1024;
/// How long one item may take, and the items of one answer together.
const ITEM_TIME: Duration = Duration::from_secs(45);
pub const ANSWER_TIME: Duration = Duration::from_secs(90);
/// Items fetched at the same time, of every chat.
const AT_ONCE: usize = 4;

/// The most bytes one item may have.
pub fn limit(kind: Kind) -> u64 {
    match kind {
        Kind::Video => 100 * MB,
        Kind::Image | Kind::Audio => 20 * MB,
    }
}

/// Why an item is not kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// It did not arrive.
    Unreachable,
    /// What arrived is not media of its kind.
    NotMedia,
    /// Its chat has [`store::MAX_PER_CHAT`].
    ChatFull,
    /// Every chat together has [`store::MAX_BYTES`].
    StoreFull,
}

/// An item that is not kept, with the reason for the log, which names no
/// address.
#[derive(Debug, PartialEq, Eq)]
pub enum NotKept {
    Not(Why, &'static str),
    /// Larger than this.
    TooLarge(u64),
}

impl NotKept {
    pub const fn unreachable(detail: &'static str) -> NotKept {
        NotKept::Not(Why::Unreachable, detail)
    }
}

/// An item as the chat shows it, in the stream and in the stored answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub kind: Kind,
    /// Its bytes, or the limit it went over.
    pub size: Result<u64, u64>,
    shown: Value,
}

impl Item {
    fn ready(chat: i64, kept: &Kept) -> Item {
        let kind = kept.media.kind;
        Item {
            kind,
            size: Ok(kept.bytes.max(0) as u64),
            shown: json!({
                "id": kept.id, "kind": kind.as_str(), "mime": kept.media.mime, "alt": kept.alt,
                "state": "ready", "url": format!("/agent/api/media/{}/{}", chat, kept.id),
                "bytes": kept.bytes,
            }),
        }
    }

    fn too_large(found: &Found, alt: &str, limit: u64) -> Item {
        let kind = found.media.kind;
        Item {
            kind,
            size: Err(limit),
            shown: json!({
                "id": file::new_id(), "kind": kind.as_str(), "mime": found.media.mime, "alt": alt,
                "state": "too_large", "url": "", "bytes": 0, "limit_bytes": limit,
            }),
        }
    }

    pub fn to_json(&self) -> Value {
        self.shown.clone()
    }
}

/// What became of one answer's media: what is shown, and why the others are
/// not.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Shown {
    pub items: Vec<Item>,
    pub refused: Vec<Why>,
}

/// The media of the chats.
pub struct Media {
    links: Links,
    fetching: Semaphore,
    #[cfg(test)]
    reach: parking_lot::RwLock<Option<Reach>>,
}

impl Default for Media {
    fn default() -> Media {
        Media {
            links: Links::default(),
            fetching: Semaphore::new(AT_ONCE),
            #[cfg(test)]
            reach: parking_lot::RwLock::new(None),
        }
    }
}

impl Media {
    pub fn links(&self) -> &Links {
        &self.links
    }

    fn reach(&self, app: &AppState) -> Reach {
        #[cfg(test)]
        if let Some(reach) = self.reach.read().clone() {
            return reach;
        }
        Reach::internet(app.agent.mcp().lookup())
    }

    /// Fetch from a test's own server.
    #[cfg(test)]
    pub fn reach_with(&self, reach: Reach) {
        *self.reach.write() = Some(reach);
    }

    /// A chat was deleted, its rows with it.
    pub fn forget_chat(&self, app: &AppState, chat: i64) {
        self.links.forget(chat);
        file::remove_folder(&file::folder(&app.data_dir, chat));
    }

    /// The account was reset, every row with it.
    pub fn forget_all(&self, app: &AppState) {
        self.links.clear();
        file::remove_folder(&file::root(&app.data_dir));
    }

    /// Keep what one answer carries, in its order, in `chat`. One the chat has
    /// already is shown again and not fetched.
    pub async fn keep(
        &self,
        app: &Arc<AppState>,
        chat: i64,
        found: &[Found],
        describe: impl Fn(Kind) -> String,
    ) -> Shown {
        let until = Instant::now() + ANSWER_TIME;
        let mut shown = Shown::default();
        for one in found {
            let alt = describe(one.media.kind);
            let left = until.saturating_duration_since(Instant::now());
            match self
                .keep_one(app, chat, one, &alt, left.min(ITEM_TIME))
                .await
            {
                Ok(kept) => shown.items.push(Item::ready(chat, &kept)),
                Err(NotKept::TooLarge(limit)) => {
                    shown.items.push(Item::too_large(one, &alt, limit));
                }
                Err(NotKept::Not(why, detail)) => {
                    let kind = one.media.kind.as_str();
                    tracing::warn!(
                        "A connector's {} is not shown in the chat: {}",
                        kind,
                        detail
                    );
                    shown.refused.push(why);
                }
            }
        }
        shown
    }

    async fn keep_one(
        &self,
        app: &Arc<AppState>,
        chat: i64,
        one: &Found,
        alt: &str,
        time: Duration,
    ) -> Result<Kept, NotKept> {
        let source = source(one);
        let asked = source.clone();
        let before = app.blocking(move |c| store::before(c, chat, &asked)).await;
        if let Some(kept) = settled(before)? {
            return Ok(kept);
        }
        let id = file::new_id();
        let limit = limit(one.media.kind);
        let mut part;
        let media = match &one.source {
            Source::Bytes(bytes) => {
                if bytes.len() as u64 > limit {
                    return Err(NotKept::TooLarge(limit));
                }
                if !is_what_it_says(bytes, one.media) {
                    return Err(NotKept::Not(Why::NotMedia, "other bytes than it says"));
                }
                part = Part::create(&app.data_dir, chat, &id).await?;
                part.write(bytes).await?;
                one.media
            }
            Source::Address(address) => {
                let began = Instant::now();
                let free = tokio::time::timeout(time, self.fetching.acquire()).await;
                let _free = free.map_err(|_| NotKept::unreachable("too many at once"))?;
                part = Part::create(&app.data_dir, chat, &id).await?;
                let left = time.saturating_sub(began.elapsed());
                let (reach, limits) = (self.reach(app), (limit, left));
                download(&reach, address, one.media, &mut part, limits).await?
            }
        };
        part.finish().await?;
        let new = New {
            id,
            chat,
            media,
            alt: alt.to_string(),
            source,
        };
        settled(app.blocking(move |c| store::add(c, new, part)).await)
    }
}

/// What an item came from, hashed: an address may carry a key in its query.
fn source(one: &Found) -> String {
    let of = |kind: &str, bytes: &[u8]| format!("{}:{}", kind, hex::encode(Sha256::digest(bytes)));
    match &one.source {
        Source::Address(address) => of("url", address.as_bytes()),
        Source::Bytes(bytes) => of("data", bytes),
    }
}

fn settled<T>(done: crate::error::Result<Result<T, Why>>) -> Result<T, NotKept> {
    match done {
        Ok(Ok(done)) => Ok(done),
        Ok(Err(why)) => Err(NotKept::Not(why, "no room, or its chat is gone")),
        Err(e) => {
            tracing::error!("An item of a chat could not be saved: {}", e);
            Err(NotKept::unreachable("it could not be saved"))
        }
    }
}
