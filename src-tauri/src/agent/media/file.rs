//! The files of kept media: `<data folder>/agent_media/<chat>/<id>.<ending>`,
//! for the owner of the data folder only. Every path is built from a chat's
//! number and an id OpenAlgo made ([`is_id`]), never from a name a request or
//! an answer sends.

use super::NotKept;
use crate::security::fsperm::ensure_private_dir;
use parking_lot::Mutex;
use std::path::{Path, PathBuf};
use tokio::io::AsyncWriteExt;

const FOLDER: &str = "agent_media";
/// A file still being written.
const PART: &str = "part";
const ID_CHARS: usize = 22;

/// Held while a chat's folder gets its first file, and while an empty one is
/// removed: the start's tidying runs beside the first answers.
static FOLDERS: Mutex<()> = Mutex::new(());

/// Every chat's media.
pub fn root(data_dir: &Path) -> PathBuf {
    data_dir.join(FOLDER)
}

pub fn folder(data_dir: &Path, chat: i64) -> PathBuf {
    root(data_dir).join(chat.to_string())
}

/// An id as OpenAlgo makes them: 128 random bits in base64url.
pub fn is_id(id: &str) -> bool {
    let of_ours = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
    id.len() == ID_CHARS && id.chars().all(of_ours)
}

pub fn new_id() -> String {
    let id = crate::agent::chatgpt::oauth::random_text(16);
    id.expose().to_string()
}

pub fn path(data_dir: &Path, chat: i64, id: &str, ending: &str) -> PathBuf {
    folder(data_dir, chat).join(format!("{}.{}", id, ending))
}

fn not_written(e: std::io::Error) -> NotKept {
    tracing::error!("An item of a chat could not be written: {}", e.kind());
    NotKept::unreachable("it could not be written")
}

/// A file being written. Dropped before [`Part::keep`], it is removed: the
/// trader stopped the answer, or the file is not what it should be.
pub struct Part {
    path: PathBuf,
    file: tokio::fs::File,
    size: u64,
    kept: bool,
}

impl Part {
    /// A new one for the item `id` of a chat.
    pub async fn create(data_dir: &Path, chat: i64, id: &str) -> Result<Part, NotKept> {
        let (top, folder) = (root(data_dir), folder(data_dir, chat));
        let path = path(data_dir, chat, id, PART);
        let made = path.clone();
        let opened = tokio::task::spawn_blocking(move || {
            let _held = FOLDERS.lock();
            ensure_private_dir(&top)?;
            ensure_private_dir(&folder)?;
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            options.open(made)
        });
        let file = opened
            .await
            .unwrap_or_else(|e| Err(std::io::Error::other(e)))
            .map_err(not_written)?;
        Ok(Part {
            path,
            file: tokio::fs::File::from_std(file),
            size: 0,
            kept: false,
        })
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    pub async fn write(&mut self, bytes: &[u8]) -> Result<(), NotKept> {
        self.file.write_all(bytes).await.map_err(not_written)?;
        self.size += bytes.len() as u64;
        Ok(())
    }

    /// Everything written is on the disk.
    pub async fn finish(&mut self) -> Result<(), NotKept> {
        self.file.flush().await.map_err(not_written)?;
        self.file.sync_all().await.map_err(not_written)
    }

    /// It is whole and wanted: give it its name, and keep it. Blocking.
    pub fn keep(mut self, ending: &str) -> std::io::Result<PathBuf> {
        let to = self.path.with_extension(ending);
        std::fs::rename(&self.path, &to)?;
        self.kept = true;
        Ok(to)
    }
}

impl Drop for Part {
    fn drop(&mut self) {
        if !self.kept {
            remove(&self.path);
        }
    }
}

/// Remove a file that is not wanted. One that cannot be removed now (Windows,
/// while it is open) goes at the next start ([`super::store::sweep`]).
pub fn remove(path: &Path) {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            tracing::warn!("An item of a chat could not be removed: {}", e.kind());
        }
        _ => {}
    }
}

/// Remove a chat's folder when nothing is left in it.
pub fn remove_empty(folder: &Path) {
    let _held = FOLDERS.lock();
    let _ = std::fs::remove_dir(folder);
}

/// Remove a folder with what is in it.
pub fn remove_folder(path: &Path) {
    match std::fs::remove_dir_all(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            tracing::warn!("The media of a chat could not be removed: {}", e.kind());
        }
        _ => {}
    }
}
