//! AI engines: another company's AI program that the trader already has on
//! this computer, started by OpenAlgo Desktop to answer a chat.
//!
//! An engine is a stranger with a mind of its own. It is given OpenAlgo's
//! tools and nothing else, and what it does is checked from outside, line by
//! line, rather than believed. Where what lives:
//!
//! - `spec`: what OpenAlgo knows of an engine before it is found; `claude`:
//!   Claude Code. [`ALL`] has every engine there is.
//! - `programs/`: finding, starting and ending programs.
//! - `bridge/`: OpenAlgo's tools for an engine, for one answer.
//! - `protocol`: what each engine implements to be asked and read; `answer`:
//!   one answer, with its program, its bridge and its reader.
//! - `known`: what was found on this computer, with `sign_in` (whether its
//!   program says it is signed in) and `managed` (an administrator's rules).
//! - `safety/`: the safety test; `store`: its result and the trader's choices;
//!   `approved`: what a passed test holds for; `standing`: whether an engine
//!   may answer now, and the end of one that broke the rules.
//! - `rows`: an engine's models among the trader's.
//! - `turn`: a chat's turn on an engine (`agent::run::engine` reads its
//!   answer); `pins`: what a chat runs on.
//! - `page`: the Engines page.
//! - `owner`: [`Engines`], what the app holds of all this.
//!
//! Engines run in the desktop app only. The server build has the words for
//! the page and no code that starts a program: `programs` is not in it, and
//! `tests/it/server_binary.rs` looks at the built file.

#[cfg(feature = "desktop")]
pub mod answer;
#[cfg(feature = "desktop")]
mod approved;
#[cfg(feature = "desktop")]
pub mod bridge;
#[cfg(feature = "desktop")]
mod claude;
#[cfg(feature = "desktop")]
mod known;
#[cfg(feature = "desktop")]
mod managed;
#[cfg(feature = "desktop")]
mod owner;
pub mod page;
pub mod pins;
#[cfg(feature = "desktop")]
pub mod programs;
#[cfg(feature = "desktop")]
pub mod protocol;
pub mod rows;
#[cfg(feature = "desktop")]
mod safety;
#[cfg(feature = "desktop")]
mod sign_in;
#[cfg(feature = "desktop")]
pub mod spec;
#[cfg(feature = "desktop")]
mod standing;
#[cfg(feature = "desktop")]
mod store;
#[cfg(all(test, feature = "desktop"))]
pub(crate) mod testkit;
pub mod turn;

#[cfg(feature = "desktop")]
pub use owner::{start, Engines};
pub use rows::title;

/// What a server says of engines.
pub const DESKTOP_ONLY: &str =
    "AI engines run in OpenAlgo Desktop, on your own computer, and not on a server.";

/// Every engine OpenAlgo knows. An engine that is not among them is not
/// protected from files of instructions above its folder
/// (`programs::folder::Root::nothing_to_obey`).
#[cfg(feature = "desktop")]
static ALL: &[&spec::Spec] = &[&claude::SPEC];

#[cfg(test)]
mod tests;
