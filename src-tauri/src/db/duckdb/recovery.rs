//! A Historify file DuckDB refuses to open, and what can be done about it.
//!
//! Two cases are recovered from, each by moving files aside (they are never
//! deleted) and opening what is left; Historify holds only market data, its
//! watchlist and its schedules, so an empty store costs downloads, while an
//! app that does not open leaves positions unwatched:
//!
//! - a write-ahead log that cannot be replayed is renamed to
//!   `<db>.wal.unreplayable-<UTC time>`; the last checkpointed state opens;
//! - a damaged database file is renamed to `<db>.damaged-<UTC time>`, its
//!   log with it, and an empty store opens.
//!
//! Damage is read from DuckDB's own words for a file whose content is wrong
//! ([`DAMAGED`]), and on Windows also from where in the file it could not read
//! ([`read_past_the_end`]). Everything else is left to the caller with the file where
//! it was: a file in use, one this user may not read, a full disk, a file
//! from a newer DuckDB, or an error DuckDB calls internal.

use super::wal_path;
use crate::error::{AppError, Result};
use std::path::{Path, PathBuf};

/// Trader-facing text after an unreplayable WAL was moved aside.
pub const WAL_RECOVERED: &str = "OpenAlgo did not close cleanly last time, and some unsaved \
     Historify changes from that session could not be recovered. Historify has been reopened \
     with the data saved before then. Check your Historify watchlist and download any recent \
     data again if it is missing.";

/// The marker DuckDB puts in the error when replaying the WAL fails.
pub(super) const WAL_REPLAY_ERROR: &str = "Failure while replaying WAL file";

/// What DuckDB says of a file whose content is wrong: not its format, a
/// checksum that does not match, or shorter than it says it is.
const DAMAGED: &[&str] = &[
    "not a valid DuckDB database file",
    "orrupt database file",
    "Could not read enough bytes from file",
    "Could not read all bytes from file",
    "Failed to deserialize",
    "No more data remaining in MetadataReader",
];

/// What the store opened without.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lost {
    /// The changes since the last checkpoint.
    RecentChanges,
    /// Everything: the store opened empty.
    Everything,
}

/// A file moved aside at open, so the store could open without it.
#[derive(Debug, Clone, PartialEq)]
pub struct Recovery {
    pub lost: Lost,
    /// Where the file now lives (kept, never deleted).
    pub moved_to: PathBuf,
    /// DuckDB's reason for refusing it.
    pub reason: String,
}

impl Recovery {
    /// The Health page's alert type.
    pub fn alert_type(&self) -> &'static str {
        match self.lost {
            Lost::RecentChanges => "historify_wal_recovered",
            Lost::Everything => "historify_damaged",
        }
    }

    /// What the trader is told.
    pub fn message(&self) -> String {
        match self.lost {
            Lost::RecentChanges => WAL_RECOVERED.to_string(),
            Lost::Everything => format!(
                "The Historify database was damaged and could not be opened, so OpenAlgo set it \
                 aside and started Historify with an empty one. Your account, brokers, \
                 strategies and orders are not affected. The damaged file is kept in your data \
                 folder as {}. Add your symbols to the Historify watchlist, set up its schedules \
                 again and download the data you need.",
                self.moved_to
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
            ),
        }
    }
}

pub(super) fn is_wal_replay_error(e: &duckdb::Error) -> bool {
    e.to_string().contains(WAL_REPLAY_ERROR)
}

/// Whether opening the file at `path` failed because it is damaged.
pub(super) fn is_damaged(e: &AppError, path: &Path) -> bool {
    let AppError::DuckDb(e) = e else {
        return false;
    };
    let text = e.to_string();
    !text.contains(WAL_REPLAY_ERROR)
        && (DAMAGED.iter().any(|d| text.contains(d)) || read_past_the_end(&text, path))
}

/// Whether DuckDB on Windows was refused a read that starts at or after the
/// end of the file, which is then shorter than it says it is. The reason it
/// gives is Windows' own, in the language of the computer, and the same words
/// stand for a file in use or a failing disk; only the place tells them apart.
fn read_past_the_end(text: &str, path: &Path) -> bool {
    let asked = text
        .split_once("(error in ReadFile(location: ")
        .and_then(|(_, rest)| rest.split_once(','))
        .and_then(|(at, _)| at.trim().parse::<u64>().ok());
    match (asked, std::fs::metadata(path)) {
        (Some(at), Ok(file)) => file.is_file() && at >= file.len(),
        _ => false,
    }
}

/// Move the WAL of `path` aside, so the last checkpointed state can open.
pub(super) fn move_wal_aside(path: &Path, reason: String) -> Result<Recovery> {
    let wal = wal_path(path);
    let moved_to = free_name(&wal, "unreplayable");
    std::fs::rename(&wal, &moved_to)?;
    tracing::warn!(
        "Historify could not replay its write-ahead log after an unclean exit; moved it to {} \
         and opened the last checkpointed state. Reason: {}",
        moved_to.display(),
        reason
    );
    Ok(Recovery {
        lost: Lost::RecentChanges,
        moved_to,
        reason,
    })
}

/// Move the damaged file at `path` aside with its WAL, which keeps the name
/// DuckDB looks for beside the moved file. The WAL goes first: left alone
/// beside an empty store, it would be replayed into it.
pub(super) fn move_damaged_aside(path: &Path, reason: String) -> Result<Recovery> {
    let moved_to = free_name(path, "damaged");
    let (wal, wal_to) = (wal_path(path), wal_path(&moved_to));
    let has_wal = wal.exists();
    if has_wal {
        std::fs::rename(&wal, &wal_to)?;
    }
    if let Err(e) = std::fs::rename(path, &moved_to) {
        if has_wal {
            if let Err(back) = std::fs::rename(&wal_to, &wal) {
                tracing::error!("Could not put {} back: {}", wal.display(), back);
            }
        }
        return Err(e.into());
    }
    tracing::error!(
        "The Historify database is damaged; moved it to {} to open an empty one. Reason: {}",
        moved_to.display(),
        reason
    );
    Ok(Recovery {
        lost: Lost::Everything,
        moved_to,
        reason,
    })
}

/// Put the damaged file kept as `aside` back at `path` with its WAL, over
/// what the open that failed left there: an empty store holds nothing, and
/// its WAL would be replayed into the file put back.
pub(super) fn put_back(path: &Path, aside: &Path) {
    let (wal, wal_aside) = (wal_path(path), wal_path(aside));
    let back = || -> std::io::Result<()> {
        if wal.exists() {
            std::fs::remove_file(&wal)?;
        }
        std::fs::rename(aside, path)?;
        if wal_aside.exists() {
            std::fs::rename(&wal_aside, &wal)?;
        }
        Ok(())
    };
    match back() {
        Ok(()) => tracing::warn!(
            "No empty Historify store could be opened; the damaged file is back at {}",
            path.display()
        ),
        Err(e) => tracing::error!(
            "No empty Historify store could be opened, and the damaged file stays at {}: {}",
            aside.display(),
            e
        ),
    }
}

/// `<file>.<why>-<UTC time>`, a name no earlier recovery used.
fn free_name(file: &Path, why: &str) -> PathBuf {
    let stamp = chrono::Utc::now().format("%Y%m%d-%H%M%S");
    let base = format!("{}.{}-{}", file.display(), why, stamp);
    let mut candidate = PathBuf::from(&base);
    let mut n = 1;
    while candidate.exists() {
        candidate = PathBuf::from(format!("{}-{}", base, n));
        n += 1;
    }
    candidate
}

#[cfg(test)]
mod tests;
