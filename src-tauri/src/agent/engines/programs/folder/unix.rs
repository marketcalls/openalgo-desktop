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

/// The folder the root goes into: one only this account can write to, or
/// another account of the computer could put a file of instructions above an
/// engine between the look for one and the engine's own. Its path stays the
/// same, which an engine needs to go on with a chat.
#[cfg(target_os = "macos")]
fn of_this_account(_here: &Surroundings) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    let mut room = vec![0u8; 1024];
    // SAFETY: `room` is as large as said; the system writes at most that much,
    // the last byte a zero.
    let used = unsafe {
        libc::confstr(
            libc::_CS_DARWIN_USER_TEMP_DIR,
            room.as_mut_ptr().cast(),
            room.len(),
        )
    };
    let whole = (2..=room.len()).contains(&used);
    room.truncate(used.saturating_sub(1));
    whole.then(|| PathBuf::from(std::ffi::OsString::from_vec(room)))
}

/// See above: here the folder the system makes for each signed-in account.
#[cfg(not(target_os = "macos"))]
fn of_this_account(here: &Surroundings) -> Option<PathBuf> {
    here.get("XDG_RUNTIME_DIR").map(PathBuf::from)
}

/// `/tmp` only where the system has no folder for this account alone. There
/// the look for files of instructions is all there is against another account
/// of the computer.
pub(super) fn shared(here: &Surroundings) -> Option<PathBuf> {
    let own = of_this_account(here).filter(|p| p.is_absolute() && is_private(p));
    let folder = own.unwrap_or_else(|| PathBuf::from("/tmp"));
    Some(folder.join(format!("openalgo-desktop-engines-{}", account())))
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
