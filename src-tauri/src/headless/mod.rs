//! The `openalgo-server` command line: OpenAlgo with no window
//! (docs/server-build.md, W2), on Linux, Windows and macOS alike.
//!
//! | Command  | What it does |
//! |----------|--------------|
//! | `serve`  | open the data folder and run the app's server, feed and services until stopped ([`serve`]) |
//! | `config` | show or set the public addresses while the server is stopped ([`settings`]) |
//! | `status` | whether a server has the folder open, and whether it is waiting for a sign-in ([`status`]); with `--health`, the container healthcheck |
//! | `setup`, `reset` | refused with a sentence until the account set-up from the command line lands (W6) |
//! | `mcp`    | the MCP stdio server for AI clients, as `openalgo-desktop mcp` |
//!
//! Everything comes from flags: no environment variable and no `.env`
//! (the plan's open question 8), and no secret is ever a flag. `--data` is
//! required, so a server never falls back to a folder nobody chose. As on
//! the desktop, the keys stay locked after every start until the trader
//! signs in.

mod cli;
mod serve;
mod settings;
mod status;

use cli::Command;
use std::io::Write;
use std::process::ExitCode;

/// Exit code for a command line that could not be read.
const USAGE_ERROR: u8 = 2;

/// Run `openalgo-server` with its command line (`args[0]` is the program).
pub fn main(args: &[String]) -> ExitCode {
    let command = match cli::parse(args.get(1..).unwrap_or_default()) {
        Ok(c) => c,
        Err(e) => {
            refuse(&format!("{}\n\n{}", e, cli::USAGE));
            return ExitCode::from(USAGE_ERROR);
        }
    };
    match command {
        Command::Help => say(cli::USAGE),
        Command::Version => say(&format!("openalgo-server {}", env!("CARGO_PKG_VERSION"))),
        Command::Serve(a) => serve::run(a),
        Command::Config { data, change } => settings::run(&data, change),
        Command::Status { data, http } => status::run(&data, http),
        Command::Health { http } => status::health(http),
        Command::Setup { data } | Command::Reset { data } => {
            refuse(&format!(
                "{} Nothing was changed in {}.",
                NOT_YET,
                data.display()
            ));
            ExitCode::FAILURE
        }
        Command::Mcp(rest) => {
            let code = crate::mcp::stdio::main(&rest);
            ExitCode::from(u8::try_from(code).unwrap_or(1))
        }
    }
}

/// `setup` and `reset` wait for the account set-up from the command line
/// (docs/server-build.md, W6).
const NOT_YET: &str = "Creating or resetting the OpenAlgo account from the command line is not \
available in this build yet. To create the account, start the server and open its page in a \
browser on this computer (for example http://127.0.0.1:5000).";

/// A line for the operator on standard output.
fn say(text: &str) -> ExitCode {
    let mut out = std::io::stdout();
    match writeln!(out, "{}", text).and_then(|_| out.flush()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}

/// A refusal or failure for the operator on standard error.
fn refuse(text: &str) {
    let mut err = std::io::stderr();
    let _ = writeln!(err, "{}", text).and_then(|_| err.flush());
}
