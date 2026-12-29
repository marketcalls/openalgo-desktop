//! `openalgo.db` for the tests that write to it thousands of times or open it
//! one after the other: the generated sequences of the scalping stops. The app
//! syncs every commit to the disk (`db::sqlite::Durability::MAIN`), and on a
//! Windows runner one such commit took 27 ms, where Linux needs half a
//! millisecond: a few hundred sequences came to four and five minutes there.
//! What these tests look at is what is decided and saved, not what a power cut
//! leaves of it.

use openalgo_desktop_lib::db::sqlite::SqliteDb;
use std::path::Path;
use std::sync::Mutex;

/// The connections of its pool.
const CONNECTIONS: usize = 8;

/// From here on no commit to `db` waits for the disk.
pub fn waits_for_no_disk(db: &SqliteDb) {
    // The level belongs to the connection, so each of them is taken once.
    let all: Vec<_> = (0..CONNECTIONS).map(|_| db.conn().unwrap()).collect();
    for c in &all {
        c.execute_batch("PRAGMA synchronous=OFF").unwrap();
    }
    let (open, _) = db.pool_state();
    assert_eq!(open as usize, CONNECTIONS, "one more would sync again");
}

/// A new database at `path` that waits for no disk. The migrations, some two
/// hundred commits, run for the first one of a test only: the next ones start
/// as a copy of it.
pub fn new_store(path: &Path) -> SqliteDb {
    static MIGRATED: Mutex<Option<Vec<u8>>> = Mutex::new(None);
    let mut migrated = MIGRATED.lock().unwrap();
    if let Some(copy) = &*migrated {
        std::fs::write(path, copy).unwrap();
    }
    let db = SqliteDb::new(path).unwrap();
    waits_for_no_disk(&db);
    if migrated.is_none() {
        let copy = path.with_extension("copy");
        let into = [copy.to_str().unwrap()];
        db.conn().unwrap().execute("VACUUM INTO ?1", into).unwrap();
        *migrated = Some(std::fs::read(&copy).unwrap());
    }
    db
}
