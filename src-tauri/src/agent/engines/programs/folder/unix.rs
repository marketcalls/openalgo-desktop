//! Private folders on macOS and Linux: mode 0700, this account's own, and no
//! link.

use super::Surroundings;
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

fn account() -> u32 {
    // SAFETY: geteuid cannot fail.
    unsafe { libc::geteuid() }
}

/// `/tmp` and not the folder `TMPDIR` names: on a Mac that one is deep below
/// `/var/folders`, and its name changes.
pub(super) fn shared(_here: &Surroundings) -> Option<PathBuf> {
    Some(PathBuf::from(format!(
        "/tmp/openalgo-desktop-engines-{}",
        account()
    )))
}

pub(super) fn is_private(path: &Path) -> bool {
    path.symlink_metadata()
        .is_ok_and(|m| m.is_dir() && m.uid() == account() && m.mode() & 0o7777 == 0o700)
}

/// Make the folder, or take the one that is there when it is this account's
/// own and nobody else's. Another's is never changed or used: in `/tmp`
/// anybody can make a folder of any name first.
pub(super) fn private(path: &Path) -> io::Result<()> {
    match std::fs::DirBuilder::new().mode(0o700).create(path) {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
        _ => {}
    }
    match is_private(path) {
        true => Ok(()),
        false => Err(io::Error::other(
            "it is a link, another account's, or open to others",
        )),
    }
}

/// Create a file only this account can read. One that is there is refused.
pub(super) fn write_private(path: &Path, text: &str) -> io::Result<()> {
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(text.as_bytes())
}
