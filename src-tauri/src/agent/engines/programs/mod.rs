//! The programs the app starts for the AI engines, and how each one ends.
//!
//! Everything OpenAlgo starts that is not itself goes through [`Programs`]:
//! an engine's answer, and the short questions before it (`--version`, the
//! sign-in state, the `PATH` of the trader's shell). What holds for all:
//!
//! - It is started by its path with a list of arguments, never as text a
//!   shell reads, and nothing secret is on the command line.
//! - Its environment is built name by name (`env`), and it works in an empty
//!   folder only this account can open (`folder`).
//! - It is under a guard (`guard`), so it ends with everything it started:
//!   when its caller ends or forgets it, when the app ends all of them
//!   ([`Programs::end_all`]), when it takes too long or writes too much, and
//!   when the app itself is gone. What a crash of the whole computer's
//!   session left is ended at the next start ([`Programs::tidy`]).
//! - At most [`ANSWERS_AT_ONCE`] engines answer at a time.
//!
//! `find` looks for an engine's program and asks for its version; `shim`
//! reads what an npm command file on Windows starts.
//!
//! Only the desktop app has this module: the server build has no code that
//! starts a program (`super`).

pub mod env;
pub mod find;
pub mod folder;
pub mod guard;
#[cfg(unix)]
mod leftovers;
pub mod lines;
pub mod mark;
mod running;
#[cfg(any(windows, test))]
mod shim;
mod tree;

pub use running::{Did, Ended, Limits, NotTaken, Running, Why};

use env::Environment;
use folder::{Folders, NoFolder, Root};
use lines::Bounds;
use mark::Mark;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

/// Engines answering at the same time.
pub const ANSWERS_AT_ONCE: usize = 2;
/// Short questions asked at the same time.
const QUESTIONS_AT_ONCE: usize = 2;
/// The longest command line (Windows takes 32,767 characters).
const LONGEST_COMMAND: usize = 30_000;

/// Both places are taken, as the trader reads it.
pub const ALL_BUSY: &str =
    "Two AI engines are already answering. Try again when one of them has finished.";

/// The app's own file is gone: an update put another in its place.
const APP_REPLACED: &str = concat!(
    crate::product_name!(),
    " could not start the program that watches over an AI engine. It may have been updated while \
it was open: quit it, open it again, then try once more."
);

/// Why a program was not started, as the trader reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotStarted(pub String);

impl From<NoFolder> for NotStarted {
    fn from(no: NoFolder) -> Self {
        Self(no.0)
    }
}

/// The right to have one engine answer.
pub struct Place(OwnedSemaphorePermit);

/// A program to start: the program itself and its arguments.
pub struct Command {
    /// The program as it was found: one path, or a program and the script it
    /// runs.
    pub program: Vec<OsString>,
    pub args: Vec<OsString>,
}

impl Command {
    /// Why this is not started, before anything is.
    fn refusal(&self) -> Option<String> {
        let first = self.program.first().map(Path::new);
        let Some(program) = first.filter(|p| p.is_absolute()) else {
            return Some("its program has no full path".into());
        };
        // Windows starts such a file through a shell, which reads the
        // arguments as text.
        let batch = program
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"));
        if batch {
            return Some("its program is a command file".into());
        }
        let words = self.program.iter().chain(&self.args);
        let long: usize = words.map(|w| w.len() + 3).sum();
        (long > LONGEST_COMMAND).then(|| "its command line is too long".into())
    }
}

/// The folders and the mark of one start. They are gone with it.
pub struct Room {
    folders: Option<Folders>,
    mark: Mark,
}

impl Room {
    pub fn mark(&self) -> &Mark {
        &self.mark
    }

    /// The folders; always there until the program has ended.
    pub fn folders(&self) -> Option<&Folders> {
        self.folders.as_ref()
    }

    /// Give up the folders, for whoever removes them.
    fn close(&mut self) -> Cleared {
        Cleared(self.folders.take())
    }
}

impl Drop for Room {
    /// Nothing was started in it, or the app is going down.
    fn drop(&mut self) {
        self.close().clear();
    }
}

struct Cleared(Option<Folders>);

impl Cleared {
    fn clear(self) {
        if let Some(folders) = self.0 {
            folders.clear();
        }
    }
}

/// Where programs are started from.
pub struct Programs {
    /// The app's own file, which is the guard too.
    app: PathBuf,
    root: Option<Root>,
    answers: Arc<Semaphore>,
    questions: Arc<Semaphore>,
    running: TaskTracker,
    /// What an earlier start of the app left is cleared, once, before the
    /// first folder is made.
    tidied: tokio::sync::OnceCell<()>,
    /// Ends every program there is; a new one for those after.
    stop: parking_lot::Mutex<CancellationToken>,
}

impl Programs {
    pub fn new(app: PathBuf, root: Option<Root>) -> Self {
        let running = TaskTracker::new();
        // Closed from the start: `wait` is then "none runs", and a closed
        // one still takes tasks.
        running.close();
        Self {
            app,
            root,
            answers: Arc::new(Semaphore::new(ANSWERS_AT_ONCE)),
            questions: Arc::new(Semaphore::new(QUESTIONS_AT_ONCE)),
            running,
            tidied: tokio::sync::OnceCell::new(),
            stop: parking_lot::Mutex::default(),
        }
    }

    /// A place for an engine to answer, or that both are taken.
    pub fn place(&self) -> Result<Place, NotStarted> {
        let free = self.answers.clone().try_acquire_owned();
        free.map(Place).map_err(|_| NotStarted(ALL_BUSY.into()))
    }

    /// The root of the private folders.
    pub fn root(&self) -> Result<&Root, NotStarted> {
        self.root.as_ref().ok_or_else(|| {
            NotStarted(
                "OpenAlgo could not find a place for the AI engines' private folders.".into(),
            )
        })
    }

    /// Empty private folders for one start. `of` is what the working folder
    /// is for ([`Root::open`]); none gives one that is used this once.
    pub async fn room(&self, of: Option<String>) -> Result<Room, NotStarted> {
        self.tidy().await;
        let (root, mark) = (self.root()?.clone(), Mark::random());
        let made = tokio::task::spawn_blocking(move || {
            let of = of.unwrap_or_else(|| mark.as_str().to_string());
            let folders = root.open(&of, &mark)?;
            Ok::<_, NoFolder>(Room {
                folders: Some(folders),
                mark,
            })
        });
        match made.await {
            Ok(room) => Ok(room?),
            Err(_) => Err(NotStarted(
                "OpenAlgo could not make a private folder.".into(),
            )),
        }
    }

    /// Start an engine for an answer.
    pub fn start(
        &self,
        place: Place,
        room: Room,
        command: &Command,
        environment: Environment,
        limits: Limits,
    ) -> Result<Running, NotStarted> {
        self.started(place.0, room, command, environment, limits)
    }

    fn started(
        &self,
        place: OwnedSemaphorePermit,
        room: Room,
        command: &Command,
        environment: Environment,
        limits: Limits,
    ) -> Result<Running, NotStarted> {
        if let Some(why) = command.refusal() {
            tracing::error!("An AI engine was not started: {}", why);
            return Err(NotStarted(
                "OpenAlgo cannot start this AI engine's program safely.".into(),
            ));
        }
        let work = room.folders().map(|f| f.work.clone()).unwrap_or_default();
        let mut starting = tokio::process::Command::new(&self.app);
        starting
            .arg(guard::COMMAND)
            .arg(std::process::id().to_string())
            .args(&command.program)
            .args(&command.args)
            .env_clear()
            .envs(environment)
            .current_dir(work)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        starting.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
        let child = starting.spawn().map_err(|e| {
            tracing::error!("An AI engine's guard did not start: {}", e);
            NotStarted(APP_REPLACED.into())
        })?;
        let stop = self.stop.lock().child_token();
        let (watch, running) = running::hold(child, room, limits, stop, place);
        self.running.spawn(watch);
        Ok(running)
    }

    /// Ask a program something short and read all it answers.
    pub async fn ask(
        &self,
        command: &Command,
        environment: impl FnOnce(&Room) -> Environment,
        limits: Limits,
    ) -> Result<Answered, NotStarted> {
        let questions = self.questions.clone().acquire_owned().await;
        let place = questions.map_err(|_| NotStarted(ALL_BUSY.into()))?;
        let room = self.room(None).await?;
        let environment = environment(&room);
        let mut running = self.started(place, room, command, environment, limits)?;
        running.no_more();
        let mut text = Vec::new();
        while let Some(did) = running.next().await {
            match did {
                Did::Wrote(line) => {
                    text.extend_from_slice(&line);
                    text.push(b'\n');
                }
                Did::WroteTooLong => {}
                Did::Ended(ended) => {
                    return Ok(Answered {
                        text: String::from_utf8_lossy(&text).into_owned(),
                        ended,
                    })
                }
            }
        }
        Err(NotStarted("The program's answer was lost.".into()))
    }

    /// End every program now: sign-out, lock, password change, fresh start,
    /// reset, quit. [`Programs::none_runs`] waits until it is done.
    pub fn end_all(&self) {
        std::mem::take(&mut *self.stop.lock()).cancel();
    }

    /// Wait until no program runs and the folders of all of them are gone.
    pub async fn none_runs(&self) {
        self.running.wait().await;
    }

    /// At the start of the app, or before the first program when that comes
    /// sooner: end what an app that ended without ending its programs left
    /// running, and remove its folders.
    pub async fn tidy(&self) {
        let clear = async || {
            let Some(root) = self.root.clone() else {
                return;
            };
            let cleared = tokio::task::spawn_blocking(move || clear_left_behind(&root));
            if cleared.await.is_err() {
                tracing::error!("What an AI engine had left could not be cleared");
            }
        };
        self.tidied.get_or_init(clear).await;
    }
}

fn clear_left_behind(root: &Root) {
    for mark in root.left_behind() {
        #[cfg(unix)]
        let ended = leftovers::end_marked(&mark);
        // The Job Object ended them with the app.
        #[cfg(not(unix))]
        let ended = 0;
        tracing::warn!(
            "An AI engine was running when {} ended ({}); ended {} program(s) it had left",
            crate::product_name!(),
            mark.as_str(),
            ended
        );
    }
    root.clear();
}

/// What a program answered to a short question.
pub struct Answered {
    /// What it wrote, without lines that were too long.
    pub text: String,
    pub ended: Ended,
}

/// What a short question may take.
pub const fn short(seconds: u64, kept: usize) -> Limits {
    Limits {
        time: Duration::from_secs(seconds),
        output: Bounds {
            line: kept,
            all: kept,
        },
    }
}

#[cfg(test)]
pub(crate) mod tests;
