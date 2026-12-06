//! The checks a chart setup save passes before anything is stored (web
//! `utils/chart_sync/document.py`).
//!
//! /trading saves its setup with `PUT /chart-sync/api/state`: the on-screen
//! grid as openalgo-charts' `WorkspacePayload`, the interval favourites, the
//! id-to-file map of the custom indicators it ran, and one drawings document
//! per (context, pane, instrument). [`parse_save_request`] turns that body
//! into a [`SaveRequest`] whose texts are ready to store and hash.
//!
//! What it guarantees, whatever the browser sent:
//!
//! - **Only the envelope refuses a save.** A body that is not a JSON object,
//!   an unknown mode or an envelope field of the wrong form is a 400; over
//!   1 MiB, 1,000 entries or 250,000 values a 413 ("split further").
//!   Everything inside a valid envelope is decided per part: the workspace,
//!   the preferences, the custom ids and each drawings entry are taken or
//!   skipped with a reason (`invalid`, `unsupported_version`, `too_large`).
//! - **No secrets** (rule version [`SCRUB_VERSION`]): private member names
//!   and every credential the desktop holds are removed and counted, never
//!   logged ([`walk`]).
//! - **No view and no alerts**: `alerts`, `drawings`, `viewport` and
//!   `barSpacing` leave every pane's `chart`.
//! - **Text that always stores**: the canonical text ([`super::tree`]).
//!
//! [`SCRUB_VERSION`]: super::SCRUB_VERSION

mod parts;
mod walk;

#[cfg(test)]
use parts::instrument_key;
pub(crate) use parts::{pane_instruments, workspace_fingerprint, PaneInstrument};
pub(crate) use walk::{scrub, scrub_ids};

use super::tree::{self, Node, ParseError};
use super::{limits, ChartSyncError, Key};
use chrono::{DateTime, Utc};
use serde::Serialize;

/// What became of one head part of the body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PartStatus {
    Present,
    TooLarge,
    Invalid,
    Absent,
}

/// `replace` (this browser's setup is the one), `first_run` (add only what
/// the store lacks) or `mirror` (the store holds exactly what is listed).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    Replace,
    FirstRun,
    Mirror,
}

/// One drawings document of the save, or a delete (`text` `None`).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Entry {
    pub(crate) context: String,
    pub(crate) pane: String,
    pub(crate) instrument: String,
    pub(crate) text: Option<String>,
    pub(crate) sha256: Option<String>,
    pub(crate) bytes: i64,
    pub(crate) empty: bool,
    /// First run after a replacement only: when the old store had taken
    /// this browser's copy, or `None`.
    pub(crate) acked_at: Option<DateTime<Utc>>,
}

impl Entry {
    pub(crate) fn key(&self) -> Key {
        (
            self.context.clone(),
            self.pane.clone(),
            self.instrument.clone(),
        )
    }
}

/// An entry the body named and the save did not take, with why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Skip {
    pub(crate) context: String,
    pub(crate) pane: String,
    pub(crate) instrument: String,
    pub(crate) reason: &'static str,
}

impl Skip {
    pub(crate) fn new(key: &Key, reason: &'static str) -> Self {
        Skip {
            context: key.0.clone(),
            pane: key.1.clone(),
            instrument: key.2.clone(),
            reason,
        }
    }

    pub(crate) fn key(&self) -> Key {
        (
            self.context.clone(),
            self.pane.clone(),
            self.instrument.clone(),
        )
    }
}

/// A part's stored text and its SHA-256.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PartText {
    pub(crate) text: String,
    pub(crate) sha: String,
}

/// A mirror save's `present`: per context, per pane, the instruments the
/// browser holds, in body order.
pub(crate) type Present = Vec<(String, Vec<(String, Vec<String>)>)>;

/// A save, checked and ready to merge.
#[derive(Debug, Clone)]
pub(crate) struct SaveRequest {
    pub(crate) mode: Mode,
    pub(crate) store_id: Option<String>,
    pub(crate) base_revision: Option<i64>,
    pub(crate) writer: String,
    pub(crate) library: String,
    pub(crate) workspace: Option<PartText>,
    pub(crate) workspace_context: Option<String>,
    pub(crate) workspace_panes: Vec<PaneInstrument>,
    pub(crate) workspace_status: PartStatus,
    pub(crate) preferences: Option<PartText>,
    pub(crate) preferences_status: PartStatus,
    pub(crate) custom_ids: Option<PartText>,
    pub(crate) custom_ids_status: PartStatus,
    pub(crate) entries: Vec<Entry>,
    pub(crate) skipped: Vec<Skip>,
    pub(crate) present: Present,
    pub(crate) delete_contexts: Vec<String>,
    pub(crate) removed_private: usize,
    pub(crate) removed_credentials: usize,
}

/// A save's body read as JSON, before any credential is known: what the
/// route's extractor hands the service.
pub(crate) struct SaveBody {
    body: Node,
    /// The text it was read from (lone surrogates repaired), for the cheap
    /// path of the credential search.
    source: String,
}

/// Read one save's body: at most 1 MiB, a JSON object of at most 250,000
/// values. Errors: 413 `request_too_large`; 400 `malformed`.
pub(crate) fn read_body(raw: &[u8]) -> Result<SaveBody, ChartSyncError> {
    if raw.len() > limits::REQUEST {
        return Err(ChartSyncError::too_large());
    }
    let repaired = tree::repair_lone_surrogates(raw).into_owned();
    let source = String::from_utf8(repaired).map_err(|_| ChartSyncError::malformed())?;
    match tree::parse(source.as_bytes(), Some(limits::NODES)) {
        Ok(body @ Node::Object(_)) => Ok(SaveBody { body, source }),
        Ok(_) | Err(ParseError::Malformed) => Err(ChartSyncError::malformed()),
        Err(ParseError::TooLarge) => Err(ChartSyncError::too_large()),
    }
}

/// Check one save's body.
///
/// `secrets` is every credential the desktop holds; each value or name
/// holding one is removed and counted.
///
/// Errors: 413 `request_too_large` over 1,000 entries; 400 `malformed` for
/// an envelope that is not a save.
pub(crate) fn check_save(saved: SaveBody, secrets: &[&str]) -> Result<SaveRequest, ChartSyncError> {
    let SaveBody { mut body, source } = saved;
    let usable = walk::usable(secrets);
    let scan = walk::Secrets::prepared(walk::to_scan(&source, &usable));
    drop(source);
    let walked = walk::walk(&mut body, &scan)?;
    let envelope = parts::envelope(&body, &usable)?;
    let acked = parts::read_acked_at(&body, envelope.mode)?;
    let (entries, skipped) = parts::read_drawings(&body, &acked, &walked.too_deep)?;
    let present = parts::read_present(&body, envelope.mode)?;
    let delete_contexts = parts::read_delete_contexts(&body)?;
    let context = envelope.context;
    let workspace = parts::read_workspace(&mut body, context.as_deref(), &walked.too_deep);
    let (preferences, preferences_status) = parts::read_preferences(&body, &walked.too_deep);
    let (custom_ids, custom_ids_status) = parts::read_custom_ids(&body);
    Ok(SaveRequest {
        mode: envelope.mode,
        store_id: envelope.store_id,
        base_revision: envelope.base_revision,
        writer: envelope.writer,
        library: envelope.library,
        workspace: workspace.text,
        workspace_context: context,
        workspace_panes: workspace.panes,
        workspace_status: workspace.status,
        preferences,
        preferences_status,
        custom_ids,
        custom_ids_status,
        entries,
        skipped,
        present,
        delete_contexts,
        removed_private: walked.removed_private,
        removed_credentials: walked.removed_credentials + envelope.removed_credentials,
    })
}

#[cfg(test)]
mod tests;
