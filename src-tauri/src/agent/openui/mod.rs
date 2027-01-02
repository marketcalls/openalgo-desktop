//! What the server knows of a view the model wrote, before it is drawn.
//!
//! A view is a program in OpenUI Lang, which the browser runs with OpenUI's
//! own libraries. `render_ui` reads it here first ([`check`]), so a view that
//! may not be drawn reaches the model as a correction it can act on, and
//! never the trader as a blank card. Ported from the web's
//! `services/agent/openui_lang.py`, `openui_names.py`, `written_figures.py`,
//! `market_labels.py`, `web_sources.py` and the checks of `tools/openui.py`.
//!
//! Nothing here runs a program: it is read as a tree, and all that is made of
//! it is paid for beforehand from one budget ([`budget`]), so a program past a
//! limit is refused, never walked on. The browser, which does run it, holds
//! the same limit on what it makes (`vite/viewLanguage.ts`).

pub(super) mod budget;
mod check;
mod connectors;
pub(super) mod constant;
mod dashboard;
mod figure_text;
mod figures;
mod labels;
mod lex;
pub(super) mod library;
pub(super) mod names;
pub(super) mod parse;
mod reader;
pub(super) mod tree;
pub mod web_pages;
pub mod written;

pub use check::{check, Checked, UI_GUIDE_TOOL};
pub use connectors::ConnectorRead;

#[cfg(test)]
mod tests;
