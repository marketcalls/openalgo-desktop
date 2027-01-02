//! What a program left running outside its group (macOS and Linux).
//!
//! A process that starts a session of its own is no longer in the group the
//! app ends. It still has the program's mark in its environment (`super::mark`),
//! and until its parent ends it is still that parent's child. Both are looked
//! at, because each alone has a hole: macOS shows no environment of its own
//! system programs, and a parent that ended leaves no trace.
//!
//! Windows needs none of it: a Job Object holds every process started inside
//! it, and nothing started there can leave it.

use super::mark::{Mark, ENV};
use std::collections::HashSet;
use sysinfo::{
    Pid, Process, ProcessRefreshKind, ProcessStatus, ProcessesToUpdate, System, UpdateKind,
};

/// How often the search is repeated while it still finds something: a process
/// that starts another as it is ended is found the next time.
const ROUNDS: usize = 5;

/// A process, and when it started: its number alone may be another's later.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Seen {
    pid: Pid,
    started: u64,
}

impl Seen {
    fn of(process: &Process) -> Self {
        Self {
            pid: process.pid(),
            started: process.start_time(),
        }
    }
}

fn look() -> System {
    let mut system = System::new();
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_environ(UpdateKind::Always),
    );
    system
}

fn running(process: &Process) -> bool {
    !matches!(
        process.status(),
        ProcessStatus::Zombie | ProcessStatus::Dead
    )
}

fn carries(process: &Process, entry: &str) -> bool {
    process.environ().iter().any(|e| e.to_str() == Some(entry))
}

/// Everything below `top` now. Asked before `top` is ended: once it is gone
/// its children are nobody's.
pub fn below(top: u32) -> HashSet<Seen> {
    let system = look();
    let mut found = HashSet::new();
    let mut parents = HashSet::from([Pid::from_u32(top)]);
    loop {
        let children: Vec<&Process> = system
            .processes()
            .values()
            .filter(|p| p.parent().is_some_and(|parent| parents.contains(&parent)))
            .filter(|p| !parents.contains(&p.pid()))
            .collect();
        if children.is_empty() {
            return found;
        }
        parents.extend(children.iter().map(|p| p.pid()));
        found.extend(children.iter().map(|p| Seen::of(p)));
    }
}

fn end(process: &Process) {
    if let Ok(pid) = libc::pid_t::try_from(process.pid().as_u32()) {
        // SAFETY: a plain signal to one process, listed a moment ago.
        unsafe { libc::kill(pid, libc::SIGKILL) };
    }
}

/// End what carries the mark and what was seen below the program before it
/// was ended. Answers how many there were.
pub fn end_left(mark: &Mark, seen: &HashSet<Seen>) -> usize {
    let entry = format!("{ENV}={}", mark.as_str());
    let own = std::process::id();
    let mut ended = HashSet::new();
    for _ in 0..ROUNDS {
        let system = look();
        let left: Vec<&Process> = system
            .processes()
            .values()
            .filter(|p| p.pid().as_u32() != own && running(p))
            .filter(|p| seen.contains(&Seen::of(p)) || carries(p, &entry))
            .collect();
        if left.is_empty() {
            break;
        }
        for process in left {
            end(process);
            ended.insert(Seen::of(process));
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    ended.len()
}

/// End what carries the mark (a guard whose app is gone; the next start).
pub fn end_marked(mark: &Mark) -> usize {
    end_left(mark, &HashSet::new())
}
