//! Whether a page of a chat is shown, and whether it still reaches its
//! connector. Asked again for every page and every request, so what the
//! trader changed since is what counts:
//!
//! | After | The page |
//! | --- | --- |
//! | a sign-out | every route answers as to a stranger |
//! | the chat is deleted | is gone with it |
//! | the connector is deleted, switched off or taken from the bot | reaches nothing |
//! | external data is off | reaches nothing |
//! | the connector points to another server | is not shown and reaches nothing |
//! | its views are switched off | is not shown and reaches nothing |
//!
//! The mode and the kill switch change nothing here: both are about orders,
//! and no order, account read or setting is within a page's reach.
//!
//! The refusals are the web's, a chat of somebody else's answering as a
//! missing one. Everything here reads the database: call it off the runtime.

use super::store::{self, KeptPage};
use crate::agent::bots::service::of_turn;
use crate::agent::contract::tool::Surface;
use crate::agent::conversations::store::{get_conversation, Conversation};
use crate::agent::mcp::registry::{Connector, McpServerSpec};
use crate::agent::reply::Refusal;
use crate::agent::tools::mcp::GROUP;
use crate::error::AppError;
use crate::state::AppState;
use serde_json::{json, Value};
use std::sync::Arc;

pub const NOT_FOUND: &str = "That view is not in this chat.";
const CONNECTOR_GONE: &str = "This view's connector is no longer set up.";
const CONNECTOR_MOVED: &str =
    "This view's connector now points to another server, so the view cannot reach it.";
const BOT_UNREADABLE: &str = "This chat's bot could not be read.";
const CONNECTORS_OFF: &str = "Connectors are off for this chat, so its views cannot reach them.";
const NOT_CONNECTED: &str = "This view's connector is no longer connected to this chat.";
const FAILED: &str = "This request failed inside OpenAlgo. Try again shortly.";

/// The JSON-RPC codes a page is answered with.
pub const INVALID_PARAMS: i32 = -32602;
pub const METHOD_NOT_FOUND: i32 = -32601;
pub const REFUSED: i32 = -32000;

/// A refusal as the page is given it.
pub fn refused(status: u16, message: impl Into<String>, code: i32) -> Refusal {
    Refusal::new(status, message, Some(json!({ "code": code })))
}

pub fn not_found() -> Refusal {
    refused(404, NOT_FOUND, REFUSED)
}

pub fn failed(e: AppError) -> Refusal {
    tracing::error!("A connector's page in a chat could not be served: {}", e);
    refused(500, FAILED, REFUSED)
}

fn switched_off(connector: &Connector) -> String {
    let title = &connector.spec.title;
    format!("Views from {title} are switched off in Settings.")
}

fn chat_of(app: &AppState, user: &str, chat: i64) -> Result<Conversation, Refusal> {
    let conn = app.sqlite.conn().map_err(failed)?;
    let owned = get_conversation(&conn, chat, user).map_err(failed)?;
    owned.ok_or_else(not_found)
}

fn kept(app: &AppState, chat: i64, page: &str) -> Result<KeptPage, Refusal> {
    store::page(app, chat, page)
        .map_err(failed)?
        .ok_or_else(not_found)
}

fn is_where_it_came_from(page: &KeptPage, spec: &McpServerSpec) -> bool {
    page.origin == store::origin_of(&spec.url)
}

/// A page of `user`'s chat with its connector, when it may be shown.
pub fn shown(
    app: &AppState,
    user: &str,
    chat: i64,
    page: &str,
) -> Result<(KeptPage, Arc<McpServerSpec>), Refusal> {
    let kept = kept(app, chat_of(app, user, chat)?.id, page)?;
    let gone = |why: String| refused(404, why, REFUSED);
    let connector = app.agent.mcp().connector(app, &kept.server);
    let connector = connector.ok_or_else(|| gone(CONNECTOR_GONE.into()))?;
    if !connector.shows_views() {
        return Err(gone(switched_off(&connector)));
    }
    if !is_where_it_came_from(&kept, &connector.spec) {
        return Err(gone(CONNECTOR_MOVED.into()));
    }
    Ok((kept, connector.spec))
}

/// What one call gave its page, in `user`'s chat.
pub fn given(app: &AppState, user: &str, chat: i64, call: &str) -> Result<Value, Refusal> {
    let chat = chat_of(app, user, chat)?;
    let given = store::call(app, chat.id, call).map_err(failed)?;
    given.ok_or_else(not_found)
}

/// The connector of a page of `user`'s chat, when the chat's bot reaches it
/// now and the page with it.
pub fn reached(
    app: &AppState,
    user: &str,
    chat: i64,
    page: &str,
) -> Result<Arc<McpServerSpec>, Refusal> {
    let chat = chat_of(app, user, chat)?;
    let kept = kept(app, chat.id, page)?;
    let bot = {
        let conn = app.sqlite.conn().map_err(failed)?;
        of_turn(&conn, chat.bot_id, user)
    };
    let bot = bot.map_err(|_| refused(404, BOT_UNREADABLE, REFUSED))?;
    let scope = bot.scope(app.agent.toolkits(), false);
    let surface = Surface::parse(&chat.surface).ok_or_else(not_found)?;
    let is_on = app.agent.policy().settings(app, surface).mcp_enabled;
    if !scope.may_use(GROUP.key) || !is_on {
        return Err(refused(403, CONNECTORS_OFF, REFUSED));
    }
    let connectors = app.agent.mcp().connectors(app);
    let connector = connectors.into_iter().find(|c| {
        c.enabled
            && c.spec.key == kept.server
            && c.spec.surfaces.contains(surface)
            && scope.may_reach(&c.spec.key)
    });
    let connector = connector.ok_or_else(|| refused(403, NOT_CONNECTED, REFUSED))?;
    if !connector.shows_views() {
        return Err(refused(403, switched_off(&connector), REFUSED));
    }
    if !is_where_it_came_from(&kept, &connector.spec) {
        return Err(refused(403, CONNECTOR_MOVED, REFUSED));
    }
    Ok(connector.spec)
}
