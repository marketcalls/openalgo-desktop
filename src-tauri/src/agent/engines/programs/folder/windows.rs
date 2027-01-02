//! Private folders on Windows: this account's own, with an access list that
//! lets in this account and the system and is passed down to what the folder
//! holds. The list a folder takes from the trader's profile is not enough:
//! another program may have let an account of its own into all of it.
//!
//! The owner is this account and no other, the Administrators group neither:
//! Windows makes that group the owner of what an app started as administrator
//! creates, so the owner is named when a folder is made. A folder with
//! another owner is somebody else's, who can change its list at any time.

use super::Surroundings;
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::{LocalFree, ERROR_ALREADY_EXISTS, ERROR_SUCCESS};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo,
    SDDL_REVISION_1, SE_FILE_OBJECT,
};
use windows_sys::Win32::Security::{
    AclSizeInformation, GetAce, GetAclInformation, GetSecurityDescriptorControl,
    GetTokenInformation, TokenUser, ACCESS_ALLOWED_ACE, ACL, ACL_SIZE_INFORMATION,
    DACL_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
    SECURITY_ATTRIBUTES, SE_DACL_PROTECTED, TOKEN_QUERY, TOKEN_USER,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateDirectoryW, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, READ_CONTROL,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

/// The system's own account.
const SYSTEM: &str = "S-1-5-18";
/// An entry of an access list that lets an account in
/// (`ACCESS_ALLOWED_ACE_TYPE`).
const LETS_IN: u8 = 0;

pub(super) fn shared(here: &Surroundings) -> Option<PathBuf> {
    let local = here
        .get("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(|| Some(here.home()?.join("AppData").join("Local")))
        .filter(|p| p.is_absolute())?;
    Some(local.join("OpenAlgoDesktopEngines"))
}

pub(super) fn is_private(path: &Path) -> bool {
    checked(path).is_ok()
}

/// Whether the folder is this account's alone, and if not, why. The folder is
/// opened itself, never what a link of its name leads to, and everything is
/// read from that one handle.
fn checked(path: &Path) -> io::Result<()> {
    let folder = OpenOptions::new()
        .access_mode(READ_CONTROL | FILE_READ_ATTRIBUTES)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    let found = folder.metadata()?;
    if !found.is_dir() || found.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(io::Error::other("it is a link or not a folder"));
    }
    let (me, list) = (account()?, Access::of(&folder)?);
    if list.owner != me {
        return Err(io::Error::other("it is another account's"));
    }
    let only_us = |who: &String| *who == me || who == SYSTEM;
    if !list.its_own || list.lets_in.is_empty() || !list.lets_in.iter().all(only_us) {
        return Err(io::Error::other("its access list lets in others"));
    }
    Ok(())
}

/// Whom a folder lets in.
struct Access {
    owner: String,
    /// It takes nothing from the folder above.
    its_own: bool,
    /// The account of each entry of its list.
    lets_in: Vec<String>,
}

/// What the system gave and wants back.
struct Descriptor(PSECURITY_DESCRIPTOR);

impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: the system made it with LocalAlloc, and it is freed once.
        unsafe { LocalFree(self.0) };
    }
}

impl Access {
    /// Read it. A folder without a list lets in everybody, and an entry of
    /// any other kind than "lets this account in" is not one OpenAlgo makes:
    /// both are an error.
    fn of(folder: &File) -> io::Result<Self> {
        let what = OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION;
        let (mut owner, mut list): (PSID, *mut ACL) = (std::ptr::null_mut(), std::ptr::null_mut());
        let mut descriptor = std::ptr::null_mut();
        let none = std::ptr::null_mut();
        // SAFETY: the handle is open; `owner` and `list` point into
        // `descriptor`, which lives to the end of this function, and a list
        // holds as many entries as it says.
        unsafe {
            let read = GetSecurityInfo(
                folder.as_raw_handle(),
                SE_FILE_OBJECT,
                what,
                &mut owner,
                none,
                &mut list,
                std::ptr::null_mut(),
                &mut descriptor,
            );
            if read != ERROR_SUCCESS {
                return Err(io::Error::from_raw_os_error(read as i32));
            }
            let descriptor = Descriptor(descriptor);
            let (mut control, mut revision) = (0, 0);
            if GetSecurityDescriptorControl(descriptor.0, &mut control, &mut revision) == 0 {
                return Err(io::Error::last_os_error());
            }
            if owner.is_null() || list.is_null() {
                return Err(io::Error::other("it has no owner or no access list"));
            }
            Ok(Self {
                owner: name_of(owner)?,
                its_own: control & SE_DACL_PROTECTED != 0,
                lets_in: entries(list)?,
            })
        }
    }
}

/// The account of each entry of an access list.
///
/// # Safety
/// `list` is a whole access list.
unsafe fn entries(list: *const ACL) -> io::Result<Vec<String>> {
    let mut size = ACL_SIZE_INFORMATION::default();
    let room = std::mem::size_of::<ACL_SIZE_INFORMATION>() as u32;
    // SAFETY: `size` is as large as said, and the caller vouches for `list`.
    // An entry of the kind LETS_IN has the account's number at its end.
    unsafe {
        let into = (&raw mut size).cast();
        if GetAclInformation(list, into, room, AclSizeInformation) == 0 {
            return Err(io::Error::last_os_error());
        }
        (0..size.AceCount)
            .map(|at| {
                let mut entry = std::ptr::null_mut();
                if GetAce(list, at, &mut entry) == 0 {
                    return Err(io::Error::last_os_error());
                }
                let entry = entry.cast::<ACCESS_ALLOWED_ACE>();
                if (*entry).Header.AceType != LETS_IN {
                    return Err(io::Error::other("its access list has an unknown entry"));
                }
                name_of((&raw mut (*entry).SidStart).cast())
            })
            .collect()
    }
}

/// An account's name for an access list.
///
/// # Safety
/// `sid` is an account's number.
unsafe fn name_of(sid: PSID) -> io::Result<String> {
    let mut text = std::ptr::null_mut();
    // SAFETY: the caller vouches for `sid`; the text ends in a zero and is
    // freed once, after it was copied.
    unsafe {
        if ConvertSidToStringSidW(sid, &mut text) == 0 {
            return Err(io::Error::last_os_error());
        }
        let length = (0..).take_while(|at| *text.add(*at) != 0).count();
        let name = String::from_utf16_lossy(std::slice::from_raw_parts(text, length));
        LocalFree(text.cast());
        Ok(name)
    }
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
        name_of((*room.as_ptr().cast::<TOKEN_USER>()).User.Sid)
    }
}

fn wide(text: &std::ffi::OsStr) -> Vec<u16> {
    text.encode_wide().chain([0]).collect()
}

/// Make the folder with this account as its owner and a list of its own, or
/// take the one that is there when it is just that. One that is not is never
/// changed or used.
pub(super) fn private(path: &Path) -> io::Result<()> {
    let me = account()?;
    let list = format!("O:{me}D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;{me})");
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
    checked(path)
}

/// Create a file in a private folder, whose access list it takes. One that is
/// there is refused.
pub(super) fn write_private(path: &Path, text: &str) -> io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(text.as_bytes())
}
