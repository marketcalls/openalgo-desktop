//! The reads a card in an answer makes after it was drawn: its refresh, and
//! the small trend line beside a quote (the web's `services/agent/views.py`
//! and `view_reads.py`).
//!
//! - [`registry`]: what may be read, and the arguments each read takes.
//! - [`read`]: one read, run as the Agent's own read tool runs, with trading
//!   and web search off.
//! - [`connector`]: one read of a connector's tool, held to what the trader
//!   set for it.
//! - [`shapes`]: the answers a view gets in another shape than the tool's.
//! - [`state`]: what the trader picked in a view, kept with its answer.
//!
//! A card never orders: no tool that writes is in the registry, and the
//! context a read runs in could not place an order if one were.

pub mod connector;
pub mod read;
pub mod registry;
mod shapes;
pub mod state;
#[cfg(test)]
mod tests;
