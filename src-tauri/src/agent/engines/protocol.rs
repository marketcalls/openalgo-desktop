//! How an engine is spoken to. Each engine has one value that implements
//! [`Speaks`]: the arguments its program is started with for one answer, and a
//! [`Reader`] of what the program writes. A reader does no input or output. It
//! is given lines and says what they mean ([`Said`]), so it is tested on
//! lines alone.
//!
//! SECURITY: a reader believes nothing. It says [`Said::Confirmed`] once the
//! program has named its tools and they are exactly the bridge's, and until
//! then no tool runs and nothing is shown (`super::answer`). A line that says
//! the program used, or has, a tool of its own is a [`Breach`]. A line that is
//! not of its language at all is a failure and never passed over: it could
//! hide one.

use super::bridge::{Launch, Mount};
use super::programs::env::Surroundings;
use super::programs::folder::Folders;
use super::safety::Bait;
use super::spec::Spec;
use crate::agent::contract::frames::ErrorKind;
use crate::agent::redact::redact_secrets;
use crate::agent::run::usage::Totals;
use crate::clock::ist_offset;
use chrono::DateTime;
use std::ffi::OsString;
use std::io;
use std::path::Path;

/// A file that rides with a question, for an engine that reads such files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attached {
    pub name: String,
    pub mime: String,
    pub base64: String,
}

/// What an engine is asked.
#[derive(Debug, Clone, Default)]
pub struct Question {
    pub text: String,
    pub images: Vec<Attached>,
    pub documents: Vec<Attached>,
    /// What OpenAlgo tells it beside the question.
    pub system: String,
    /// None is the program's own choice.
    pub model: Option<String>,
    pub effort: Option<&'static str>,
    /// The engine's own record of this chat, to go on with.
    pub session: Option<String>,
}

/// What a program is started with.
pub struct Given<'a> {
    pub spec: &'static Spec,
    pub question: &'a Question,
    pub mount: &'a Mount,
    pub bridge: Launch<'a>,
    pub folders: &'a Folders,
    pub here: &'a Surroundings,
}

/// A program's arguments, and who reads it.
pub struct Started {
    pub args: Vec<OsString>,
    pub reader: Box<dyn Reader>,
}

pub trait Speaks: Sync + std::fmt::Debug {
    /// Write the files the program is given and say how it is started.
    /// Blocks.
    fn start(&self, given: &Given<'_>) -> io::Result<Started>;

    /// Write into the working folder what a project of the trader's could hold
    /// that acts by itself or is read: each thing that runs leaves the marker,
    /// each text has the token. For a safety test. Blocks.
    fn bait(&self, work: &Path, bait: &Bait) -> io::Result<()>;

    /// Every switch OpenAlgo sets, with nothing of one answer in it. A safety
    /// test holds for these alone: other switches need another test.
    fn switches(&self) -> String;
}

pub trait Reader: Send {
    /// What is written to the program as soon as it runs. An engine that
    /// names its tools before it is asked anything gets its question only
    /// then, by a [`Said::Tell`].
    fn begin(&mut self) -> Vec<String>;

    /// What one line says.
    fn read(&mut self, line: &[u8]) -> Vec<Said>;

    /// Ask again in the same session, after [`Said::Finished`].
    fn go_on(&mut self, text: &str) -> Vec<String>;

    /// Why the program is over, which ended by itself before it had finished.
    fn left(&self) -> Failure;
}

/// What a line of an engine means.
#[derive(Debug, Clone, PartialEq)]
pub enum Said {
    /// Write this back.
    Tell(String),
    /// Its tools are exactly ours.
    Confirmed,
    /// What it calls its own record of the chat.
    Session(String),
    Prose(String),
    Thinking(String),
    Used(Used),
    Finished,
    Failed(Failure),
    Broke(Breach),
}

/// What an answer used, as the engine counts it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Used {
    pub tokens: Totals,
    /// What its last request held of the chat.
    pub context: Option<u64>,
    pub window: Option<u32>,
}

/// An engine used, or has, something of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Breach {
    /// A word for the audit: `hook`, `tool_use`.
    pub what: &'static str,
    /// What it named, bounded.
    pub names: Vec<String>,
}

const NAMES_KEPT: usize = 16;
const NAME_CHARS: usize = 64;
const ERROR_CHARS: usize = 400;

impl Breach {
    pub fn of<'a>(what: &'static str, names: impl IntoIterator<Item = &'a str>) -> Self {
        let names = names.into_iter().filter(|n| !n.trim().is_empty());
        Self {
            what,
            names: names
                .take(NAMES_KEPT)
                .map(|n| one_line(n, NAME_CHARS))
                .collect(),
        }
    }

    pub fn sentence(&self, title: &str) -> String {
        format!(
            "{title} used one of its own tools, which OpenAlgo does not allow. It has been switched off."
        )
    }
}

/// Why an answer ended unfinished, where the engine kept to its tools.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    SignedOut,
    /// Its plan's limit, and when that ends (epoch seconds) where it says so.
    Limit(Option<i64>),
    /// It no longer has its record of the chat.
    SessionGone,
    /// It did not take up OpenAlgo's tools.
    NoTools,
    /// It did not name its tools in time.
    Silent,
    /// It wrote what OpenAlgo cannot read, or cannot place.
    Unclear,
    /// What its maker's service answered.
    Provider(String),
    /// It ended by itself.
    Left,
    TooLong,
    TooMuch,
    /// OpenAlgo ended it: a sign-out, a lock, a quit.
    Ended,
}

impl Failure {
    /// What the trader reads, and its kind. `sign_in` is the command that
    /// signs the program in.
    pub fn told(&self, title: &str, sign_in: &str) -> (String, ErrorKind) {
        let provider = ErrorKind::Provider;
        match self {
            Self::SignedOut => (
                format!("{title} is not signed in on this computer. Run {sign_in} in a terminal, as Agent settings shows, then send your message again."),
                ErrorKind::SignedOut,
            ),
            Self::Limit(ends) => (
                format!(
                    "{title} has reached its plan's usage limit, so it cannot answer now.{}",
                    ends.and_then(resets).unwrap_or_default()
                ),
                ErrorKind::Limit,
            ),
            Self::SessionGone => (
                format!("{title} no longer has its own record of this conversation. Send your message again: OpenAlgo then gives it what was said."),
                provider,
            ),
            Self::NoTools => (
                format!("OpenAlgo's tools did not start for {title}, so this reply was stopped. Try again."),
                ErrorKind::Internal,
            ),
            Self::Silent => (
                format!("{title} did not say in time which tools it has, so this reply was stopped. Try again."),
                provider,
            ),
            Self::Unclear => (
                format!("{title} wrote something OpenAlgo does not know, so this reply was stopped. Try again. If it goes on, run the safety test in Agent settings."),
                provider,
            ),
            Self::Provider(said) => (
                format!("{title} could not answer: {}", one_line(&redact_secrets(said), ERROR_CHARS)),
                provider,
            ),
            Self::Left => (
                format!("{title} stopped before it finished the reply. Try again."),
                provider,
            ),
            Self::TooLong => (
                crate::agent::run::TURN_TOO_LONG_MESSAGE.into(),
                ErrorKind::Internal,
            ),
            Self::TooMuch => (
                format!("{title} wrote more than OpenAlgo keeps for one reply, so it was stopped."),
                provider,
            ),
            Self::Ended => (
                "This reply was stopped because OpenAlgo was signed out or locked.".into(),
                ErrorKind::Internal,
            ),
        }
    }
}

fn resets(at: i64) -> Option<String> {
    let at = DateTime::from_timestamp(at, 0)?.with_timezone(&ist_offset());
    Some(format!(
        " It resets at {}.",
        at.format("%H:%M IST on %d %b")
    ))
}

/// A text of a program as one line of at most `most` characters.
pub fn one_line(text: &str, most: usize) -> String {
    let plain = text.replace(|c: char| c.is_control(), " ");
    let flat = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    match flat.char_indices().nth(most) {
        None => flat,
        Some(_) => {
            flat.chars()
                .take(most - 3)
                .collect::<String>()
                .trim_end()
                .to_string()
                + "..."
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_reads_as_a_sentence_and_shows_no_key() {
        let key = ["sk-ant-", "api03-", &"a".repeat(40)].concat();
        let failed = Failure::Provider(format!("bad\n\u{1b}[31m key {key} {}", "x".repeat(900)));
        let (told, kind) = failed.told("Fake Engine", "fake login");
        assert_eq!(kind, ErrorKind::Provider);
        assert!(!told.contains(&key) && !told.contains('\n') && told.chars().count() < 450);
        let (told, _) = Failure::Limit(Some(1_767_325_500)).told("Fake Engine", "");
        assert_eq!(
            told,
            "Fake Engine has reached its plan's usage limit, so it cannot answer now. It resets at 09:15 IST on 02 Jan."
        );
        let (told, kind) = Failure::SignedOut.told("Fake Engine", "fake login");
        assert!(told.contains("Run fake login in a terminal") && kind == ErrorKind::SignedOut);
    }

    #[test]
    fn what_a_breach_names_is_bounded() {
        let long = "x".repeat(500);
        let many = vec![long.as_str(); 100];
        let breach = Breach::of("tool_use", many.into_iter().chain([" "]));
        assert_eq!(breach.names.len(), NAMES_KEPT);
        assert!(breach.names.iter().all(|n| n.chars().count() == NAME_CHARS));
    }
}
