//! `openalgo-desktop engine-guard`: the process that stands between the app
//! and a program the app starts.
//!
//! An engine is somebody else's program: it starts programs of its own, and
//! nothing makes it end them. The guard is what the app starts in its place.
//! It makes itself the head of everything the program starts, hands it its
//! own input and output, and stays as long as the program runs:
//!
//! - The app ends the whole tree by ending the guard's: its process group on
//!   macOS and Linux, its Job Object on Windows (`super::tree`).
//! - An app that is gone, by a crash or a forced quit, cannot end anything.
//!   The guard sees that and ends the tree itself. On Windows the same holds
//!   when the guard is ended: a Job Object ends its processes with the last
//!   handle to it, and the guard has the only one.
//!
//! What no system offers is a hold on a process that leaves its group and
//! forgets its parent; on macOS and Linux those are found by the mark every
//! child carries in its environment (`super::leftovers`).
//!
//! The guard opens no file, no listener and no window, and writes nothing:
//! the input and output are the program's.

use std::ffi::{OsStr, OsString};

#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix as system;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as system;

/// The subcommand, before the app's process number, the program and its
/// arguments. Nothing secret is among them: a command line can be read by
/// every program of this computer.
pub const COMMAND: &str = "engine-guard";

/// How the guard ends when it started nothing. The first two are what a shell
/// answers.
pub const NOT_FOUND: i32 = 127;
pub const NOT_ALLOWED: i32 = 126;
const NOT_STARTED: i32 = 125;

/// What the guard is asked for.
struct Asked<'a> {
    app: u32,
    program: &'a OsStr,
    args: &'a [OsString],
}

fn parse(args: &[OsString]) -> Option<Asked<'_>> {
    let (app, rest) = args.split_first()?;
    let (program, args) = rest.split_first()?;
    Some(Asked {
        app: app.to_str()?.parse().ok()?,
        program,
        args,
    })
}

/// Entry point (called from `main` before Tauri starts). Returns the
/// program's exit code.
pub fn main(args: &[OsString]) -> i32 {
    match parse(args) {
        Some(asked) => system::run(&asked),
        None => NOT_STARTED,
    }
}

/// The exit code for a program that did not start.
fn refused(e: &std::io::Error) -> i32 {
    match e.kind() {
        std::io::ErrorKind::NotFound => NOT_FOUND,
        std::io::ErrorKind::PermissionDenied => NOT_ALLOWED,
        _ => NOT_STARTED,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_it_is_asked_for_is_read_whole_or_not_at_all() {
        let of = |v: &[&str]| v.iter().map(OsString::from).collect::<Vec<_>>();
        let given = of(&["41", "/opt/engine", "-p", "--model", "x"]);
        let asked = parse(&given).unwrap();
        assert_eq!(asked.app, 41);
        assert_eq!(asked.program, "/opt/engine");
        assert_eq!(asked.args, &given[2..]);
        for bad in [&[][..], &["41"], &["app", "/opt/engine"], &["-1", "x"]] {
            assert!(parse(&of(bad)).is_none(), "{:?}", bad);
        }
    }

    #[test]
    fn nothing_starts_without_a_program() {
        assert_eq!(main(&[]), NOT_STARTED);
    }
}
