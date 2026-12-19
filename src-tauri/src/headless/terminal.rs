//! The operator's terminal for `setup` and `reset`: answers typed at the
//! prompt, passwords without echo. Only a terminal is accepted: a password
//! never comes from a pipe, a file, an argument or the environment, so it
//! cannot end up in a shell history, a process list or a unit file.

use crate::security::Secret;
use std::io::{BufRead, IsTerminal, Write};

/// What `setup` and `reset` ask through. The real one is [`Tty`]; tests
/// script the answers.
pub(super) trait Terminal {
    /// A line the operator types, shown as typed.
    fn line(&mut self, prompt: &str) -> Result<String, String>;
    /// A line the operator types, not shown (a password).
    fn secret(&mut self, prompt: &str) -> Result<Secret, String>;
    /// Text for the operator.
    fn tell(&mut self, text: &str);
}

/// Said when standard input is not a terminal.
pub(super) fn not_a_terminal(command: &str) -> String {
    format!(
        "openalgo-server {} asks for the password on the terminal, so run it in one (for example \
         over SSH, or with docker compose exec -it). It never reads a password from a pipe, a \
         file, an argument or the environment. Nothing was changed.",
        command
    )
}

/// Said when the operator ended the input (Ctrl+D) at a prompt.
const INPUT_ENDED: &str = "The input ended before every answer was given. Nothing was changed.";

/// Standard input and output, when standard input is a terminal.
pub(super) struct Tty;

impl Tty {
    /// The terminal, or the sentence refusing to run without one.
    pub(super) fn open(command: &str) -> Result<Self, String> {
        if std::io::stdin().is_terminal() && no_echo_supported() {
            Ok(Tty)
        } else {
            Err(not_a_terminal(command))
        }
    }

    fn prompt(prompt: &str) {
        let mut out = std::io::stdout();
        let _ = write!(out, "{}", prompt).and_then(|_| out.flush());
    }

    fn read() -> Result<String, String> {
        let mut text = String::new();
        match std::io::stdin().lock().read_line(&mut text) {
            Ok(0) => Err(INPUT_ENDED.into()),
            Ok(_) => {
                let end = text.trim_end_matches(['\n', '\r']).len();
                text.truncate(end);
                Ok(text)
            }
            Err(e) => {
                tracing::debug!("Terminal read failed: {}", e);
                Err(INPUT_ENDED.into())
            }
        }
    }
}

impl Terminal for Tty {
    fn line(&mut self, prompt: &str) -> Result<String, String> {
        Self::prompt(prompt);
        Self::read()
    }

    fn secret(&mut self, prompt: &str) -> Result<Secret, String> {
        Self::prompt(prompt);
        let quiet = EchoOff::new().map_err(|e| {
            tracing::debug!("Could not hide the typing: {}", e);
            "OpenAlgo could not hide the password while it is typed, so it was not asked for. \
             Nothing was changed."
                .to_string()
        })?;
        let read = Self::read();
        drop(quiet);
        read.map(Secret::new)
    }

    fn tell(&mut self, text: &str) {
        let mut out = std::io::stdout();
        let _ = writeln!(out, "{}", text).and_then(|_| out.flush());
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn no_echo_supported() -> bool {
    true
}

/// The server build targets Linux (and builds on macOS); elsewhere the
/// password cannot be hidden, so it is never asked for.
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn no_echo_supported() -> bool {
    false
}

/// Echo off on standard input while it lives (the newline still shows);
/// the terminal's settings come back when it is dropped.
#[cfg(any(target_os = "linux", target_os = "macos"))]
struct EchoOff(libc::termios);

#[cfg(any(target_os = "linux", target_os = "macos"))]
impl EchoOff {
    fn new() -> std::io::Result<Self> {
        let mut saved = std::mem::MaybeUninit::<libc::termios>::uninit();
        // SAFETY: tcgetattr writes a whole termios into `saved` when it
        // returns 0, and reads nothing from it.
        if unsafe { libc::tcgetattr(libc::STDIN_FILENO, saved.as_mut_ptr()) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        // SAFETY: initialised by the successful tcgetattr above.
        let saved = unsafe { saved.assume_init() };
        let mut quiet = saved;
        quiet.c_lflag &= !libc::ECHO;
        quiet.c_lflag |= libc::ECHONL;
        // SAFETY: `quiet` is a valid termios read from this terminal.
        if unsafe { libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &quiet) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(Self(saved))
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
impl Drop for EchoOff {
    fn drop(&mut self) {
        // SAFETY: the settings this terminal had before, read by `new`.
        unsafe {
            libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &self.0);
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
struct EchoOff;

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
impl EchoOff {
    fn new() -> std::io::Result<Self> {
        Err(std::io::Error::other("no terminal control on this system"))
    }
}
