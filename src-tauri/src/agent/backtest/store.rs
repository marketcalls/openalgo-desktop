//! Every backtest that finished, kept in the data folder: a trader's newest
//! [`KEEP`], and of those only the newest that fit in [`KEEP_BYTES`] (the web's
//! `services/agent/backtest/store.py`).
//!
//! A run is a folder `agent_backtests/<owner>/<run id>/` with the strategy as it
//! ran, what it was asked, what its page draws and its trades. `<owner>` is a
//! digest of the trader's name, so a run is found only under the name of whoever
//! ran it: another's run id reads as a missing one. A run id sorts by the time it
//! was made, so the oldest are the first names.
//!
//! A run is written into a folder of its own and renamed into place once whole,
//! so a reader never sees half of one. There is no table beside the files, so
//! nothing can name a run that is gone; an account reset and a fresh start remove
//! them all ([`Runs::forget_all`]), and a run that began before is not kept after.

use crate::security::fsperm::{ensure_private_dir, write_private_file};
use chrono::{DateTime, Utc};
use chrono_tz::Asia::Kolkata;
use parking_lot::Mutex;
use sha2::{Digest, Sha256};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// The folder in the data folder.
pub const FOLDER: &str = "agent_backtests";
pub const KEEP: usize = 200;
pub const KEEP_BYTES: u64 = 500 * 1024 * 1024;
/// The largest trades file that is kept (the web's `KEPT_OUTPUTS`).
pub const TRADES_BYTES: usize = 8_000_000;

const STAGING: &str = ".new-";
/// A half-written run older than this was left by a crash.
const STALE: Duration = Duration::from_secs(3600);

/// The files of one run.
const STRATEGY: &str = "strategy.oscript";
const SETTINGS: &str = "settings.json";
pub const RESULT: &str = "result.json";
pub const TRADES: &str = "trades.csv";

/// What is kept of one run.
pub struct Kept<'a> {
    pub code: &'a str,
    /// What it was asked, as JSON.
    pub settings: &'a [u8],
    /// What its page draws, as JSON.
    pub result: &'a [u8],
    pub trades: &'a [u8],
}

/// The newest id given, so that the next sorts after it.
static LAST: Mutex<i64> = Mutex::new(0);

/// A run id that sorts by when it was made, each at least a microsecond after
/// the one before.
fn new_id(now: DateTime<Utc>) -> String {
    use rand::Rng;
    let micros = {
        let mut last = LAST.lock();
        *last = now.timestamp_micros().max(*last + 1);
        *last
    };
    let at = DateTime::from_timestamp_micros(micros).unwrap_or(now);
    format!(
        "{}-{:06x}",
        at.with_timezone(&Kolkata).format("%Y%m%d-%H%M%S-%6f"),
        rand::rngs::OsRng.gen_range(0..1 << 24)
    )
}

/// Whether `id` is one [`new_id`] makes: `20270102-101500-000001-a1b2c3`.
fn is_id(id: &str) -> bool {
    let parts: Vec<&str> = id.split('-').collect();
    let digits = |part: &str, n: usize| part.len() == n && part.bytes().all(|b| b.is_ascii_digit());
    let hex = |part: &str| {
        part.len() == 6 && part.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    };
    match parts.as_slice() {
        [day, time, micros, random] => {
            digits(day, 8) && digits(time, 6) && digits(micros, 6) && hex(random)
        }
        _ => false,
    }
}

fn root(data_dir: &Path) -> PathBuf {
    data_dir.join(FOLDER)
}

fn of_owner(data_dir: &Path, user: &str) -> PathBuf {
    let digest = hex::encode(Sha256::digest(user.as_bytes()));
    root(data_dir).join(&digest[..32])
}

/// The kept runs of the app. Its lock holds while one is written and while all
/// are removed, so neither sees half of the other.
#[derive(Default)]
pub struct Runs {
    /// How often everything was removed.
    erased: Mutex<u64>,
}

impl Runs {
    /// How often everything was removed until now, for [`Runs::keep`].
    pub fn erased(&self) -> u64 {
        *self.erased.lock()
    }

    /// Keep one run that began when [`Runs::erased`] was `since`, and remove the
    /// trader's oldest past either limit. Answers its id.
    pub fn keep(
        &self,
        data_dir: &Path,
        user: &str,
        now: DateTime<Utc>,
        run: &Kept,
        since: u64,
    ) -> io::Result<String> {
        let erased = self.erased.lock();
        if *erased != since {
            return Err(io::Error::other("the kept runs were removed meanwhile"));
        }
        save_within(data_dir, user, now, run, KEEP_BYTES)
    }

    /// Remove every run of every trader: the account was reset or started fresh.
    pub fn forget_all(&self, data_dir: &Path) {
        let mut erased = self.erased.lock();
        *erased += 1;
        discard(&root(data_dir));
    }
}

fn save_within(
    data_dir: &Path,
    user: &str,
    now: DateTime<Utc>,
    run: &Kept,
    most: u64,
) -> io::Result<String> {
    let owner = of_owner(data_dir, user);
    ensure_private_dir(&root(data_dir))?;
    ensure_private_dir(&owner)?;
    let id = new_id(now);
    let staging = owner.join(format!("{}{}", STAGING, id));
    let written = write(&staging, run).and_then(|()| std::fs::rename(&staging, owner.join(&id)));
    if let Err(e) = written {
        discard(&staging);
        return Err(e);
    }
    prune(&owner, most);
    Ok(id)
}

fn write(staging: &Path, run: &Kept) -> io::Result<()> {
    ensure_private_dir(staging)?;
    write_private_file(&staging.join(STRATEGY), run.code.as_bytes())?;
    write_private_file(&staging.join(SETTINGS), run.settings)?;
    write_private_file(&staging.join(RESULT), run.result)?;
    if run.trades.len() <= TRADES_BYTES {
        write_private_file(&staging.join(TRADES), run.trades)
    } else {
        tracing::warn!("The trades of a backtest were not kept: they are too large");
        Ok(())
    }
}

/// Remove a folder of this store; one that is gone is what was wanted.
fn discard(folder: &Path) {
    match std::fs::remove_dir_all(folder) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => {
            tracing::warn!("A kept backtest could not be removed: {}", e);
        }
        _ => {}
    }
}

fn names(folder: &Path) -> Vec<String> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    entries
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect()
}

/// A trader's runs, oldest first.
fn runs(owner: &Path) -> Vec<String> {
    let mut ids: Vec<String> = names(owner)
        .into_iter()
        .filter(|name| is_id(name))
        .collect();
    ids.sort();
    ids
}

fn size(folder: &Path) -> u64 {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    entries
        .filter_map(|entry| entry.metadata().ok())
        .filter(std::fs::Metadata::is_file)
        .map(|file| file.len())
        .sum()
}

/// Remove the oldest runs past either limit, and what a crash left half-written.
/// The newest always stays, whatever its size.
fn prune(owner: &Path, most: u64) {
    let mut total = 0u64;
    for (age, id) in runs(owner).iter().rev().enumerate() {
        let folder = owner.join(id);
        total = total.saturating_add(size(&folder));
        if age >= KEEP || (age > 0 && total > most) {
            discard(&folder);
        }
    }
    let now = SystemTime::now();
    for name in names(owner).iter().filter(|name| name.starts_with(STAGING)) {
        let folder = owner.join(name);
        let made = folder.metadata().and_then(|found| found.modified());
        let age = made.ok().and_then(|at| now.duration_since(at).ok());
        if age.is_some_and(|age| age > STALE) {
            discard(&folder);
        }
    }
}

/// One file ([`RESULT`] or [`TRADES`]) of the trader's own run; nothing when it
/// is not theirs or not there.
pub fn read(data_dir: &Path, user: &str, id: &str, file: &str) -> io::Result<Option<Vec<u8>>> {
    if !is_id(id) {
        return Ok(None);
    }
    let path = of_owner(data_dir, user).join(id).join(file);
    // Not through a link somebody put there.
    match std::fs::symlink_metadata(&path) {
        Ok(found) if found.is_file() => std::fs::read(path).map(Some),
        Ok(_) => Ok(None),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn at(second: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2027, 1, 2, 4, 45, second).unwrap()
    }

    fn a_run(trades: &[u8]) -> Kept<'_> {
        Kept {
            code: "version 1",
            settings: b"{}",
            result: b"{\"run\": 1}",
            trades,
        }
    }

    fn keep(dir: &Path, user: &str, second: u32, trades: &[u8], most: u64) -> String {
        save_within(dir, user, at(second), &a_run(trades), most).unwrap()
    }

    #[test]
    fn a_run_is_found_only_by_whoever_ran_it() {
        let dir = tempfile::tempdir().unwrap();
        let id = keep(dir.path(), "asha", 0, b"a,b\r\n", KEEP_BYTES);
        let of = |user: &str, id: &str, file: &str| read(dir.path(), user, id, file).unwrap();
        assert_eq!(of("asha", &id, TRADES).unwrap(), b"a,b\r\n");
        assert_eq!(of("asha", &id, RESULT).unwrap(), b"{\"run\": 1}");
        assert_eq!(of("ravi", &id, RESULT), None);
        assert!(id.starts_with("20270102-101500-"), "{}", id);
    }

    #[test]
    fn nothing_but_a_run_id_reaches_a_path() {
        let dir = tempfile::tempdir().unwrap();
        let id = keep(dir.path(), "asha", 0, b"", KEEP_BYTES);
        for no in [
            "..",
            "../x",
            "",
            ".new-20270102-101500-000000-a1b2c3",
            "20270102-101500-000000-A1B2C3",
            "20270102-101500-000000-a1b2c3/..",
            "20270102-101500-000000",
        ] {
            assert!(!is_id(no), "{}", no);
        }
        assert!(is_id(&id));
        assert_eq!(read(dir.path(), "asha", "..", RESULT).unwrap(), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_in_a_runs_place_is_not_read_and_nobody_else_can_read_a_run() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let id = keep(dir.path(), "asha", 0, b"x", KEEP_BYTES);
        let folder = of_owner(dir.path(), "asha").join(&id);
        let mode = |path: &Path| path.metadata().unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&folder), 0o700);
        assert_eq!(mode(&folder.join(RESULT)), 0o600);
        let secret = dir.path().join("vault.json");
        std::fs::write(&secret, "secret").unwrap();
        std::fs::remove_file(folder.join(TRADES)).unwrap();
        std::os::unix::fs::symlink(&secret, folder.join(TRADES)).unwrap();
        assert_eq!(read(dir.path(), "asha", &id, TRADES).unwrap(), None);
    }

    #[test]
    fn the_oldest_go_past_the_count_and_another_traders_stay() {
        let dir = tempfile::tempdir().unwrap();
        let other = keep(dir.path(), "ravi", 0, b"", KEEP_BYTES);
        // The same second for all: the ids still sort by their order.
        let ids: Vec<String> = (0..KEEP + 2)
            .map(|_| keep(dir.path(), "asha", 1, b"", KEEP_BYTES))
            .collect();
        let left = runs(&of_owner(dir.path(), "asha"));
        assert_eq!(left, ids[2..]);
        assert_eq!(runs(&of_owner(dir.path(), "ravi")), [other]);
    }

    #[test]
    fn the_oldest_go_past_the_bytes_and_the_newest_always_stays() {
        let dir = tempfile::tempdir().unwrap();
        let big = vec![b'x'; 400];
        let ids: Vec<String> = (0..4)
            .map(|second| keep(dir.path(), "asha", second, &big, 1_000))
            .collect();
        assert_eq!(runs(&of_owner(dir.path(), "asha")), ids[2..]);
        let last = keep(dir.path(), "asha", 9, &big, 10);
        assert_eq!(runs(&of_owner(dir.path(), "asha")), [last]);
    }

    #[cfg(unix)]
    #[test]
    fn what_a_crash_left_goes_and_what_is_being_written_stays() {
        let dir = tempfile::tempdir().unwrap();
        keep(dir.path(), "asha", 0, b"", KEEP_BYTES);
        let owner = of_owner(dir.path(), "asha");
        let (old, new) = (owner.join(".new-old"), owner.join(".new-new"));
        std::fs::create_dir(&old).unwrap();
        std::fs::create_dir(&new).unwrap();
        let hours = SystemTime::now() - Duration::from_secs(7_200);
        std::fs::File::open(&old)
            .unwrap()
            .set_modified(hours)
            .unwrap();
        keep(dir.path(), "asha", 1, b"", KEEP_BYTES);
        assert!(!old.exists());
        assert!(new.exists());
    }

    #[test]
    fn trades_too_many_to_keep_leave_the_run_without_them() {
        let dir = tempfile::tempdir().unwrap();
        let big = vec![b'x'; TRADES_BYTES + 1];
        let id = keep(dir.path(), "asha", 0, &big, KEEP_BYTES);
        assert_eq!(read(dir.path(), "asha", &id, TRADES).unwrap(), None);
        assert!(read(dir.path(), "asha", &id, RESULT).unwrap().is_some());
    }

    #[test]
    fn nothing_is_left_after_a_fresh_start_and_no_run_from_before_comes_after() {
        let dir = tempfile::tempdir().unwrap();
        let runs = Runs::default();
        let since = runs.erased();
        let kept = |since| runs.keep(dir.path(), "asha", at(0), &a_run(b""), since);
        let id = kept(since).unwrap();
        runs.forget_all(dir.path());
        assert!(!dir.path().join(FOLDER).exists());
        assert_eq!(read(dir.path(), "asha", &id, RESULT).unwrap(), None);

        // One that was still running when everything went.
        kept(since).unwrap_err();
        assert!(!dir.path().join(FOLDER).exists());
        kept(runs.erased()).unwrap();
        runs.forget_all(dir.path());
        // And again, with nothing there.
        runs.forget_all(dir.path());
    }

    /// However a run that ends and an erase meet, nothing of it is left.
    #[test]
    fn a_run_that_ends_during_the_erase_leaves_nothing() {
        for _ in 0..50 {
            let dir = tempfile::tempdir().unwrap();
            let runs = Runs::default();
            let since = runs.erased();
            std::thread::scope(|both| {
                both.spawn(|| runs.keep(dir.path(), "asha", at(0), &a_run(b""), since));
                both.spawn(|| runs.forget_all(dir.path()));
            });
            assert!(!dir.path().join(FOLDER).exists());
        }
    }
}
