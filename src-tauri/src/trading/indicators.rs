//! The trader's own chart indicator modules (web
//! `blueprints/custom_indicators.py`).
//!
//! They live in the `indicators/` folder of the app data directory and are
//! served to the /trading chart at runtime, which `import()`s each one after
//! the built-in tier. **They are never bundled**: the app's interface is built
//! from the repository, so a bundled indicator would have to be committed, and
//! an upgrade would replace it. Read from the folder at runtime they need no
//! Node.js, no rebuild, and survive an upgrade untouched.
//!
//! **They are not sandboxed.** A module runs on the app's own origin with the
//! signed-in session, exactly as on the web: it can call every page route and
//! `/api/v1`. That is the trust model of a file the trader put in their own
//! data folder, and it means an indicator from an untrusted source is as
//! dangerous as any program they run.
//!
//! What this module promises is narrower and is enforced here: only plain
//! `.js` names (no separator, no dot segment, no other extension), only
//! regular files inside the folder (a link out of it is not followed), a size
//! bound so one file cannot hold the server's memory, and no listing beyond
//! the index of those names.

use super::names::is_indicator_name;
use std::fs;
use std::path::Path;
use std::time::{Duration, UNIX_EPOCH};

/// The largest module served. A chart indicator is kilobytes; the bound only
/// stops a stray large file being read into memory on every chart load.
pub const MAX_MODULE_BYTES: u64 = 4 * 1024 * 1024;

/// One indicator module as the index lists it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct IndicatorModule {
    pub file: String,
    pub mtime: i64,
}

/// What reading one module found.
#[derive(Debug)]
pub enum Fetch {
    Module(Vec<u8>),
    NoFolder,
    Missing,
    TooLarge,
}

/// A file's modification time as time since the epoch, `None` when the
/// platform cannot tell it or it predates the epoch.
fn modified_since_epoch(meta: &fs::Metadata) -> Option<Duration> {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
}

/// Seconds since the epoch of a file's modification time, 0 when unknown.
pub fn mtime_of(meta: &fs::Metadata) -> i64 {
    modified_since_epoch(meta)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// A module's version: its modification time in microseconds since the
/// epoch, 0 when unknown. A versioned module URL is cached for a year, so
/// whole seconds would keep an indicator saved twice within one second on
/// its old URL. Microseconds stay below JavaScript's largest safe integer
/// (2^53 of them is about the year 2255), so the chart reads it exactly.
fn version_of(meta: &fs::Metadata) -> i64 {
    modified_since_epoch(meta)
        .and_then(|d| i64::try_from(d.as_micros()).ok())
        .unwrap_or(0)
}

/// A regular file directly inside `dir`, never a link to one elsewhere.
pub fn plain_file(dir: &Path, name: &str) -> Option<fs::Metadata> {
    let meta = fs::symlink_metadata(dir.join(name)).ok()?;
    meta.file_type().is_file().then_some(meta)
}

/// Every module in the folder, by name. A folder that does not exist yet is
/// an empty list, never an error: a trader who has written none has none.
pub fn list(dir: &Path) -> Vec<IndicatorModule> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| is_indicator_name(n))
        .collect();
    names.sort();
    names
        .into_iter()
        .filter_map(|file| {
            // A file that vanished between the listing and the stat is not
            // worth failing the picker over.
            let meta = plain_file(dir, &file)?;
            Some(IndicatorModule {
                mtime: version_of(&meta),
                file,
            })
        })
        .collect()
}

/// One module's bytes. `name` must already have passed [`is_indicator_name`].
pub fn read(dir: &Path, name: &str) -> Fetch {
    if !is_indicator_name(name) {
        return Fetch::Missing;
    }
    if !dir.is_dir() {
        return Fetch::NoFolder;
    }
    let Some(meta) = plain_file(dir, name) else {
        return Fetch::Missing;
    };
    if meta.len() > MAX_MODULE_BYTES {
        return Fetch::TooLarge;
    }
    match fs::read(dir.join(name)) {
        Ok(bytes) => Fetch::Module(bytes),
        Err(e) => {
            tracing::warn!("Could not read the custom indicator {}: {}", name, e);
            Fetch::Missing
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_only_plain_js_names_in_order() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("b.js"), "export default 1").unwrap();
        fs::write(dir.path().join("a.js"), "export default 1").unwrap();
        fs::write(dir.path().join("notes.txt"), "x").unwrap();
        fs::write(dir.path().join(".hidden.js"), "x").unwrap();
        fs::create_dir(dir.path().join("sub.js")).unwrap();
        let names: Vec<String> = list(dir.path()).into_iter().map(|m| m.file).collect();
        assert_eq!(names, vec!["a.js", "b.js"]);
        assert!(list(&dir.path().join("missing")).is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_out_of_the_folder_is_not_followed() {
        let outside = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("secret.js"), "x").unwrap();
        std::os::unix::fs::symlink(outside.path().join("secret.js"), dir.path().join("x.js"))
            .unwrap();
        assert!(list(dir.path()).is_empty());
        assert!(matches!(read(dir.path(), "x.js"), Fetch::Missing));
    }

    /// Web test/test_custom_indicators_cache.py::test_a_save_within_the_same_second_changes_the_version
    #[test]
    fn a_save_within_the_same_second_changes_the_version() {
        use std::time::Duration;
        let dir = tempfile::tempdir().unwrap();
        let demo = dir.path().join("demo.js");
        fs::write(&demo, "export default 1").unwrap();
        let second = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        let touch = |at: Duration| {
            let f = fs::OpenOptions::new().write(true).open(&demo).unwrap();
            f.set_modified(second + at).unwrap();
        };
        touch(Duration::from_millis(100));
        let first = list(dir.path())[0].mtime;
        touch(Duration::from_millis(600));
        let again = list(dir.path())[0].mtime;
        assert_ne!(first, again);
        assert!(again < 1_i64 << 53);
    }

    #[test]
    fn reads_bound_by_size_and_name() {
        let dir = tempfile::tempdir().unwrap();
        assert!(matches!(
            read(&dir.path().join("none"), "a.js"),
            Fetch::NoFolder
        ));
        fs::write(dir.path().join("a.js"), "export default 1").unwrap();
        assert!(matches!(read(dir.path(), "a.js"), Fetch::Module(b) if b == b"export default 1"));
        assert!(matches!(read(dir.path(), "../a.js"), Fetch::Missing));
        let big = vec![b' '; (MAX_MODULE_BYTES + 1) as usize];
        fs::write(dir.path().join("big.js"), big).unwrap();
        assert!(matches!(read(dir.path(), "big.js"), Fetch::TooLarge));
    }
}
