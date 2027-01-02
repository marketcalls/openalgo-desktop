//! Whether a path is on a disk of this computer.
//!
//! SECURITY: looking at a file on a share is enough to do harm. Windows signs
//! in to the other computer with the trader's account for it, an automatic
//! mount connects to whatever computer the path names, and the program there
//! would run here with all the trader may do. So a path is judged by its form
//! and by what the system already knows of its disks, and nothing at the path
//! is touched for it. The caller asks again about where a link led to.
//!
//! - Windows: a drive letter, of a drive that is not another computer's. No
//!   form that names a computer or a device.
//! - macOS and Linux: the system's list of what is mounted, which asks no
//!   other computer. What one cannot tell to be of this computer is not.

use std::io;
use std::path::{Path, PathBuf};

/// A folder something is mounted at.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Mount {
    at: PathBuf,
    local: bool,
}

/// The disks there are now.
#[derive(Debug, Clone)]
pub struct Disks(Vec<Mount>);

impl Disks {
    /// As the system lists them. Blocks for a moment.
    pub fn now() -> Self {
        Self(mounted().unwrap_or_else(|e| {
            tracing::warn!("The disks of this computer could not be listed: {}", e);
            Vec::new()
        }))
    }

    /// With more folders that are another computer's.
    #[cfg(test)]
    pub fn and_shares(mut self, folders: &[PathBuf]) -> Self {
        self.0.extend(folders.iter().map(|folder| Mount {
            at: spelled(folder),
            local: false,
        }));
        self
    }

    /// Whether `path`, which is whole, is on one of this computer. Nothing of
    /// it is looked at.
    pub fn hold(&self, path: &Path) -> bool {
        let path = spelled(path);
        // Of two mounted at one folder, the later one is what is seen.
        let over = self.0.iter().filter(|mount| path.starts_with(&mount.at));
        let nearest = over.max_by_key(|mount| mount.at.components().count());
        on_own_drive(&path) && nearest.map_or(cfg!(windows), |mount| mount.local)
    }
}

/// Why nothing is started from `path`, as the trader reads it.
pub fn elsewhere(path: &Path) -> String {
    format!(
        "{} is not on a disk of this computer. OpenAlgo starts programs only from this computer's \
         own disks.",
        path.display()
    )
}

/// A path as it is compared: where the system takes no notice of a letter's
/// case, in small letters, and by the one name of a folder that has two.
fn spelled(path: &Path) -> PathBuf {
    if cfg!(target_os = "linux") {
        return path.to_path_buf();
    }
    let path = PathBuf::from(path.to_string_lossy().to_lowercase());
    // macOS shows the folders of its data disk at the root, too.
    match path.strip_prefix("/system/volumes/data") {
        Ok(rest) => Path::new("/").join(rest),
        Err(_) => path,
    }
}

#[cfg(windows)]
fn on_own_drive(path: &Path) -> bool {
    use std::path::{Component, Prefix};
    use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
    let mut parts = path.components();
    let (Some(Component::Prefix(prefix)), Some(Component::RootDir)) = (parts.next(), parts.next())
    else {
        return false;
    };
    let (Prefix::Disk(letter) | Prefix::VerbatimDisk(letter)) = prefix.kind() else {
        return false;
    };
    let root = [u16::from(letter), u16::from(b':'), u16::from(b'\\'), 0];
    // SAFETY: the name ends with a zero. The system answers from its own list
    // of drives.
    is_own(unsafe { GetDriveTypeW(root.as_ptr()) })
}

/// Whether a kind of drive is this computer's: one that is not known is not.
#[cfg(windows)]
fn is_own(kind: u32) -> bool {
    use windows_sys::Win32::System::WindowsProgramming::{
        DRIVE_CDROM, DRIVE_FIXED, DRIVE_RAMDISK, DRIVE_REMOVABLE,
    };
    [DRIVE_FIXED, DRIVE_REMOVABLE, DRIVE_RAMDISK, DRIVE_CDROM].contains(&kind)
}

#[cfg(not(windows))]
fn on_own_drive(path: &Path) -> bool {
    path.is_absolute()
}

/// Its drives are asked one by one ([`on_own_drive`]).
#[cfg(windows)]
fn mounted() -> io::Result<Vec<Mount>> {
    Ok(Vec::new())
}

#[cfg(target_os = "macos")]
fn mounted() -> io::Result<Vec<Mount>> {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;
    let odd = |_| io::Error::from(io::ErrorKind::InvalidData);
    // SAFETY: without a place to write to it only counts.
    let there = unsafe { libc::getfsstat(std::ptr::null_mut(), 0, libc::MNT_NOWAIT) };
    // Some can come while this reads.
    let room = usize::try_from(there).map_err(odd)? + 16;
    let mut all: Vec<libc::statfs> = Vec::with_capacity(room);
    let bytes = room * std::mem::size_of::<libc::statfs>();
    let bytes = libc::c_int::try_from(bytes).map_err(odd)?;
    // SAFETY: `all` has room for that many bytes, and the system tells how
    // many entries it wrote.
    let found = unsafe { libc::getfsstat(all.as_mut_ptr(), bytes, libc::MNT_NOWAIT) };
    let found = usize::try_from(found).map_err(|_| io::Error::last_os_error())?;
    if found >= room {
        // There may be more than it had room for.
        return Err(io::ErrorKind::InvalidData.into());
    }
    // SAFETY: it wrote that many entries, which is less than there is room for.
    unsafe { all.set_len(found) };
    let mount = |one: &libc::statfs| {
        let name = one.f_mntonname.iter().take_while(|byte| **byte != 0);
        let name: Vec<u8> = name.map(|byte| byte.to_ne_bytes()[0]).collect();
        Mount {
            at: spelled(Path::new(&OsString::from_vec(name))),
            local: one.f_flags & libc::MNT_LOCAL as u32 != 0,
        }
    };
    Ok(all.iter().map(mount).collect())
}

#[cfg(target_os = "linux")]
fn mounted() -> io::Result<Vec<Mount>> {
    Ok(listed(&std::fs::read("/proc/self/mountinfo")?))
}

/// File systems without a device that are of this computer all the same.
#[cfg(target_os = "linux")]
const OWN: &[&[u8]] = &[
    b"overlay",
    b"tmpfs",
    b"ramfs",
    b"rootfs",
    b"zfs",
    b"ecryptfs",
];

/// What `/proc/self/mountinfo` says: on each line the folder is the fifth
/// word, and after a lone dash come the kind of file system and its source.
/// A disk's source is its device. What comes from another computer names that
/// or nothing, and so does what a program of the trader's provides.
#[cfg(target_os = "linux")]
fn listed(text: &[u8]) -> Vec<Mount> {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;
    let read = |line: &[u8]| {
        let mut words = line.split(|byte| *byte == b' ');
        let at = words.nth(4)?;
        let mut after = words.skip_while(|word| *word != b"-").skip(1);
        let (kind, source) = (after.next()?, after.next()?);
        Some(Mount {
            at: PathBuf::from(OsString::from_vec(unescaped(at))),
            local: source.starts_with(b"/dev/") || OWN.contains(&kind),
        })
    };
    text.split(|byte| *byte == b'\n').filter_map(read).collect()
}

/// The list writes a space, a tab, a new line and a backslash as `\040` and
/// the like.
#[cfg(target_os = "linux")]
fn unescaped(word: &[u8]) -> Vec<u8> {
    let mut plain = Vec::with_capacity(word.len());
    let mut rest = word;
    while let Some((&byte, after)) = rest.split_first() {
        let code = after.get(..3).filter(|_| byte == b'\\');
        let code = code.and_then(|code| std::str::from_utf8(code).ok());
        match code.and_then(|code| u8::from_str_radix(code, 8).ok()) {
            Some(code) => {
                plain.push(code);
                rest = &after[3..];
            }
            None => {
                plain.push(byte);
                rest = after;
            }
        }
    }
    plain
}

#[cfg(test)]
mod tests;
