//! The images, videos and sound of an answer on their way to the app its words
//! went to (the web's `chat_bridge.send_media`, openalgo#2709): files a
//! connector made and the answer's chat keeps ([`crate::agent::media`]).
//!
//! SECURITY: an id from a frame reaches only a file of the answer's own chat,
//! and that chat only as the trader's who asked. An address is never sent and
//! never opened, whoever names it. A file goes where the words of the answer
//! go and no longer than they may ([`Still`]).

use super::Turn;
use crate::agent::chat_apps::messenger::{self, laid_out, largest_file, Attached, Out, Still};
use crate::agent::contract::frames::WireId;
use crate::agent::conversations::store::get_conversation;
use crate::agent::leaving::masked;
use crate::agent::media::found::Kind;
use crate::agent::media::serving;
use crate::agent::media::store::Kept;
use crate::error::Result as Stored;
use crate::messaging::channels::ChannelName;
use crate::state::AppState;
use async_trait::async_trait;
use serde_json::Value;
use std::sync::Arc;

/// The most files of one answer that are sent.
const MOST: usize = 4;
const NOT_SENT: &str =
    "Some images or videos from this answer could not be sent here. They are in \
     the chat in OpenAlgo.";
const MORE: &str = "More images or videos from this answer are in the chat in OpenAlgo.";

fn too_large(app: ChannelName, kind: Kind) -> String {
    format!(
        "This {} is larger than the {} MB that can be sent to {}. It is in the chat in OpenAlgo.",
        kind.noun(),
        largest_file(app) / (1024 * 1024),
        app.label()
    )
}

/// The kept files an answer shows: their chat, and their ids in its order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Files {
    chat: Option<i64>,
    ids: Vec<String>,
}

impl Files {
    pub(super) fn are_of(&mut self, chat: &WireId) {
        if let WireId::Number(chat) = chat {
            self.chat = Some(*chat);
        }
    }

    /// Add those of a frame that were kept. One more than is sent says that
    /// there are more.
    pub(super) fn add(&mut self, items: &[Value]) {
        let kept = items.iter().filter(|item| item["state"] == "ready");
        for id in kept.filter_map(|item| item["id"].as_str()) {
            if self.ids.len() <= MOST && !self.ids.iter().any(|known| known == id) {
                self.ids.push(id.to_string());
            }
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }
}

/// What became of a file.
enum Went {
    Sent,
    TooLarge(Kind),
    Not,
    /// The chat is not there any more, or not for this app.
    Gone,
}

/// The chat whose files go to an app, and the answer they belong to.
struct FromChat<'a> {
    turn: &'a Turn,
    app: &'a Arc<AppState>,
    chat: i64,
}

#[async_trait]
impl Still for FromChat<'_> {
    async fn goes(&self) -> bool {
        if !self.turn.goes_on(self.app).await {
            return false;
        }
        // The trader stopped the app's bot, or disconnected it.
        if messenger::to(self.app, &self.turn.account).await.is_none() {
            return false;
        }
        let (chat, user) = (self.chat, self.turn.user.clone());
        let there = move |ctx: &AppState| {
            let conn = ctx.sqlite.conn()?;
            Ok(get_conversation(&conn, chat, &user)?.is_some())
        };
        self.app.blocking(there).await.unwrap_or(false)
    }
}

/// A kept file, what may be said of it, and its bytes unless an app takes
/// fewer.
type Read = (Kept, String, Option<Vec<u8>>);

/// The file `id` of a chat of `user`'s, its bytes where they are at most
/// `most`. Blocking.
fn read(ctx: &AppState, user: &str, chat: i64, id: &str, most: u64) -> Stored<Option<Read>> {
    let Some(opened) = serving::open(ctx, user, chat, id, None)? else {
        return Ok(None);
    };
    let kept = opened.kept.clone();
    let said = masked(ctx, &kept.alt);
    Ok(Some((kept, said, opened.whole(most)?)))
}

impl FromChat<'_> {
    async fn send(&self, id: &str) -> Went {
        let to = self.turn.account.app;
        // One at a time, whichever app it goes to: it is in memory as a whole.
        let _alone = self.app.agent.chat_apps().files.lock().await;
        if !self.goes().await {
            return Went::Gone;
        }
        let (user, chat, id) = (self.turn.user.clone(), self.chat, id.to_string());
        let most = largest_file(to);
        let found = self
            .app
            .blocking(move |ctx| read(ctx, &user, chat, &id, most));
        match found.await {
            Ok(Some((kept, _, None))) => return Went::TooLarge(kept.media.kind),
            Ok(Some((kept, said, Some(bytes)))) => {
                let file = Attached {
                    name: kept.name(),
                    media: kept.media,
                    bytes: bytes.into(),
                    caption: laid_out(to, &said).into_iter().next().unwrap_or_default(),
                };
                let what = Out::File {
                    file: &file,
                    still: self,
                };
                if self.turn.deliver(self.app, &what).await {
                    return Went::Sent;
                }
            }
            Ok(None) => tracing::warn!("A file of an agent's answer is not there any more"),
            Err(e) => tracing::error!("A file of an agent's answer could not be read: {}", e),
        }
        match self.goes().await {
            true => Went::Not,
            false => Went::Gone,
        }
    }
}

impl Turn {
    /// Send the files of an answer, after its words, and say of those that are
    /// not sent where they are.
    pub(super) async fn send_files(&self, app: &Arc<AppState>, files: &Files) {
        let Some(chat) = files.chat else {
            return;
        };
        let from = FromChat {
            turn: self,
            app,
            chat,
        };
        let mut all = true;
        for id in files.ids.iter().take(MOST) {
            match from.send(id).await {
                Went::Sent => {}
                Went::TooLarge(kind) => {
                    self.send(app, &too_large(self.account.app, kind)).await;
                }
                Went::Not => all = false,
                Went::Gone => return,
            }
        }
        if !all {
            self.send(app, NOT_SENT).await;
        }
        if files.ids.len() > MOST {
            self.send(app, MORE).await;
        }
    }
}

#[cfg(test)]
mod tests;
