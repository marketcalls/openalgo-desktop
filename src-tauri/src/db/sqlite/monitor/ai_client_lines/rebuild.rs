//! Writing `logs.db` anew, once, so that nothing of a line removed earlier is
//! left in it.
//!
//! The daily clean-up removes old lines without writing over them, so their
//! bytes stay where they were: in places that are free, and in the unused part
//! of a page that another table has taken since. Only `VACUUM` reaches all of
//! them. Every table of the file has an `INTEGER PRIMARY KEY`, so each row
//! keeps its id.
//!
//! It happens while the app starts, as it holds every writer of the file up:
//! later, lines of the order log would be lost meanwhile. It is done only
//! after the write-ahead log is emptied too, which holds the pages from before.
//!
//! - It does not begin for a file over [`LARGEST`], nor without the room it
//!   needs. A later start looks again, which costs nothing.
//! - It begins at most [`TRIES`] times, each counted before it begins, so one
//!   that the app was closed in counts too. What is left after the last are
//!   bytes of removed lines in a file that only this account can read.

use crate::db::sqlite::disk_room;
use crate::db::sqlite::write_transaction;
use crate::error::Result;
use rusqlite::Connection;
use std::path::Path;
use std::time::{Duration, Instant};

/// The largest file that is rebuilt, in bytes. The trader has no window until
/// it is done: 500 MB took 15 to 18 seconds on a laptop with an SSD.
const LARGEST: u64 = 1_000_000_000;
/// How often it begins at most.
const TRIES: usize = 3;
/// Names a beginning in `migrations`, with its number after it.
const BEGUN: &str = "182_rebuild_begun_";

const MB: u64 = 1_000_000;

/// The room on the disk in bytes, none where it cannot be read.
#[derive(Debug, Clone, Copy)]
pub struct Room {
    /// Beside the file, where its write-ahead log grows to its size.
    pub beside: Option<u64>,
    /// Where SQLite writes the new file first.
    pub temp: Option<u64>,
}

impl Room {
    fn around(file: &Path) -> Room {
        Room {
            beside: file.parent().and_then(disk_room::free),
            temp: disk_room::temp_folder().and_then(|folder| disk_room::free(&folder)),
        }
    }

    /// Whether a file of `size` can be written again. Both places may be on one
    /// disk, which then has to hold both.
    fn holds(self, size: u64) -> bool {
        let once = size.saturating_add(size / 4);
        self.beside.is_some_and(|free| free >= once * 2)
            && self.temp.is_some_and(|free| free >= once)
    }
}

/// What a rebuild may take.
pub struct Limits<'a> {
    pub largest: u64,
    /// Asked only when one is about to begin.
    pub room: Box<dyn Fn() -> Room + 'a>,
}

impl<'a> Limits<'a> {
    pub fn of(file: &'a Path) -> Limits<'a> {
        Limits {
            largest: LARGEST,
            room: Box::new(move || Room::around(file)),
        }
    }
}

/// What became of the rebuild at this start.
#[derive(Debug)]
pub enum Rebuild {
    Done(Duration),
    /// The file has this many bytes, more than is rebuilt.
    TooLarge(u64),
    /// There is no room for a file of this many bytes, or it is not known.
    NoRoom(u64),
    /// It did not come to its end, and why; it is tried again.
    Failed(String),
    /// It began as often as it may, and is not tried again.
    GivenUp,
}

impl Rebuild {
    /// One line in the log.
    pub fn say(&self) {
        match self {
            Rebuild::Done(took) => {
                tracing::info!("logs.db was rebuilt in {:.1} seconds", took.as_secs_f64());
            }
            Rebuild::TooLarge(size) => tracing::warn!(
                "logs.db is too large to be rebuilt ({} MB, at most {} MB), so parts of log lines removed earlier may still be in it. A later start looks at its size again.",
                size / MB,
                LARGEST / MB
            ),
            Rebuild::NoRoom(size) => tracing::warn!(
                "logs.db ({} MB) was not rebuilt, so parts of log lines removed earlier may still be in it: there is too little free space beside it or in the folder for temporary files. The next start looks again.",
                size / MB
            ),
            Rebuild::Failed(why) => tracing::warn!(
                "logs.db was not rebuilt, so parts of log lines removed earlier may still be in it. The next start tries again: {}",
                why
            ),
            Rebuild::GivenUp => tracing::warn!(
                "logs.db could not be rebuilt in {} starts and is left as it is. Parts of log lines removed earlier may still be in it; only your account on this computer can read the file.",
                TRIES
            ),
        }
    }
}

/// Rebuild the file, unless that was `done` before or is not to begin.
pub fn once(conn: &Connection, done: &str, limits: &Limits<'_>) -> Result<Rebuild> {
    let begun = begun(conn)?;
    if begun >= TRIES {
        return give_up(conn, done);
    }
    let size = size(conn)?;
    if size > limits.largest {
        return Ok(Rebuild::TooLarge(size));
    }
    if !(limits.room)().holds(size) {
        return Ok(Rebuild::NoRoom(size));
    }
    let name = format!("{}{}", BEGUN, begun + 1);
    conn.execute("INSERT INTO migrations (name) VALUES (?1)", [name])?;
    tracing::info!("Rebuilding logs.db once: this start takes longer");
    let since = Instant::now();
    match write_anew(conn) {
        Ok(()) => {
            finish(conn, done)?;
            Ok(Rebuild::Done(since.elapsed()))
        }
        Err(_) if begun + 1 == TRIES => give_up(conn, done),
        Err(why) => Ok(Rebuild::Failed(why)),
    }
}

fn write_anew(conn: &Connection) -> std::result::Result<(), String> {
    conn.execute_batch("VACUUM").map_err(|e| e.to_string())?;
    // It answers that the file is in use in a column, not as an error.
    let in_use = conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| {
        r.get::<_, bool>(0)
    });
    match in_use {
        Ok(false) => Ok(()),
        Ok(true) => Err("the file is in use".into()),
        Err(e) => Err(e.to_string()),
    }
}

/// How often it has begun.
fn begun(conn: &Connection) -> Result<usize> {
    let sql = "SELECT COUNT(*) FROM migrations WHERE substr(name, 1, length(?1)) = ?1";
    Ok(conn.query_row(sql, [BEGUN], |r| r.get(0))?)
}

/// The bytes of the file, with what is in its write-ahead log.
fn size(conn: &Connection) -> Result<u64> {
    let read = |pragma: &str| conn.query_row(pragma, [], |r| r.get::<_, u64>(0));
    Ok(read("PRAGMA page_count")?.saturating_mul(read("PRAGMA page_size")?))
}

fn finish(conn: &Connection, done: &str) -> Result<()> {
    let tx = write_transaction(conn)?;
    tx.execute(
        "DELETE FROM migrations WHERE substr(name, 1, length(?1)) = ?1",
        [BEGUN],
    )?;
    tx.execute("INSERT INTO migrations (name) VALUES (?1)", [done])?;
    tx.commit()?;
    Ok(())
}

/// Count it as done, with its beginnings left there to tell that it was not.
fn give_up(conn: &Connection, done: &str) -> Result<Rebuild> {
    conn.execute("INSERT INTO migrations (name) VALUES (?1)", [done])?;
    Ok(Rebuild::GivenUp)
}
