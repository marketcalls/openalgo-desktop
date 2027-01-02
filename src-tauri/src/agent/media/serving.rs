//! One kept item on its way to the page (the web's
//! `blueprints/agent_media.py`): only to the trader whose chat it is in, and
//! in parts where the player asks for one, which is how a video seeks. A chat
//! app gets it whole ([`Sending::whole`]).

use super::store::{self, Kept};
use crate::agent::conversations::store::get_conversation;
use crate::error::Result;
use crate::state::AppState;
use axum::body::{Body, Bytes};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use tokio::io::AsyncReadExt;

/// Read from the disk at a time.
const CHUNK: u64 = 64 * 1024;

/// Which bytes of a file a request wants.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wanted {
    Whole,
    /// From the first, this many.
    Part(u64, u64),
    /// A part the file does not have.
    Beyond,
}

/// What a `Range` header asks of a file of `size` bytes. One that asks for
/// several parts, or cannot be read, gets the whole file.
pub fn wanted(range: Option<&str>, size: u64) -> Wanted {
    let parts = range.and_then(|r| r.trim().strip_prefix("bytes="));
    let Some((from, to)) = parts.and_then(|p| p.trim().split_once('-')) else {
        return Wanted::Whole;
    };
    let last = size.saturating_sub(1);
    let (first, last) = match (from.parse::<u64>(), to.parse::<u64>()) {
        (Ok(first), Ok(to)) if first <= to => (first, to.min(last)),
        (Ok(first), Err(_)) if to.is_empty() => (first, last),
        (Err(_), Ok(0)) if from.is_empty() => return Wanted::Beyond,
        (Err(_), Ok(ending)) if from.is_empty() => (size.saturating_sub(ending), last),
        _ => return Wanted::Whole,
    };
    match first < size {
        true => Wanted::Part(first, last - first + 1),
        false => Wanted::Beyond,
    }
}

/// An item ready to be sent.
pub struct Sending {
    pub kept: Kept,
    /// The bytes the file has.
    pub size: u64,
    pub wanted: Wanted,
    file: File,
}

impl Sending {
    /// All of it, where that is at most `most` bytes; none when it has more.
    /// Blocking.
    pub fn whole(self, most: u64) -> std::io::Result<Option<Vec<u8>>> {
        if self.size > most {
            return Ok(None);
        }
        let mut bytes = Vec::with_capacity(self.size as usize);
        // No further than its size was: a file does not grow while it is read.
        self.file.take(self.size).read_to_end(&mut bytes)?;
        Ok(Some(bytes))
    }

    pub fn body(self) -> Body {
        let left = match self.wanted {
            Wanted::Whole => self.size,
            Wanted::Part(_, many) => many,
            Wanted::Beyond => 0,
        };
        let file = tokio::fs::File::from_std(self.file);
        let chunks = futures_util::stream::unfold((file, left), |(mut file, left)| async move {
            let mut chunk = vec![0; left.min(CHUNK) as usize];
            match file.read(&mut chunk).await {
                Ok(0) => None,
                Ok(read) => {
                    chunk.truncate(read);
                    Some((Ok(Bytes::from(chunk)), (file, left - read as u64)))
                }
                Err(e) => Some((Err(e), (file, 0))),
            }
        });
        Body::from_stream(chunks)
    }
}

/// The item `id` of a chat of `user`'s, open at the part that is wanted; none
/// for another's chat, exactly as for one that is not there. Blocking.
pub fn open(
    app: &AppState,
    user: &str,
    chat: i64,
    id: &str,
    range: Option<&str>,
) -> Result<Option<Sending>> {
    let conn = app.sqlite.conn()?;
    if get_conversation(&conn, chat, user)?.is_none() {
        return Ok(None);
    }
    let Some(kept) = store::find(&conn, chat, id)? else {
        return Ok(None);
    };
    drop(conn);
    let mut file = match File::open(kept.path(&app.data_dir, chat)) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let size = file.metadata()?.len();
    let wanted = wanted(range, size);
    if let Wanted::Part(first, _) = wanted {
        file.seek(SeekFrom::Start(first))?;
    }
    Ok(Some(Sending {
        kept,
        size,
        wanted,
        file,
    }))
}
