//! The guard on macOS and Linux: the head of a session and process group of
//! its own.

use super::{refused, Asked, NOT_STARTED};
use crate::agent::engines::programs::leftovers;
use crate::agent::engines::programs::mark::Mark;
use std::os::unix::process::ExitStatusExt;
use std::process::Command;
use std::time::Duration;

/// How often the guard looks whether the app is still there.
const WATCH_EVERY: Duration = Duration::from_millis(250);

extern "C" fn outlive(_signal: libc::c_int) {}

/// The app's stop signal goes to the whole group. The guard stays through it:
/// while it is there, the group's number cannot become another's, and the
/// app can still end what did not listen. A handler and not "ignore": the
/// program would inherit that, and would not end either.
fn outlive_the_stop_signal() -> bool {
    [libc::SIGTERM, libc::SIGINT, libc::SIGHUP]
        .iter()
        .all(|signal| {
            let handler = outlive as extern "C" fn(libc::c_int);
            // SAFETY: the handler does nothing, which is safe in a signal.
            unsafe { libc::signal(*signal, handler as libc::sighandler_t) != libc::SIG_ERR }
        })
}

/// A session of its own, so that an interactive shell or a program that looks
/// for a terminal finds none of the app's, and a group of its own with it.
fn lead_a_group() -> bool {
    // SAFETY: neither call takes or returns a pointer.
    unsafe { libc::setsid() != -1 || libc::getpgrp() == libc::getpid() }
}

fn parent() -> u32 {
    // SAFETY: getppid cannot fail.
    u32::try_from(unsafe { libc::getppid() }).unwrap_or(0)
}

/// Wait until the app is gone, then end everything it started here.
fn watch(app: u32, mark: Option<Mark>) {
    while parent() == app {
        std::thread::sleep(WATCH_EVERY);
    }
    if let Some(mark) = mark {
        leftovers::end_marked(&mark);
    }
    // SAFETY: 0 is the group this process leads (`lead_a_group`).
    unsafe { libc::kill(0, libc::SIGKILL) };
}

pub(super) fn run(asked: &Asked<'_>) -> i32 {
    // Before anything is started: an app that ended meanwhile wants nothing.
    if !outlive_the_stop_signal() || !lead_a_group() || parent() != asked.app {
        return NOT_STARTED;
    }
    let (app, mark) = (asked.app, Mark::carried());
    let watching = std::thread::Builder::new()
        .name("app-watch".into())
        .spawn(move || watch(app, mark));
    if watching.is_err() {
        return NOT_STARTED;
    }
    let mut program = match Command::new(asked.program).args(asked.args).spawn() {
        Ok(program) => program,
        Err(e) => return refused(&e),
    };
    match program.wait() {
        Ok(status) => status
            .code()
            .unwrap_or_else(|| 128 + status.signal().unwrap_or_default()),
        Err(_) => NOT_STARTED,
    }
}
