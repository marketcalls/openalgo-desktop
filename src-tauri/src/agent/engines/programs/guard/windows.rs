//! The guard on Windows: the one holder of a Job Object that everything the
//! program starts is in, and that ends it all when the guard ends.

use super::{refused, Asked, NOT_STARTED};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::process::Command;
use windows_sys::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, WaitForSingleObject, CREATE_NO_WINDOW, INFINITE,
    PROCESS_SYNCHRONIZE,
};

/// The handle, or `None` for the "no" of the call it came from.
fn owned(handle: HANDLE) -> Option<OwnedHandle> {
    // SAFETY: a handle just returned to this process, held nowhere else.
    (!handle.is_null()).then(|| unsafe { OwnedHandle::from_raw_handle(handle) })
}

/// A job that ends its processes when its last handle is closed, with this
/// process in it. Everything started from here on is in it from its first
/// instruction: a program started first and put in a job after could start
/// something in between.
fn job() -> Option<OwnedHandle> {
    // SAFETY: no name and no attributes; the structure is plain data of the
    // size given; the handles are valid for the length of each call.
    unsafe {
        let job = owned(CreateJobObjectW(std::ptr::null(), std::ptr::null()))?;
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let set = SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            std::ptr::from_ref(&limits).cast(),
            u32::try_from(std::mem::size_of_val(&limits)).ok()?,
        );
        let joined =
            set != 0 && AssignProcessToJobObject(job.as_raw_handle(), GetCurrentProcess()) != 0;
        joined.then_some(job)
    }
}

/// The app, as something to wait for; `None` when it is gone already.
fn the_app(pid: u32) -> Option<OwnedHandle> {
    // SAFETY: a handle that may only be waited for; checked before use.
    let app = owned(unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) })?;
    // SAFETY: the handle is open for as long as `app` lives.
    let gone = unsafe { WaitForSingleObject(app.as_raw_handle(), 0) } == WAIT_OBJECT_0;
    (!gone).then_some(app)
}

/// End everything in the job, this process with it and with this exit code.
fn end_all(job: &OwnedHandle, code: u32) {
    // SAFETY: the job's handle is open; the call reads nothing else.
    unsafe { TerminateJobObject(job.as_raw_handle(), code) };
}

pub(super) fn run(asked: &Asked<'_>) -> i32 {
    let (Some(app), Some(job)) = (the_app(asked.app), job()) else {
        return NOT_STARTED;
    };
    let job = std::sync::Arc::new(job);
    let watched = job.clone();
    let watching = std::thread::Builder::new()
        .name("app-watch".into())
        .spawn(move || {
            // SAFETY: the handle is open for as long as `app` lives.
            unsafe { WaitForSingleObject(app.as_raw_handle(), INFINITE) };
            end_all(&watched, 1);
        });
    if watching.is_err() {
        return NOT_STARTED;
    }
    let started = Command::new(asked.program)
        .args(asked.args)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
    let code = match started {
        Ok(mut program) => match program.wait() {
            Ok(status) => status.code().unwrap_or(NOT_STARTED),
            Err(_) => NOT_STARTED,
        },
        Err(e) => refused(&e),
    };
    // What the program left running ends with it. The exit code is carried
    // by the end itself: this process is in the job.
    end_all(&job, code as u32);
    code
}
