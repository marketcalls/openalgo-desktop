//! What an administrator has set for an engine on this computer.
//!
//! SECURITY: such settings stay in force whatever OpenAlgo passes to the
//! program, and can hold a hook, which runs a command before the program has
//! named its tools. An engine is not offered while there are any. They are
//! looked for by name alone, in the folders of the system: nothing is opened,
//! and the program's own folder is never looked into. What an organization
//! sends to the program itself is not seen here; the safety test and every
//! answer end at the first sign of it.

use super::programs::env::Surroundings;
use super::spec::Spec;
use std::io::{self, ErrorKind};
use std::path::Path;

/// Where an engine's administrators put its settings.
#[derive(Debug)]
pub struct Managed {
    /// Files and folders of the system, each from its root; `*` is every
    /// folder there.
    pub files: &'static [&'static str],
    /// Windows: a value under `SOFTWARE\Policies`, as key and name.
    pub policies: &'static [(&'static str, &'static str)],
}

/// Why `spec` is not offered on this computer, as the trader reads it. Asked
/// right before every start of its program, where that is done: by
/// `programs::find::Around` and by `answer`. A look that broke off is as if it
/// had found some.
pub async fn refusal(spec: &'static Spec, here: &Surroundings) -> Option<String> {
    let system = here.system.clone();
    let set = tokio::task::spawn_blocking(move || {
        spec.managed.policies.iter().any(policy_is_set) || any_file(spec, &system)
    });
    let title = spec.title;
    set.await.unwrap_or(true).then(|| {
        format!(
            "An administrator of this computer has set rules for {title} that OpenAlgo cannot \
             switch off. They can run commands of their own, so {title} is not offered here."
        )
    })
}

/// One that cannot be looked at counts as being there.
fn any_file(spec: &Spec, root: &Path) -> bool {
    let missing =
        |e: &io::Error| matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory);
    let there = |path: std::path::PathBuf| {
        path.symlink_metadata()
            .map_or_else(|e| !missing(&e), |_| true)
    };
    spec.managed.files.iter().any(|file| {
        let Some((folder, in_each)) = file.split_once("/*/") else {
            return there(root.join(file));
        };
        match root.join(folder).read_dir() {
            Ok(mut users) => users.any(|user| user.map_or(true, |u| there(u.path().join(in_each)))),
            Err(e) => !missing(&e),
        }
    })
}

#[cfg(windows)]
fn policy_is_set((key, name): &(&str, &str)) -> bool {
    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND};
    use windows_sys::Win32::System::Registry::{
        RegGetValueW, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_ANY,
    };
    let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain([0]).collect() };
    let (key, name) = (wide(&format!("SOFTWARE\\Policies\\{key}")), wide(name));
    [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER]
        .into_iter()
        .any(|hive| {
            // SAFETY: both names end with a zero, and no place is given for
            // the value, so nothing is written.
            let found = unsafe {
                RegGetValueW(
                    hive,
                    key.as_ptr(),
                    name.as_ptr(),
                    RRF_RT_ANY,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            };
            !matches!(found, ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND)
        })
}
#[cfg(not(windows))]
fn policy_is_set(_: &(&str, &str)) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::engines::claude::SPEC;

    #[test]
    fn an_administrators_settings_are_seen_by_their_name() {
        let root = tempfile::tempdir().unwrap();
        assert!(!any_file(&SPEC, root.path()));
        for file in SPEC.managed.files {
            let path = root.path().join(file.replace('*', "trader"));
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "").unwrap();
            assert!(any_file(&SPEC, root.path()), "{file}");
            std::fs::remove_file(&path).unwrap();
            assert!(!any_file(&SPEC, root.path()));
        }
        assert!(!policy_is_set(&("OpenAlgoTest", "Nothing")));
    }
}
