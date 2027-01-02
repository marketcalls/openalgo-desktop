//! One started program: its output and input, and the task that owns it.
//!
//! The task, not its caller, holds the program. Whatever becomes of the
//! caller (it ends the program, forgets it, or is cut off in the middle),
//! the task ends the program and everything the program started, removes its
//! folders and only then says so.

use super::lines::{Bounds, Lines, Read};
use super::mark::Mark;
use super::{tree, NotStarted, Room};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, ChildStderr, ChildStdin, ChildStdout};
use tokio::sync::{mpsc, oneshot};
use tokio::time::Instant;
use tokio_util::sync::{CancellationToken, DropGuard};
use tokio_util::task::AbortOnDropHandle;

/// Lines on their way to the caller, and to the program.
const WAITING_LINES: usize = 32;
/// How much of what it writes as errors is kept: the first and the last of it.
const ERRORS_KEPT: usize = 16 * 1024;
/// How long a program may take to end itself when it is asked to.
const TO_END_ITSELF: Duration = Duration::from_secs(2);
/// How long a program that is done may take to go.
const TO_LEAVE: Duration = Duration::from_secs(5);
/// How long its output is still read after it has gone, while something it
/// started holds the other end.
const TO_DRAIN: Duration = Duration::from_secs(1);
/// How often it is looked at while it says nothing.
const LOOK_EVERY: Duration = Duration::from_millis(100);

/// What a program may take.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub time: Duration,
    pub output: Bounds,
}

/// Why a program is over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// It ended, or closed its output.
    Itself,
    /// OpenAlgo ended it: the caller, or the app for all of them.
    Stopped,
    TooLongInTime,
    TooMuchOutput,
}

/// A program that is over. Nothing it started runs any more, and its folders
/// are gone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ended {
    pub why: Why,
    pub code: Option<i32>,
    /// The start and the end of what it wrote as errors. It can hold an
    /// email, a path or a key: never logged, never shown as it is.
    pub errors: String,
}

/// What a program did.
#[derive(Debug, PartialEq, Eq)]
pub enum Did {
    /// It wrote a line.
    Wrote(Vec<u8>),
    /// It wrote a line longer than is taken; the line is lost.
    WroteTooLong,
    Ended(Ended),
}

/// A started program, held by its caller.
pub struct Running {
    did: mpsc::Receiver<Did>,
    /// Apart from its lines, so that its end waits for nobody to read them.
    ended: oneshot::Receiver<Ended>,
    tell: Option<mpsc::Sender<Vec<u8>>>,
    stop: DropGuard,
}

/// A line the program does not take: it has closed its input, or reads none
/// of what it is sent.
#[derive(Debug, PartialEq, Eq)]
pub struct NotTaken;

impl Running {
    /// What it does next; `None` after its end.
    pub async fn next(&mut self) -> Option<Did> {
        match self.did.recv().await {
            Some(did) => Some(did),
            None => self.ended.try_recv().ok().map(Did::Ended),
        }
    }

    /// Write a line to it. Never waits.
    pub fn tell(&self, line: &str) -> Result<(), NotTaken> {
        let line = [line.as_bytes(), b"\n"].concat();
        let tell = self.tell.as_ref().ok_or(NotTaken)?;
        tell.try_send(line).map_err(|_| NotTaken)
    }

    /// Nothing more is written to it: most programs end then.
    pub fn no_more(&mut self) {
        self.tell = None;
    }

    /// End it now, with everything it started, and wait until that is done.
    pub async fn end(self) -> Option<Ended> {
        let Self { ended, stop, .. } = self;
        drop(stop);
        ended.await.ok()
    }
}

/// The guard's process. One that is dropped before it was collected (the
/// runtime is going down) is ended with all it holds.
struct Held(Child);

impl Drop for Held {
    fn drop(&mut self) {
        if self.0.id().is_some() {
            tree::end(&mut self.0);
        }
    }
}

/// A started guard that nobody watches yet. Dropped, it is ended.
pub(super) struct Begun {
    child: Held,
    room: Room,
}

impl Begun {
    pub fn new(child: Child, room: Room) -> Self {
        let child = Held(child);
        Self { child, room }
    }

    /// Hand the program to its caller and watch it to its end. One that all
    /// programs were ended for while it started is ended first, and its
    /// caller told that it was not started.
    pub async fn watched(self, limits: Limits, caller: Caller) {
        let (did, hears) = mpsc::channel(WAITING_LINES);
        let (tell, told) = mpsc::channel(WAITING_LINES);
        let (says, ended) = oneshot::channel();
        let stop = self.room.place.stop.clone();
        let stands = self.room.place.stands();
        let running = Running {
            did: hears,
            tell: Some(tell),
            ended,
            stop: stop.clone().drop_guard(),
        };
        let started = Started {
            child: self.child,
            limits,
            stop,
            did,
            ended: says,
            room: self.room,
        };
        match stands {
            Ok(()) => {
                // A caller that is gone drops it, which ends the program.
                drop(caller.send(Ok(running)));
                started.watch(told).await;
            }
            Err(not) => {
                started.watch(told).await;
                drop(caller.send(Err(not)));
            }
        }
    }
}

/// Who waits for a program to start.
type Caller = oneshot::Sender<Result<Running, NotStarted>>;

/// All that belongs to one program.
struct Started {
    child: Held,
    limits: Limits,
    stop: CancellationToken,
    did: mpsc::Sender<Did>,
    ended: oneshot::Sender<Ended>,
    room: Room,
}

async fn write(mut to: ChildStdin, mut lines: mpsc::Receiver<Vec<u8>>) {
    while let Some(line) = lines.recv().await {
        if to.write_all(&line).await.is_err() || to.flush().await.is_err() {
            return;
        }
    }
}

/// The first and the last of what it writes as errors.
async fn errors(mut from: ChildStderr) -> Vec<u8> {
    let (mut kept, mut piece) = (Vec::new(), vec![0; 4096]);
    while let Ok(n @ 1..) = from.read(&mut piece).await {
        kept.extend_from_slice(&piece[..n]);
        if kept.len() > ERRORS_KEPT {
            let half = ERRORS_KEPT / 2;
            kept.drain(half..kept.len() - half);
        }
    }
    kept
}

/// What is known of a program that is being watched.
struct Watching {
    lines: Lines<ChildStdout>,
    open: bool,
    until: Instant,
    /// It has gone, or said all it says: until when it is still waited for.
    leaving: Option<Instant>,
}

impl Started {
    async fn watch(mut self, told: mpsc::Receiver<Vec<u8>>) {
        let child = &mut self.child.0;
        let writing = child
            .stdin
            .take()
            .map(|to| AbortOnDropHandle::new(tokio::spawn(write(to, told))));
        let complaining = child
            .stderr
            .take()
            .map(|from| AbortOnDropHandle::new(tokio::spawn(errors(from))));
        let why = match child.stdout.take() {
            Some(out) => self.read(out).await,
            None => Why::Stopped,
        };
        drop(writing);
        let code = self.end().await;
        let errors = match complaining {
            Some(task) => tokio::time::timeout(TO_DRAIN, task).await,
            None => Ok(Ok(Vec::new())),
        };
        let errors = errors.ok().and_then(Result::ok).unwrap_or_default();
        // Its place is free before its caller hears of the end.
        drop(self.room);
        // A caller that is gone hears nothing.
        drop(self.ended.send(Ended {
            why,
            code,
            errors: String::from_utf8_lossy(&errors).into_owned(),
        }));
    }

    /// Pass its lines on until it is over, and say why it is.
    async fn read(&mut self, out: ChildStdout) -> Why {
        let mut watching = Watching {
            lines: Lines::new(out, self.limits.output),
            open: true,
            until: Instant::now() + self.limits.time,
            leaving: None,
        };
        loop {
            let (did, stop) = (&self.did, &self.stop);
            let (lines, until, open) = (&mut watching.lines, watching.until, watching.open);
            // Both halves lose nothing when they are dropped half way.
            let line = async {
                let room = did.reserve().await.ok()?;
                Some((room, lines.next().await))
            };
            tokio::select! {
                biased;
                () = stop.cancelled() => return Why::Stopped,
                () = tokio::time::sleep_until(until) => return Why::TooLongInTime,
                read = line, if open => match read {
                    None => return Why::Stopped,
                    Some((room, Read::Line(line))) => room.send(Did::Wrote(line)),
                    Some((room, Read::TooLong)) => room.send(Did::WroteTooLong),
                    Some((_, Read::TooMuch)) => return Why::TooMuchOutput,
                    Some((_, Read::Closed)) => watching.open = false,
                },
                () = tokio::time::sleep(LOOK_EVERY) => {}
            }
            if let Some(why) = self.over(&mut watching) {
                return why;
            }
        }
    }

    /// Whether it is over: gone with its output read, or done and not going.
    fn over(&mut self, watching: &mut Watching) -> Option<Why> {
        let gone = tree::has_ended(&mut self.child.0);
        if gone && !watching.open {
            return Some(Why::Itself);
        }
        if gone || !watching.open {
            let wait = if gone { TO_DRAIN } else { TO_LEAVE };
            let until = *watching
                .leaving
                .get_or_insert_with(|| Instant::now() + wait);
            return (Instant::now() >= until).then_some(Why::Itself);
        }
        None
    }

    /// End what still runs, collect the guard and remove the folders. Answers
    /// the program's exit code, when it gave one.
    async fn end(&mut self) -> Option<i32> {
        let child = &mut self.child.0;
        let seen = seen_below(child).await;
        if !tree::has_ended(child) {
            tree::ask_to_end(child);
            tree::ended(child, TO_END_ITSELF).await;
        }
        // Also when the program has gone: what it left in its group goes.
        tree::end(child);
        if !tree::ended(child, TO_LEAVE).await {
            tracing::error!("An AI engine's program did not end when it was ended");
        }
        let status = tokio::time::timeout(TO_LEAVE, child.wait()).await;
        let mark = self.room.mark().clone();
        let cleared = self.room.close();
        let clearing = tokio::task::spawn_blocking(move || {
            end_left(&mark, seen);
            cleared.clear();
        });
        if clearing.await.is_err() {
            tracing::error!("An AI engine's folders were not cleared");
        }
        status.ok()?.ok()?.code()
    }
}

#[cfg(unix)]
type Seen = std::collections::HashSet<super::leftovers::Seen>;
/// Nothing: the Job Object holds them all.
#[cfg(not(unix))]
struct Seen;

/// What runs below the guard now.
#[cfg(unix)]
async fn seen_below(child: &Child) -> Seen {
    let Some(guard) = child.id() else {
        return Seen::new();
    };
    tokio::task::spawn_blocking(move || super::leftovers::below(guard))
        .await
        .unwrap_or_default()
}
#[cfg(not(unix))]
async fn seen_below(_child: &Child) -> Seen {
    Seen
}

/// End what left the guard's group.
#[cfg(unix)]
fn end_left(mark: &Mark, seen: Seen) {
    let ended = super::leftovers::end_left(mark, &seen);
    if ended > 0 {
        tracing::warn!("Ended {} program(s) an AI engine had left running", ended);
    }
}
#[cfg(not(unix))]
fn end_left(_mark: &Mark, _seen: Seen) {}
