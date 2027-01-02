//! One answer of an engine: its program, the bridge its tools come through and
//! the reader of its lines, held by one value. Dropped, all three are gone.
//!
//! What holds here, whatever the engine and whoever asks (a chat's turn, the
//! safety test):
//!
//! - Until the engine has named its tools and they are exactly the bridge's,
//!   no call is taken from the bridge and nothing is handed on. A program that
//!   does not name them in [`TO_NAME_TOOLS`] is ended.
//! - Its lines are read while a tool of ours runs too ([`Answer::meanwhile`]),
//!   so a tool of its own is seen when it is used and not later.
//! - A breach ends the program before it is reported. So does a failure.

use super::bridge::{Asked, Bridge};
use super::programs::env::{self, Surroundings};
use super::programs::find::Program;
use super::programs::lines::Bounds;
use super::programs::{Command, Did, Ended, Limits, NotStarted, Place, Programs, Running, Why};
use super::protocol::{Breach, Failure, Given, Question, Reader, Said, Started, Used};
use super::spec::Spec;
use crate::agent::contract::tool::ToolSpec;
use crate::agent::run::MAX_TURN;
use std::collections::VecDeque;
use std::ffi::OsStr;
use std::future::Future;
use std::io;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::time::{sleep_until, timeout, Instant};

/// How long a program may take to name its tools: it starts itself and our
/// side of the bridge in that time, which macOS looks at first.
const TO_NAME_TOOLS: Duration = Duration::from_secs(45);
/// How long one that is done may take to save its record of the chat.
const TO_FINISH: Duration = Duration::from_secs(5);
/// What one may write for one answer. A longer line could hide a tool use, so
/// it ends the answer.
const OUTPUT: Bounds = Bounds {
    line: 2 * 1024 * 1024,
    all: 64 * 1024 * 1024,
};

const NO_BRIDGE: &str = "OpenAlgo could not prepare its tools for this reply. Try again.";

/// What happens in an answer.
#[derive(Debug)]
pub enum Event {
    Session(String),
    Prose(String),
    Thinking(String),
    Used(Used),
    /// It calls one of OpenAlgo's tools.
    Called(Asked),
    /// It has said all it will, unless it is asked on ([`Answer::go_on`]).
    Finished,
    /// It is over, and its program is ended.
    Over(Over),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Over {
    Failed(Failure),
    Broke(Breach),
}

/// What an answer is begun with.
pub struct Setup<'a> {
    pub programs: &'a Arc<Programs>,
    pub place: Place,
    pub spec: &'static Spec,
    pub program: &'a Program,
    /// The folders the engine looks for programs in.
    pub path: &'a OsStr,
    pub here: &'a Surroundings,
    /// The same for every answer of one chat.
    pub chat: &'a str,
    pub tools: Vec<&'a ToolSpec>,
    pub question: Question,
}

pub struct Answer {
    /// None once it is over.
    running: Option<Running>,
    _bridge: Bridge,
    asked: mpsc::Receiver<Asked>,
    reader: Box<dyn Reader>,
    events: VecDeque<Event>,
    confirmed: bool,
    confirm_by: Instant,
}

impl Answer {
    pub async fn begin(setup: Setup<'_>) -> Result<Self, NotStarted> {
        let (programs, spec) = (setup.programs, setup.spec);
        let opened = Bridge::open(setup.chat, setup.tools).await;
        let (bridge, asked) = opened.map_err(|e| no_bridge("opened", &e))?;
        let room = programs.room(setup.place, Some(setup.chat.into())).await?;
        let (own, here) = (programs.app().to_path_buf(), setup.here.clone());
        let (path, question) = (setup.path.to_os_string(), setup.question);
        let prepared = tokio::task::spawn_blocking(move || {
            let folders = room.folders().ok_or(io::ErrorKind::NotFound)?;
            let environment =
                env::for_program(Some(spec), &here, &path, &folders.temporary(), room.mark());
            let started = spec.speaks.start(&Given {
                spec,
                question: &question,
                mount: bridge.mount(),
                bridge: bridge.launch(&own, here.get("SystemRoot")),
                folders,
                here: &here,
            })?;
            Ok::<_, io::Error>((bridge, room, environment, started))
        });
        let prepared = prepared.await.unwrap_or_else(|e| Err(io::Error::other(e)));
        let (bridge, room, environment, started) =
            prepared.map_err(|e| no_bridge("prepared", &e))?;
        let Started { args, mut reader } = started;
        let command = Command {
            program: setup.program.starts.clone(),
            args,
        };
        let limits = Limits {
            time: MAX_TURN,
            output: OUTPUT,
        };
        let running = programs.start(room, command, environment, limits).await?;
        let first = reader.begin();
        let mut answer = Self {
            running: Some(running),
            _bridge: bridge,
            asked,
            reader,
            events: VecDeque::new(),
            confirmed: false,
            confirm_by: Instant::now() + TO_NAME_TOOLS,
        };
        answer.tell(first);
        Ok(answer)
    }

    /// What happens next. After [`Event::Over`] there is nothing more, and it
    /// is said again. Nothing is lost when this is dropped while it waits.
    pub async fn next(&mut self) -> Event {
        loop {
            if let Some(event) = self.events.pop_front() {
                return event;
            }
            let Some(running) = &mut self.running else {
                return Event::Over(Over::Failed(Failure::Left));
            };
            tokio::select! {
                // Its lines first: a call whose program broke the rules in
                // the same moment is not taken.
                biased;
                did = running.next() => self.took(did),
                () = sleep_until(self.confirm_by), if !self.confirmed => {
                    self.over(Over::Failed(Failure::Silent));
                }
                Some(call) = self.asked.recv(), if self.confirmed => return Event::Called(call),
            }
        }
    }

    /// Do `work`, a tool the engine waits for, and read its lines meanwhile.
    /// The work is always brought to its end: an engine that breaks the rules
    /// loses its program at once, and the trader's order is not cut off.
    pub async fn meanwhile<T>(&mut self, work: impl Future<Output = T>) -> T {
        let mut work = std::pin::pin!(work);
        loop {
            let Some(running) = &mut self.running else {
                return work.await;
            };
            tokio::select! {
                biased;
                did = running.next() => self.took(did),
                done = &mut work => return done,
            }
        }
    }

    /// Ask on in the same program, after [`Event::Finished`].
    pub fn go_on(&mut self, text: &str) {
        let lines = self.reader.go_on(text);
        self.tell(lines);
    }

    /// The engine is done: let it save its record and end it, whatever it
    /// does. What it breaks meanwhile comes back.
    pub async fn finish(mut self) -> Option<Breach> {
        if let Some(running) = &mut self.running {
            running.no_more();
        }
        let _ = timeout(TO_FINISH, self.read_out()).await;
        if let Some(running) = self.running.take() {
            running.end().await;
        }
        self.events.into_iter().find_map(|event| match event {
            Event::Over(Over::Broke(breach)) => Some(breach),
            _ => None,
        })
    }

    async fn read_out(&mut self) {
        while let Some(running) = &mut self.running {
            let did = running.next().await;
            self.took(did);
        }
    }

    fn took(&mut self, did: Option<Did>) {
        let over = match did {
            Some(Did::Wrote(line)) => return self.read(&line),
            Some(Did::WroteTooLong) => Failure::TooMuch,
            Some(Did::Ended(ended)) => self.why(&ended),
            None => Failure::Left,
        };
        self.over(Over::Failed(over));
    }

    fn why(&self, ended: &Ended) -> Failure {
        match ended.why {
            Why::Itself => {
                // What it wrote as errors can hold an email or a path, so the
                // log has only that there was something.
                tracing::warn!(
                    "An AI engine ended by itself (code {:?}, {} bytes of errors)",
                    ended.code,
                    ended.errors.len()
                );
                self.reader.left()
            }
            Why::Stopped => Failure::Ended,
            Why::TooLongInTime => Failure::TooLong,
            Why::TooMuchOutput => Failure::TooMuch,
        }
    }

    fn read(&mut self, line: &[u8]) {
        for said in self.reader.read(line) {
            let event = match said {
                Said::Tell(line) => {
                    self.tell(vec![line]);
                    continue;
                }
                Said::Confirmed => {
                    self.confirmed = true;
                    continue;
                }
                Said::Broke(breach) => return self.over(Over::Broke(breach)),
                Said::Failed(failure) => return self.over(Over::Failed(failure)),
                // A reader that lets a word through before the tools are
                // confirmed has a fault, and the trader does not see the word.
                _ if !self.confirmed => return self.over(Over::Failed(Failure::Unclear)),
                Said::Session(session) => Event::Session(session),
                Said::Prose(text) => Event::Prose(text),
                Said::Thinking(text) => Event::Thinking(text),
                Said::Used(used) => Event::Used(used),
                Said::Finished => Event::Finished,
            };
            self.events.push_back(event);
        }
    }

    fn tell(&mut self, lines: Vec<String>) {
        let Some(running) = &self.running else {
            return;
        };
        if lines.iter().any(|line| running.tell(line).is_err()) {
            self.over(Over::Failed(Failure::Left));
        }
    }

    /// The program is ended here, before anybody hears why.
    fn over(&mut self, over: Over) {
        self.running = None;
        self.confirmed = false;
        self.events.push_back(Event::Over(over));
    }
}

fn no_bridge(what: &str, why: &io::Error) -> NotStarted {
    tracing::error!("The tools of an AI engine could not be {}: {}", what, why);
    NotStarted(NO_BRIDGE.into())
}

#[cfg(test)]
pub(crate) mod tests;
