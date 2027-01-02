//! What the Agent's pages update on, pushed on the app's Socket.IO
//! connection (the web's `services/agent/events.py`, openalgo#2633).
//!
//! An event names what changed and never carries the data: the page asks its
//! route again, so no event holds a secret, an account or a message, and one
//! that is missed costs only freshness (the page asks every route again each
//! time the socket connects). Only signed-in connections are pushed to.
//!
//! `agent_conversations` `{"conversation_id": int, "running": bool}`: an
//! answer started or ended in that conversation; with `"written": "report"`
//! an automation's report was written into it. `agent_queue`
//! `{"conversation_id": int}`: what waits there changed. `agent_status`
//! `{"conversation_id": int, "step": str}`: the kind of step a running answer
//! is on, one fixed word ([`Step`]), so it holds no data either. `agent_bots`
//! `{}`: a bot was made, changed or deleted. `agent_inbox` `{}`: what waits
//! on the trader changed. `agent_check_backs` `{"conversation_id": int}`: when
//! a bot comes back to that chat changed. `agent_watches`
//! `{"conversation_id": int}`: what a bot watches for there changed. `agent_routines`
//! `{}`: an automation or a run of one changed. `agent_channels` `{}`: a chat
//! app was paired, switched or unpaired. `agent_engines` `{}`: what is known of
//! an AI engine, or its safety test, changed. The web's other events come with the
//! parts they speak of.

use crate::agent::contract::frames::Step;
use crate::state::AppState;
use serde_json::json;

/// The web's `events.CONVERSATIONS`.
pub const CONVERSATIONS: &str = "agent_conversations";

/// The web's `events.BOTS`.
pub const BOTS: &str = "agent_bots";

/// A bot was made, changed or deleted.
pub fn bots_changed(app: &AppState) {
    app.ui.emit_signed_in(None, BOTS, &json!({}));
}

/// The web's `events.INBOX`.
pub const INBOX: &str = "agent_inbox";

/// An item of the Inbox was opened, brought up to date or settled.
pub fn inbox_changed(app: &AppState) {
    app.ui.emit_signed_in(None, INBOX, &json!({}));
}

/// The web's `events.ROUTINES`.
pub const ROUTINES: &str = "agent_routines";

/// An automation was made, changed or deleted, or one of its runs started or
/// ended.
pub fn routines_changed(app: &AppState) {
    app.ui.emit_signed_in(None, ROUTINES, &json!({}));
}

/// The web's `events.CHECK_BACKS`.
pub const CHECK_BACKS: &str = "agent_check_backs";

/// A check-back of a chat was set, changed, started or given up.
pub fn check_backs_changed(app: &AppState, conversation: i64) {
    let what = json!({"conversation_id": conversation});
    app.ui.emit_signed_in(None, CHECK_BACKS, &what);
}

/// The web's `events.WATCHES`.
pub const WATCHES: &str = "agent_watches";

/// A watch of a chat was set, changed, met or ended, or its price moved.
pub fn watches_changed(app: &AppState, conversation: i64) {
    let what = json!({"conversation_id": conversation});
    app.ui.emit_signed_in(None, WATCHES, &what);
}

/// The web's `events.CHANNELS`.
pub const CHANNELS: &str = "agent_channels";

/// A chat app was paired, switched or unpaired, from a page or from the app.
pub fn channels_changed(app: &AppState) {
    app.ui.emit_signed_in(None, CHANNELS, &json!({}));
}

/// An answer started (`running`) or ended in a conversation.
pub fn turn_changed(app: &AppState, conversation: i64, running: bool) {
    let what = json!({"conversation_id": conversation, "running": running});
    app.ui.emit_signed_in(None, CONVERSATIONS, &what);
}

/// An automation's report was written into a conversation, which no answer
/// there wrote.
pub fn report_written(app: &AppState, conversation: i64) {
    let what = json!({"conversation_id": conversation, "running": false, "written": "report"});
    app.ui.emit_signed_in(None, CONVERSATIONS, &what);
}

/// The web's `events.QUEUE`.
pub const QUEUE: &str = "agent_queue";

/// A message was sent to a conversation that answers, or left its list.
pub fn queue_changed(app: &AppState, conversation: i64) {
    let what = json!({"conversation_id": conversation});
    app.ui.emit_signed_in(None, QUEUE, &what);
}

/// The web's `events.STATUS`.
pub const STATUS: &str = "agent_status";

/// A running answer went on to another kind of step.
pub fn status_changed(app: &AppState, conversation: i64, step: Step) {
    let what = json!({"conversation_id": conversation, "step": step});
    app.ui.emit_signed_in(None, STATUS, &what);
}

/// The web's `events.ENGINES`.
#[cfg(feature = "desktop")]
pub const ENGINES: &str = "agent_engines";

/// An AI engine was looked for, tested, switched or given a path, or broke
/// the rules.
#[cfg(feature = "desktop")]
pub fn engines_changed(app: &AppState) {
    app.ui.emit_signed_in(None, ENGINES, &json!({}));
}
