//! The mode a page's request is for.
//!
//! Telegram, the API or an AI client can switch OpenAlgo between Live and
//! Analyzer while the scalping page still shows the other mode. Its Close
//! of a sandbox position would then be a real order for a position the broker
//! never held, and a Live entry's stop would be saved for the sandbox. So the
//! page names the mode it shows, and nothing is sent or saved in the other.

use super::{err, mode_name, text, MODE_ANALYZE, MODE_LIVE};
use crate::services::core::{analyze_mode, Reply};
use crate::state::AppState;
use serde_json::{json, Map, Value};

/// The side (`true`: the sandbox) a request acts on: the stored mode, read
/// once per request. A request whose optional `mode` names the other one is
/// refused, and the refusal names the stored mode so that the page can show
/// it. Without `mode` the stored one stands.
pub(super) fn requested_side(ctx: &AppState, body: &Map<String, Value>) -> Result<bool, Reply> {
    let analyze = analyze_mode(ctx)?;
    let stored = mode_name(analyze);
    let shown = text(body, "mode");
    if shown.is_empty() || shown == stored {
        return Ok(analyze);
    }
    if shown != MODE_LIVE && shown != MODE_ANALYZE {
        return Err(err(400, format!("Invalid mode: {}", shown)));
    }
    let (now, page) = if analyze {
        ("Analyzer", "Live")
    } else {
        ("Live", "Analyzer")
    };
    let mut refusal = err(
        409,
        format!(
            "OpenAlgo is in {} mode now, and this page still showed {}. Nothing was sent. Check the page and try again.",
            now, page
        ),
    );
    refusal.body["mode"] = json!(stored);
    Err(refusal)
}
