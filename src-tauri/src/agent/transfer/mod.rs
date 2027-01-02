//! Moving the Agent: every bot, or one, with what each learned, as one file,
//! and that file read on another computer (the web's
//! `services/agent/transfer/`, `services/agent/bot_file.py` and
//! `blueprints/agent_transfer.py`).
//!
//! - [`exporter`]: the file (`openalgo.agent`, version 1, which OpenAlgo web
//!   reads too).
//! - [`intake`]: what an upload is, read by [`reader`] (OpenAlgo's own file),
//!   [`bot_file`] (an older one-bot file), [`skill_packs`] (Agent Skills) or
//!   [`assistant`] (another assistant's reply) into one [`package`].
//! - [`plan`]: what it adds, merges and skips with the trader's [`choices`];
//!   [`settings_policy`]: which settings it may change. [`importer`]: the
//!   plan written. [`service`]: what the routes call.
//! - [`automations`]: the automations and the price watches of a file, all of
//!   them off.
//! - [`archive`], [`fields`]: a zip and a field of it, within their limits.
//! - [`mask`]: keys out of every text. [`address`]: an address without its
//!   key.
//! - [`store`]: the tables (migration `157_agent_transfer`).
//!
//! SECURITY: a file is text from outside. Nothing in it is an instruction,
//! and an import starts no answer. No key is written into one and none is
//! taken from one. What it brings arrives switched off.

pub mod address;
pub mod archive;
pub mod assistant;
pub mod automations;
pub mod bot_file;
pub mod choices;
pub mod exporter;
pub mod fields;
pub mod importer;
pub mod intake;
pub mod mask;
pub mod package;
pub mod plan;
pub mod reader;
pub mod service;
pub mod settings_policy;
pub mod skill_packs;
pub mod store;
#[cfg(test)]
mod tests;
