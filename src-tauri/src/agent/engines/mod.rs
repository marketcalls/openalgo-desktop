//! AI engines: another company's AI program that the trader already has on
//! this computer, started by OpenAlgo Desktop to answer a chat.
//!
//! An engine is a stranger with a mind of its own. It is given OpenAlgo's
//! tools and nothing else, and what it does is checked from outside, line by
//! line, rather than believed. Where what lives:
//!
//! - `spec`: what OpenAlgo knows of an engine before it is found.
//! - `programs/`: finding, starting and ending programs.
//! - `owner`: [`Engines`], what the app holds of all this.
//!
//! Engines run in the desktop app only. The server build has the words for
//! the page and no code that starts a program: `programs` is not in it, and
//! `tests/it/server_binary.rs` looks at the built file.

#[cfg(feature = "desktop")]
mod owner;
#[cfg(feature = "desktop")]
pub mod programs;
#[cfg(feature = "desktop")]
pub mod spec;

#[cfg(feature = "desktop")]
pub use owner::{start, Engines};

#[cfg(test)]
mod tests;
