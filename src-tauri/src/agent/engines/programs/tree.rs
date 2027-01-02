//! Ending a guard and everything under it (`super::guard`).

use std::time::Duration;
use tokio::process::Child;

/// How often a program that was ended is looked at.
const LOOK_EVERY: Duration = Duration::from_millis(25);

/// Wait until the guard has ended, at most `within`. It is not collected yet:
/// until it is, its number and its group's cannot be another's.
pub async fn ended(child: &mut Child, within: Duration) -> bool {
    let until = tokio::time::Instant::now() + within;
    while !system::has_ended(child) {
        if tokio::time::Instant::now() >= until {
            return false;
        }
        tokio::time::sleep(LOOK_EVERY).await;
    }
    true
}

pub use system::{ask_to_end, end, has_ended};

#[cfg(unix)]
mod system {
    use super::Child;

    /// Send a signal to the guard's group, and to the guard itself for the
    /// moment before it leads one: it has started nothing then.
    fn signal(child: &Child, signal: libc::c_int) {
        let Some(pid) = child.id().and_then(|pid| libc::pid_t::try_from(pid).ok()) else {
            return;
        };
        // SAFETY: plain signals. `child.id()` is `None` once the guard was
        // collected, so the number is still its own.
        unsafe {
            if libc::killpg(pid, signal) == -1 {
                libc::kill(pid, signal);
            }
        }
    }

    /// Let the programs end themselves. The guard stays through it.
    pub fn ask_to_end(child: &mut Child) {
        signal(child, libc::SIGTERM);
    }

    pub fn end(child: &mut Child) {
        signal(child, libc::SIGKILL);
    }

    /// Whether the guard has ended, without collecting it.
    pub fn has_ended(child: &mut Child) -> bool {
        let Some(pid) = child.id() else {
            return true;
        };
        // SAFETY: `info` is plain data the call fills; the flags leave the
        // process to be collected later.
        unsafe {
            let mut info: libc::siginfo_t = std::mem::zeroed();
            let flags = libc::WEXITED | libc::WNOHANG | libc::WNOWAIT;
            let asked = libc::waitid(libc::P_PID, pid as libc::id_t, &mut info, flags);
            asked == -1 || info.si_pid() != 0
        }
    }
}

#[cfg(windows)]
mod system {
    use super::Child;

    /// There is no such request on Windows: a program without a window or a
    /// console of its own hears nothing. It is ended at once.
    pub fn ask_to_end(child: &mut Child) {
        end(child);
    }

    /// The guard holds the only handle to its Job Object, so everything in
    /// the job ends with it.
    pub fn end(child: &mut Child) {
        if let Err(e) = child.start_kill() {
            tracing::debug!("An engine's guard had already ended: {}", e);
        }
    }

    pub fn has_ended(child: &mut Child) -> bool {
        !matches!(child.try_wait(), Ok(None))
    }
}
