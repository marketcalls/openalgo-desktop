//! The operator's terminal for `setup`, `reset` and `two-factor`: answers
//! typed at the prompt, passwords without echo. Only a terminal is
//! accepted: the authenticator's key and QR code are shown only on a
//! terminal, never written to a pipe or a file that keeps them (security
//! audit 2026-12-21, L5). A password never comes from an argument or the
//! environment, so it cannot end up in a shell history, a process list or a
//! unit file; the one pipe that carries one is a scripted setup's standard
//! input, asked for by name (`--password-stdin`), which shows no key.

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
        "openalgo-server {} asks for the password on the terminal and shows the authenticator's \
         key there, so run it in one, with its input and output on the terminal (for example \
         over SSH, or with docker compose run --rm -it). It never reads a password from an \
         argument or the environment, and never writes the key to a pipe or a file. Nothing was \
         changed.",
        command
    )
}

/// Said when the operator ended the input (Ctrl+D) at a prompt.
const INPUT_ENDED: &str = "The input ended before every answer was given. Nothing was changed.";

/// Standard input and output, when standard input is a terminal.
pub(super) struct Tty;

impl Tty {
    /// The terminal, or the sentence refusing to run without one: input
    /// and output both on it.
    pub(super) fn open(command: &str) -> Result<Self, String> {
        if std::io::stdin().is_terminal() && std::io::stdout().is_terminal() && no_echo_supported()
        {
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

/// A scripted setup's password (`setup --password-stdin`): one line of
/// standard input, from a pipe, or typed without echo on a terminal. Never
/// an argument or the environment, so it shows in no process list or
/// shell history.
pub(super) fn password_from_stdin() -> Result<Secret, String> {
    if std::io::stdin().is_terminal() {
        return Tty.secret("Password (not shown): ");
    }
    Tty::read().map(Secret::new)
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
/// the terminal's settings come back when it is dropped, and also when a
/// signal that ends the process (Ctrl+C, Ctrl+\, a hang-up, SIGTERM)
/// arrives meanwhile: the process then ends before any drop runs, and
/// would leave the operator's shell typing blind ([`Trap`]).
#[cfg(any(target_os = "linux", target_os = "macos"))]
struct EchoOff {
    saved: libc::termios,
    _trap: Trap,
}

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
        let trap = Trap::set(saved)?;
        let mut quiet = saved;
        quiet.c_lflag &= !libc::ECHO;
        quiet.c_lflag |= libc::ECHONL;
        // SAFETY: `quiet` is a valid termios read from this terminal.
        if unsafe { libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &quiet) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(Self { saved, _trap: trap })
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
impl Drop for EchoOff {
    fn drop(&mut self) {
        // SAFETY: the settings this terminal had before, read by `new`.
        unsafe {
            libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &self.saved);
        }
        // `_trap` is dropped after this: the handlers go back to what they
        // were once the settings are back.
    }
}

/// The signals that end the process while a password is typed.
#[cfg(any(target_os = "linux", target_os = "macos"))]
const ENDING_SIGNALS: [libc::c_int; 4] = [libc::SIGINT, libc::SIGTERM, libc::SIGHUP, libc::SIGQUIT];

/// The terminal settings [`restore_and_end`] puts back, readable from a
/// signal handler without a lock.
#[cfg(any(target_os = "linux", target_os = "macos"))]
struct SavedSettings(std::cell::UnsafeCell<std::mem::MaybeUninit<libc::termios>>);

// SAFETY: written only by `Trap::set` while `ARMED` is false (one prompt at
// a time: the commands are single-threaded at their prompts), and read by
// the handler only once `ARMED` is true, which `Trap::set` stores after the
// write (SeqCst), and before any handler that reads it is installed.
#[cfg(any(target_os = "linux", target_os = "macos"))]
unsafe impl Sync for SavedSettings {}

#[cfg(any(target_os = "linux", target_os = "macos"))]
static SAVED: SavedSettings =
    SavedSettings(std::cell::UnsafeCell::new(std::mem::MaybeUninit::uninit()));

/// Whether [`SAVED`] holds the settings to put back.
#[cfg(any(target_os = "linux", target_os = "macos"))]
static ARMED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The handler while a password is typed: the terminal's settings back,
/// then the signal's own default action (the process ends as it would
/// have). Only async-signal-safe calls: tcsetattr, signal, raise.
#[cfg(any(target_os = "linux", target_os = "macos"))]
extern "C" fn restore_and_end(sig: libc::c_int) {
    if ARMED.load(std::sync::atomic::Ordering::SeqCst) {
        // SAFETY: `SAVED` holds a whole termios whenever `ARMED` is true.
        unsafe {
            libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, (*SAVED.0.get()).as_ptr());
        }
    }
    // SAFETY: the default action for `sig`, then `sig` again, which now
    // ends the process.
    unsafe {
        libc::signal(sig, libc::SIG_DFL);
        libc::raise(sig);
    }
}

/// [`restore_and_end`] installed for [`ENDING_SIGNALS`] while it lives;
/// the earlier handlers come back when it is dropped. A signal the process
/// ignores (a hang-up under nohup) stays ignored.
#[cfg(any(target_os = "linux", target_os = "macos"))]
struct Trap {
    previous: Vec<(libc::c_int, libc::sigaction)>,
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
impl Trap {
    fn set(saved: libc::termios) -> std::io::Result<Self> {
        use std::sync::atomic::Ordering;
        // SAFETY: no handler reads `SAVED` while `ARMED` is false (see
        // `SavedSettings`).
        unsafe {
            (*SAVED.0.get()).write(saved);
        }
        ARMED.store(true, Ordering::SeqCst);
        let mut trap = Trap {
            previous: Vec::with_capacity(ENDING_SIGNALS.len()),
        };
        for sig in ENDING_SIGNALS {
            // SAFETY: all zeroes is a valid sigaction (default handler, no
            // flags); the handler and the empty mask are set below.
            let mut action: libc::sigaction = unsafe { std::mem::zeroed() };
            action.sa_sigaction =
                restore_and_end as extern "C" fn(libc::c_int) as libc::sighandler_t;
            // SAFETY: `action.sa_mask` is a sigset_t owned here.
            unsafe { libc::sigemptyset(&mut action.sa_mask) };
            // SAFETY: as above, filled in by the call.
            let mut old: libc::sigaction = unsafe { std::mem::zeroed() };
            // SAFETY: both point to valid sigaction structs for the call.
            if unsafe { libc::sigaction(sig, &action, &mut old) } != 0 {
                // `trap` puts back the handlers set so far.
                return Err(std::io::Error::last_os_error());
            }
            if old.sa_sigaction == libc::SIG_IGN {
                // SAFETY: `old` is the disposition the call just returned.
                unsafe { libc::sigaction(sig, &old, std::ptr::null_mut()) };
            } else {
                trap.previous.push((sig, old));
            }
        }
        Ok(trap)
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
impl Drop for Trap {
    fn drop(&mut self) {
        for (sig, old) in self.previous.iter().rev() {
            // SAFETY: `old` is the disposition `set` read for `sig`.
            unsafe { libc::sigaction(*sig, old, std::ptr::null_mut()) };
        }
        ARMED.store(false, std::sync::atomic::Ordering::SeqCst);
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

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
mod tests {
    use super::*;

    /// The handler `sig` has now.
    fn handler_of(sig: libc::c_int) -> libc::sighandler_t {
        // SAFETY: all zeroes is a valid sigaction, filled in by the call.
        let mut now: libc::sigaction = unsafe { std::mem::zeroed() };
        // SAFETY: a null new action only reads the current one into `now`.
        assert_eq!(
            unsafe { libc::sigaction(sig, std::ptr::null(), &mut now) },
            0
        );
        now.sa_sigaction
    }

    /// While a password is typed, an ending signal puts the terminal's
    /// settings back first; afterwards the earlier handlers are back and
    /// nothing is armed.
    #[test]
    fn the_trap_covers_the_prompt_and_then_steps_aside() {
        let before = ENDING_SIGNALS.map(handler_of);
        // SAFETY: all zeroes is a valid termios; the handler never runs in
        // this test.
        let settings: libc::termios = unsafe { std::mem::zeroed() };
        let trap = Trap::set(settings).unwrap();
        let ours = restore_and_end as extern "C" fn(libc::c_int) as libc::sighandler_t;
        for (sig, was) in ENDING_SIGNALS.iter().zip(before) {
            let expected = if was == libc::SIG_IGN {
                libc::SIG_IGN
            } else {
                ours
            };
            assert_eq!(handler_of(*sig), expected, "signal {}", sig);
        }
        assert!(ARMED.load(std::sync::atomic::Ordering::SeqCst));
        drop(trap);
        assert_eq!(ENDING_SIGNALS.map(handler_of), before);
        assert!(!ARMED.load(std::sync::atomic::Ordering::SeqCst));
    }
}
