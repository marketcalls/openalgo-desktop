//! `openalgo.db` for the tests that write to it thousands of times or open it
//! one after the other: the generated sequences of the scalping stops. The app
//! syncs every commit to the disk (`db::sqlite::Durability::MAIN`), and on a
//! Windows runner one such commit took 27 ms, where Linux needs half a
//! millisecond: a few hundred sequences came to four and five minutes there.
//! What these tests look at is what is decided and saved, not what a power cut
//! leaves of it.

use openalgo_desktop_lib::db::sqlite::{DbConn, SqliteDb};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// The connections of its pool.
const CONNECTIONS: usize = 8;

/// Every connection `db` can have, taken at once. Until they have been idle
/// for minutes it opens no other, whoever reads at the same time.
pub fn every_connection(db: &SqliteDb) -> Vec<DbConn> {
    let all: Vec<_> = (0..CONNECTIONS).map(|_| db.conn().unwrap()).collect();
    let (open, _) = db.pool_state();
    assert_eq!(open as usize, CONNECTIONS, "it can open one more");
    all
}

/// From here on no commit to `db` waits for the disk.
pub fn waits_for_no_disk(db: &SqliteDb) {
    // The level belongs to the connection, so each of them is taken once.
    for c in &every_connection(db) {
        c.execute_batch("PRAGMA synchronous=OFF").unwrap();
    }
}

/// A database with every migration and nothing else, once a test has made one:
/// they are some two hundred commits, and the next stores start as its copy.
static MIGRATED: Mutex<Option<Vec<u8>>> = Mutex::new(None);

fn copy_of(db: &SqliteDb) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let copy = dir.path().join("copy.db");
    let into = [copy.to_str().unwrap()];
    db.conn().unwrap().execute("VACUUM INTO ?1", into).unwrap();
    std::fs::read(&copy).unwrap()
}

/// A new database at `path` that waits for no disk.
pub fn new_store(path: &Path) -> SqliteDb {
    let mut migrated = MIGRATED.lock().unwrap();
    if let Some(copy) = &*migrated {
        std::fs::write(path, copy).unwrap();
    }
    let db = SqliteDb::new(path).unwrap();
    waits_for_no_disk(&db);
    migrated.get_or_insert_with(|| copy_of(&db));
    db
}

/// For a test that opens the app one time after the other, before each time:
/// the first app makes its own `openalgo.db` in `folder`, as on a new
/// computer, and the ones after it find one with the migrations done.
pub fn prepare(folder: &Path) {
    static APPS: AtomicUsize = AtomicUsize::new(0);
    if APPS.fetch_add(1, Ordering::SeqCst) == 0 {
        return;
    }
    let mut migrated = MIGRATED.lock().unwrap();
    let copy = migrated.get_or_insert_with(|| {
        let dir = tempfile::tempdir().unwrap();
        copy_of(&SqliteDb::new(&dir.path().join("first.db")).unwrap())
    });
    std::fs::write(folder.join("openalgo.db"), copy).unwrap();
}
