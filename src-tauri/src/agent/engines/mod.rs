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
//! - `owner`: [`Engines`], what the app holds of all this.
//!
//! Engines run in the desktop app only. The server build has the words for
//! the page and no code that starts a program: `programs` is not in it, and
//! `tests/it/server_binary.rs` looks at the built file.

#[cfg(feature = "desktop")]
pub mod answer;
#[cfg(feature = "desktop")]
pub mod bridge;
#[cfg(feature = "desktop")]
mod claude;
#[cfg(feature = "desktop")]
mod owner;
#[cfg(feature = "desktop")]
pub mod programs;
#[cfg(feature = "desktop")]
pub mod protocol;
#[cfg(feature = "desktop")]
pub mod spec;

#[cfg(feature = "desktop")]
pub use owner::{start, Engines};

/// Every engine OpenAlgo knows. An engine that is not among them is not
/// protected from files of instructions above its folder
/// (`programs::folder::Root::nothing_to_obey`).
#[cfg(feature = "desktop")]
static ALL: &[&spec::Spec] = &[&claude::SPEC];

#[cfg(test)]
mod tests;
