//! Damage to the Historify file, made on real files and judged by DuckDB.

use super::super::HistorifyDb;
use super::*;

/// A closed store holding one watchlist row, 2,000 candles' worth of blocks
/// and nothing left in its WAL.
fn written(dir: &Path) -> PathBuf {
    let path = dir.join("historify.duckdb");
    let db = HistorifyDb::new(&path).unwrap();
    db.mutate(|c| {
        c.execute_batch(
            "INSERT INTO watchlist (id, symbol, exchange) VALUES (1, 'SBIN', 'NSE');
             CREATE TABLE filler AS SELECT range AS n, random() AS r FROM range(200000);",
        )?;
        Ok(())
    })
    .unwrap();
    db.close();
    path
}

fn watched(db: &HistorifyDb) -> i64 {
    db.read(|c| Ok(c.query_row("SELECT COUNT(*) FROM watchlist", [], |r| r.get(0))?))
        .unwrap()
}

/// Overwrite `len` bytes from `at` with their complement.
fn flip(bytes: &mut [u8], at: usize, len: usize) {
    for b in &mut bytes[at..at + len] {
        *b = !*b;
    }
}

fn duckdb_says(text: &str) -> AppError {
    let failed = duckdb::ffi::Error::new(1);
    AppError::DuckDb(Box::new(duckdb::Error::DuckDBFailure(
        failed,
        Some(text.to_string()),
    )))
}

/// However the file was damaged, the app gets an empty store, the damaged
/// file is kept byte for byte with its log beside it, and it is said.
#[test]
fn a_damaged_file_is_set_aside_and_an_empty_store_opens() {
    type Damage = fn(&mut Vec<u8>);
    let damages: &[(&str, Damage)] = &[
        ("another file's content", |b| {
            *b = b"this is not a database file at all, not even close".to_vec()
        }),
        ("cut to its first page", |b| b.truncate(4096)),
        ("cut to its headers", |b| b.truncate(12288)),
        ("both headers overwritten", |b| flip(b, 4096, 8192)),
        ("every block overwritten", |b| {
            let len = b.len() - 12288;
            flip(b, 12288, len)
        }),
    ];
    for (what, damage) in damages {
        let dir = tempfile::tempdir().unwrap();
        let path = written(dir.path());
        let mut bytes = std::fs::read(&path).unwrap();
        damage(&mut bytes);
        std::fs::write(&path, &bytes).unwrap();
        std::fs::write(wal_path(&path), b"its log").unwrap();

        let db = HistorifyDb::new(&path).unwrap_or_else(|e| panic!("{}: {}", what, e));
        assert_eq!(watched(&db), 0, "{}", what);
        let rec = db.recovery().cloned().unwrap_or_else(|| panic!("{}", what));
        assert_eq!(rec.lost, Lost::Everything, "{}", what);
        assert!(std::fs::read(&rec.moved_to).unwrap() == bytes, "{}", what);
        assert_eq!(
            std::fs::read(wal_path(&rec.moved_to)).unwrap(),
            b"its log",
            "{}",
            what
        );
        let name = rec.moved_to.file_name().unwrap().to_string_lossy();
        assert!(name.starts_with("historify.duckdb.damaged-"), "{}", name);
        assert!(rec.message().contains(&*name), "{}", rec.message());

        // The new store keeps what is written to it, and the next start has
        // nothing to say.
        db.mutate(|c| {
            c.execute(
                "INSERT INTO watchlist (id, symbol, exchange) VALUES (1, 'INFY', 'NSE')",
                [],
            )?;
            Ok(())
        })
        .unwrap();
        db.close();
        drop(db);
        let again = HistorifyDb::new(&path).unwrap();
        assert!(again.recovery().is_none(), "{}", what);
        assert_eq!(watched(&again), 1, "{}", what);
        assert!(rec.moved_to.exists(), "{}", what);
    }
}

/// No empty store could be opened either (a full disk): the damaged file and
/// its log go back over whatever that open left, so the next start does the
/// whole step again and the trader is told.
#[test]
fn a_damaged_file_goes_back_when_no_empty_store_opens() {
    for log in [Some(b"its log"), None] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("historify.duckdb");
        std::fs::write(&path, b"a damaged file").unwrap();
        if let Some(log) = log {
            std::fs::write(wal_path(&path), log).unwrap();
        }
        let moved = move_damaged_aside(&path, "damaged".into()).unwrap();
        let opened = HistorifyDb::open_in_its_place(&path, moved, |p, _| {
            std::fs::write(p, b"half an empty store").unwrap();
            std::fs::write(wal_path(p), b"its own log").unwrap();
            Err(AppError::Internal("the disk is full".into()))
        });
        assert!(opened.is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"a damaged file");
        assert_eq!(
            std::fs::read(wal_path(&path)).ok().as_deref(),
            log.map(|l| &l[..])
        );
        let left = std::fs::read_dir(dir.path()).unwrap().count();
        assert_eq!(left, 1 + usize::from(log.is_some()));

        let db = HistorifyDb::new(&path).unwrap();
        assert_eq!(db.recovery().map(|r| r.lost), Some(Lost::Everything));
    }
}

/// A second damaged file on the same second gets a name of its own.
#[test]
fn an_earlier_damaged_file_is_never_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("historify.duckdb");
    let mut kept = std::collections::BTreeSet::new();
    for n in 0..3 {
        std::fs::write(&path, format!("damaged file number {}", n)).unwrap();
        let db = HistorifyDb::new(&path).unwrap();
        kept.insert(db.recovery().unwrap().moved_to.clone());
        db.close();
    }
    let contents: Vec<String> = kept
        .iter()
        .map(|p| std::fs::read_to_string(p).unwrap())
        .collect();
    assert_eq!(contents.len(), 3);
    for n in 0..3 {
        assert!(contents.contains(&format!("damaged file number {}", n)));
    }
}

/// A file that cannot be opened for a reason other than its content stays
/// where it is, and the caller is told: here, a folder in its place.
#[test]
fn a_file_that_is_not_damaged_is_never_moved() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("historify.duckdb");
    std::fs::create_dir(&path).unwrap();
    std::fs::write(path.join("inside"), b"kept").unwrap();
    assert!(HistorifyDb::new(&path).is_err());
    assert_eq!(std::fs::read(path.join("inside")).unwrap(), b"kept");
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);

    let says = |text: &str| is_damaged(&duckdb_says(text), &path);
    for other in [
        "IO Error: Could not set lock on file \"/d/historify.duckdb\": Conflicting lock is held",
        "IO Error: Cannot open file \"/d/historify.duckdb\": Permission denied",
        "IO Error: Could not read from file \"/d/historify.duckdb\": Input/output error",
        "IO Error: Could not write file \"/d/historify.duckdb\": No space left on device",
        "IO Error: Trying to read a database file with version number 99, but we can only read \
         versions between 64 and 68.",
        "INTERNAL Error: Attempted to dereference unique_ptr that is NULL!",
        "Failure while replaying WAL file \"/d/x.wal\": Corrupt WAL file; corrupt database file",
    ] {
        assert!(!says(other), "{}", other);
    }
    assert!(says(
        "IO Error: Corrupt database file: computed checksum 1 does not match stored checksum 2"
    ));
    let not_duckdb = AppError::Internal("not a valid DuckDB database file".into());
    assert!(!is_damaged(&not_duckdb, &path));
}

/// Windows refuses a read that starts at the end of a file that was cut
/// short, and says why in the language of the computer. The same sentence
/// about a place inside the file is a file in use or a failing disk, and the
/// file stays where it is.
#[test]
fn a_file_cut_short_is_told_by_where_windows_could_not_read_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("historify.duckdb");
    std::fs::write(&path, [0u8; 4096]).unwrap();
    let refused = |at: &str, why: &str| {
        let text = format!(
            "IO Error: Could not read file \"C:\\d\\historify.duckdb\" (error in \
             ReadFile(location: {}, nr_bytes: 4096)): {}\r\n",
            at, why
        );
        duckdb_says(&text)
    };
    let (english, german) = (
        "Reached the end of the file.",
        "Das Ende der Datei ist erreicht.",
    );
    for why in [english, german, ""] {
        for at in ["4096", "8192"] {
            assert!(is_damaged(&refused(at, why), &path), "{} {}", at, why);
        }
    }
    for at in ["0", "4095", "", "far"] {
        let in_use = "The process cannot access the file.";
        assert!(!is_damaged(&refused(at, in_use), &path), "{}", at);
    }
    let gone = dir.path().join("gone.duckdb");
    for not_a_file in [gone.as_path(), dir.path()] {
        assert!(!is_damaged(&refused("1048576", english), not_a_file));
    }
}

#[test]
fn what_the_trader_is_told_has_no_technical_words() {
    for lost in [Lost::RecentChanges, Lost::Everything] {
        let text = Recovery {
            lost,
            moved_to: PathBuf::from("/data/historify.duckdb.damaged-20261223-101500"),
            reason: "IO Error: checksum".into(),
        }
        .message();
        for word in ["WAL", "DuckDB", "replay", "rror", "checksum", "/data"] {
            assert!(!text.contains(word), "{}: {}", word, text);
        }
    }
}
