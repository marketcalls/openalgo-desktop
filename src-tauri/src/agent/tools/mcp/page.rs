//! The page a connector's tool comes with, shown in the chat in place of the
//! call's step (MCP Apps), and what the model is told of it (the web's
//! `tools/mcp_views.py`).
//!
//! The page is read from the same server once the call has answered, and kept
//! for the chat with what the call gave it (`agent::apps::store`). The model
//! reads the tool's answer all the same. Where no page is shown the note says
//! so, so that it never tells the trader of a card that is not there: in a run
//! with no chat or nothing to draw on, in an answer that is read in a chat app
//! or also goes out as text, for a connector whose pages the trader switched off, past
//! [`MAX_TURN_APPS`] of them in an answer, and for a page that did not come,
//! is too large or could not be kept.

use super::answer::Sent;
use super::media::chat_of;
use crate::agent::also_send;
use crate::agent::apps::store::{self, KeptPage};
use crate::agent::contract::frames::{Frame, ShownPage};
use crate::agent::contract::tool::ToolCtx;
use crate::agent::contract::viz::MAX_TURN_APPS;
use crate::agent::mcp::apps::page::{call_data, Page, Unreadable};
use crate::agent::mcp::apps::resource_uri;
use crate::agent::mcp::client::{McpClient, ToolResult};
use crate::agent::mcp::headers::Credentials;
use crate::agent::mcp::listing::{tool_name, Tool};
use crate::agent::mcp::registry::McpServerSpec;
use crate::agent::mcp::server_info::tool_title;
use serde_json::Value;
use std::sync::Arc;

const NOT_SEEN: &str =
    "The trader does not see it: answer in words, and never say a card, view or diagram appeared.";

/// Why a page is not shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Left {
    NotHere,
    SwitchedOff,
    NoPage,
    TooLarge,
    TooMany,
    NotKept,
}

impl Left {
    fn note(self, title: &str) -> String {
        let why = match self {
            Left::NotHere => format!("This chat cannot show {title}'s view: the answer goes out as text."),
            Left::SwitchedOff => format!("Views from {title} are switched off in Settings, so its view is not shown."),
            Left::NoPage => format!("{title} did not send this view's page, so it is not shown."),
            Left::TooLarge => format!("This view of {title} is too large to show in the chat."),
            Left::TooMany => format!("This answer already shows {MAX_TURN_APPS} views, so this view of {title} is not shown."),
            Left::NotKept => format!("OpenAlgo could not keep this view of {title} for the chat, so it is not shown."),
        };
        format!("{why} {NOT_SEEN}")
    }
}

/// Show the page of one finished call when its tool has one; what the model
/// is told of it comes back.
pub(super) async fn of_answer(
    ctx: &ToolCtx,
    sent: &Sent<'_>,
    tool: &Tool,
    result: &ToolResult,
) -> Option<String> {
    let uri = resource_uri(tool)?;
    let title = &sent.spec.title;
    Some(match show(ctx, sent, tool, uri, result).await {
        Ok(()) => format!("The trader sees {title}'s own view of this answer in the chat, in place of this step. Refer to it in words; do not repeat what it draws."),
        Err(left) => left.note(title),
    })
}

async fn show(
    ctx: &ToolCtx,
    sent: &Sent<'_>,
    tool: &Tool,
    uri: &str,
    result: &ToolResult,
) -> Result<(), Left> {
    let chat = chat_of(ctx).filter(|_| !ctx.chat_app);
    let chat = chat.ok_or(Left::NotHere)?;
    may_show(ctx, sent.spec).await?;
    if !ctx.viz.app_room() {
        return Err(Left::TooMany);
    }
    let given = call_data(sent.arguments, &result.whole).ok_or(Left::TooLarge)?;
    let page = read(ctx, sent.spec, uri).await?;
    let names = keep(ctx, chat, sent.spec, page, given).await?;
    let name = tool_name(tool);
    let title = tool_title(tool);
    let shown = ShownPage {
        server: sent.spec.key.clone(),
        server_title: sent.spec.title.clone(),
        tool: name.to_string(),
        tool_title: if title.is_empty() { name.into() } else { title },
        page: names.page,
        call: names.call,
    };
    let tool_id = String::new();
    match ctx
        .viz
        .emit_frame(sent.by, Frame::McpApp { tool_id, shown })
    {
        true => Ok(()),
        false => Err(Left::TooMany),
    }
}

/// Whether this answer shows the connector's pages, by what is saved now.
async fn may_show(ctx: &ToolCtx, spec: &Arc<McpServerSpec>) -> Result<(), Left> {
    let (key, started_for) = (spec.key.clone(), ctx.unattended);
    let asked = ctx.app.blocking(move |app| {
        let conn = app.sqlite.conn()?;
        let as_text = also_send::goes_out(&conn, started_for)?;
        drop(conn);
        let connector = app.agent.mcp().connector(app, &key);
        Ok((as_text, connector.is_some_and(|c| c.shows_views())))
    });
    match asked.await {
        Ok((false, true)) => Ok(()),
        Ok((false, false)) => Err(Left::SwitchedOff),
        Ok((true, _)) | Err(_) => Err(Left::NotHere),
    }
}

/// The page at `uri`, from the server that answered the call.
async fn read(ctx: &ToolCtx, spec: &Arc<McpServerSpec>, uri: &str) -> Result<Page, Left> {
    let read = move |client: Arc<McpClient>, credentials: Arc<Credentials>| async move {
        client.read_page(&credentials, uri).await
    };
    let why = match ctx.app.agent.mcp().ask(&ctx.app, spec, read).await {
        Ok(Ok(page)) => return Ok(page),
        Ok(Err(Unreadable::TooLarge)) => return Err(Left::TooLarge),
        Ok(Err(Unreadable::Unavailable)) => "no page",
        Err(e) => e.code(),
    };
    tracing::info!("A page of {} is not shown: {}", spec.key, why);
    Err(Left::NoPage)
}

async fn keep(
    ctx: &ToolCtx,
    chat: i64,
    spec: &McpServerSpec,
    page: Page,
    given: Value,
) -> Result<store::Names, Left> {
    let declared = page.declared.unwrap_or_default();
    let page = KeptPage {
        server: spec.key.clone(),
        origin: store::origin_of(&spec.url),
        uri: page.uri,
        html: page.html,
        connect: declared.connect,
        resources: declared.resources,
        border: declared.border,
    };
    let kept = ctx
        .app
        .blocking(move |app| store::keep(app, chat, &page, &given))
        .await;
    match kept {
        Ok(Some(names)) => Ok(names),
        Ok(None) => Err(Left::NotKept),
        Err(e) => {
            tracing::warn!("A page of {} could not be kept: {}", spec.key, e);
            Err(Left::NotKept)
        }
    }
}
