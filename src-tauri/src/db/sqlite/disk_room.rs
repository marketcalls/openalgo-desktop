//! How much room is left where SQLite is about to write.
//!
//! `sysinfo`, which the system page asks, leaves the disks in memory out of
//! its list on Linux: a small `/tmp` there would be read as the whole disk.

use std::path::{Path, PathBuf};

/// The bytes this account may still write in `folder`; none where that cannot
/// be read.
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub fn free(folder: &Path) -> Option<u64> {
    let folder = c_path(folder)?;
    let mut read = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: the path ends in a zero byte and outlives the call, and the
    // place has the size of what the call writes there.
    if unsafe { libc::statvfs(folder.as_ptr(), read.as_mut_ptr()) } != 0 {
        return None;
    }
    // SAFETY: the call returned 0, so it has filled the whole of it.
    let read = unsafe { read.assume_init() };
    u64::try_from(u128::from(read.f_bavail) * u128::from(read.f_frsize)).ok()
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub fn free(folder: &Path) -> Option<u64> {
    let disks = sysinfo::Disks::new_with_refreshed_list();
    let holds = disks.list().iter();
    let holds = holds.filter(|disk| folder.starts_with(disk.mount_point()));
    let holds = holds.max_by_key(|disk| disk.mount_point().as_os_str().len());
    holds.map(sysinfo::Disk::available_space)
}

/// Where SQLite puts its temporary files, chosen as it chooses
/// (`unixTempFileDir`). It can be told another folder only for the whole
/// process, which nothing here does.
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub fn temp_folder() -> Option<PathBuf> {
    let told = ["SQLITE_TMPDIR", "TMPDIR"].into_iter();
    let told = told.filter_map(std::env::var_os).map(PathBuf::from);
    let usual = ["/var/tmp", "/usr/tmp", "/tmp", "."].into_iter();
    first_usable(told.chain(usual.map(PathBuf::from)))
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub fn temp_folder() -> Option<PathBuf> {
    Some(std::env::temp_dir())
}

/// The first that is a folder this account may put a file in.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn first_usable(mut folders: impl Iterator<Item = PathBuf>) -> Option<PathBuf> {
    folders.find(|folder| {
        let Some(path) = c_path(folder).filter(|_| folder.is_dir()) else {
            return false;
        };
        // SAFETY: the path ends in a zero byte and outlives the call.
        unsafe { libc::access(path.as_ptr(), libc::W_OK | libc::X_OK) == 0 }
    })
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn c_path(path: &Path) -> Option<std::ffi::CString> {
    use std::os::unix::ffi::OsStrExt;
    std::ffi::CString::new(path.as_os_str().as_bytes()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_has_room_and_a_missing_one_says_nothing() {
        let dir = tempfile::tempdir().unwrap();
        assert!(free(dir.path()).is_some_and(|bytes| bytes > 0));
        let missing = dir.path().join("not-here");
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        assert_eq!(free(&missing), None);
        assert!(!missing.exists());
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn a_folder_that_takes_no_file_is_passed_over() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a-file");
        std::fs::write(&file, "x").unwrap();
        let listed = [
            PathBuf::new(),
            dir.path().join("not-here"),
            file,
            dir.path().to_path_buf(),
            PathBuf::from("/"),
        ];
        assert_eq!(
            first_usable(listed.into_iter()),
            Some(dir.path().to_path_buf())
        );
        assert!(temp_folder().is_some());
    }
}
