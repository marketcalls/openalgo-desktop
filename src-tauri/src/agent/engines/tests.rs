use std::path::{Path, PathBuf};

fn rust_files(folder: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, found);
        } else if path.extension().is_some_and(|e| e == "rs") {
            found.push(path);
        }
    }
}

/// One place starts programs, and the server build does not have it: a
/// second one would have none of its guards.
#[test]
fn nothing_else_in_openalgo_starts_a_program() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rust_files(&src, &mut files);
    assert!(files.len() > 500, "{}", files.len());
    let programs = src.join("agent").join("engines").join("programs");
    // Its tests ask Windows who may open a backup.
    let asks_windows = src.join("db").join("upgrade.rs");
    for file in files {
        if file.starts_with(&programs) || file == asks_windows || file.ends_with("engines/tests.rs")
        {
            continue;
        }
        let text = std::fs::read_to_string(&file).unwrap();
        for starts in [
            "process::Command",
            "posix_spawn",
            "libc::fork",
            "CreateProcess",
        ] {
            assert!(!text.contains(starts), "{} has {starts}", file.display());
        }
    }
    let map = std::fs::read_to_string(src.join("agent/engines/mod.rs")).unwrap();
    assert!(map.contains("#[cfg(feature = \"desktop\")]\npub mod programs;"));
}
