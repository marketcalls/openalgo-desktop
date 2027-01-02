//! Private folders on Windows: an access list of the folder's own, which lets
//! in this account and the system and is passed down to what it holds. The
//! list a folder takes from the trader's profile is not enough: another
//! program may have let an account of its own into all of it.

use super::Surroundings;
use std::io::{self, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::MetadataExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::{LocalFree, ERROR_ALREADY_EXISTS};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{
    GetTokenInformation, TokenUser, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
};
use windows_sys::Win32::Storage::FileSystem::{CreateDirectoryW, FILE_ATTRIBUTE_REPARSE_POINT};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

pub(super) fn shared(here: &Surroundings) -> Option<PathBuf> {
    let local = here
        .get("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(|| Some(here.home()?.join("AppData").join("Local")))
        .filter(|p| p.is_absolute())?;
    Some(local.join("OpenAlgoDesktopEngines"))
}

pub(super) fn is_private(path: &Path) -> bool {
    path.symlink_metadata()
        .is_ok_and(|m| m.is_dir() && m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0)
}

/// This account's name for an access list.
fn account() -> io::Result<String> {
    // Room for the structure and the longest account number behind it, on
    // the alignment the structure needs.
    let mut room = [0u64; 32];
    let size = std::mem::size_of_val(&room) as u32;
    // SAFETY: the token is open while it is read; `room` is as large as said
    // and aligned for TOKEN_USER, whose account points into `room` itself.
    unsafe {
        let mut token = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err(io::Error::last_os_error());
        }
        let token = OwnedHandle::from_raw_handle(token);
        let mut used = 0;
        let into = room.as_mut_ptr().cast();
        if GetTokenInformation(token.as_raw_handle(), TokenUser, into, size, &mut used) == 0 {
            return Err(io::Error::last_os_error());
        }
        let sid = (*room.as_ptr().cast::<TOKEN_USER>()).User.Sid;
        let mut text = std::ptr::null_mut();
        if ConvertSidToStringSidW(sid, &mut text) == 0 {
            return Err(io::Error::last_os_error());
        }
        let length = (0..).take_while(|at| *text.add(*at) != 0).count();
        let name = String::from_utf16_lossy(std::slice::from_raw_parts(text, length));
        LocalFree(text.cast());
        Ok(name)
    }
}

fn wide(text: &std::ffi::OsStr) -> Vec<u16> {
    text.encode_wide().chain([0]).collect()
}

/// Make the folder with a list of its own, or take the one that is there.
/// The folder for application data is the trader's own, so nobody else can
/// have made it first.
pub(super) fn private(path: &Path) -> io::Result<()> {
    let list = format!("D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;{})", account()?);
    let (list, name) = (wide(list.as_ref()), wide(path.as_os_str()));
    // SAFETY: both texts end in a zero and live through the calls; the
    // descriptor is freed once, after its last use.
    let (made, why) = unsafe {
        let mut descriptor = std::ptr::null_mut();
        let read = ConvertStringSecurityDescriptorToSecurityDescriptorW(
            list.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            std::ptr::null_mut(),
        );
        if read == 0 {
            return Err(io::Error::last_os_error());
        }
        let with = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor,
            bInheritHandle: 0,
        };
        let made = CreateDirectoryW(name.as_ptr(), &with);
        let why = io::Error::last_os_error();
        LocalFree(descriptor);
        (made != 0, why)
    };
    let there = why.raw_os_error() == i32::try_from(ERROR_ALREADY_EXISTS).ok();
    if !made && !there {
        return Err(why);
    }
    match is_private(path) {
        true => Ok(()),
        false => Err(io::Error::other("it is a link or not a folder")),
    }
}

/// Create a file in a private folder, whose access list it takes. One that is
/// there is refused.
pub(super) fn write_private(path: &Path, text: &str) -> io::Result<()> {
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    file.write_all(text.as_bytes())
}
