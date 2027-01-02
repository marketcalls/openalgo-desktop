//! What the model is told of a connector's answer: one page of it
//! ([`super::paging`]) or the rows a query picks ([`super::query`]), labelled
//! third-party, with what became of its media ([`super::media`]) and of the
//! page it comes with ([`super::page`]). The whole
//! answer is kept a while for its later pages and for queries.

use super::paging::{self, Records, JSON_PAGE_CHARS};
use super::query::{self, Found, Limits, Refused};
use super::{failure, media, page, tool_failed, wrapped, McpTool};
use crate::agent::contract::tool::{ToolCtx, ToolOutcome};
use crate::agent::mcp::client::{tool_text, ToolResult};
use crate::agent::mcp::errors::McpError;
use crate::agent::mcp::listing::Tool;
use crate::agent::mcp::registry::McpServerSpec;
use crate::agent::prompts::untrusted::THIRD_PARTY;
use serde::Serialize;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::sync::Arc;

/// The part of an answer that is asked for.
pub(super) enum Wants {
    /// From 1.
    Page(usize),
    /// The rows this SELECT picks.
    Rows(String),
}

/// One request to a connector's tool, as it was sent.
pub(super) struct Sent<'a> {
    /// The Agent's tool that sent it.
    pub by: &'a str,
    pub spec: &'a Arc<McpServerSpec>,
    pub name: &'a str,
    pub arguments: &'a Map<String, Value>,
    /// The trader read it and approved it.
    pub approved: bool,
}

impl Sent<'_> {
    /// What its answer is kept under.
    fn key(&self) -> String {
        answer_key(self.spec, self.name, self.arguments)
    }

    /// `payload` labelled as what the connector said.
    fn told(&self, payload: &impl Serialize) -> ToolOutcome {
        let labels = [
            ("server", Some(self.spec.key.as_str())),
            ("mcp_tool", Some(self.name)),
            ("trust", Some(THIRD_PARTY)),
        ];
        wrapped(self.by, payload, &labels)
    }
}

/// The kept answer's key: the server as it was set up when it answered, the
/// tool and the arguments sent.
pub(crate) fn answer_key(server: &McpServerSpec, tool: &str, args: &Map<String, Value>) -> String {
    let canonical = serde_json::to_string(args).unwrap_or_default();
    let digest = hex::encode(Sha256::digest(canonical.as_bytes()));
    format!(
        "{}@{}.{}:{}:{}",
        server.key,
        server.version.row,
        server.version.revision,
        tool,
        &digest[..24]
    )
}

#[derive(Serialize)]
struct Page<'a> {
    ok: bool,
    server: &'a str,
    tool: &'a str,
    page: usize,
    pages: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    rows: Option<String>,
    content: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    truncated: Option<bool>,
}

#[derive(Serialize)]
struct Rows<'a> {
    ok: bool,
    server: &'a str,
    tool: &'a str,
    query: String,
    columns: Vec<String>,
    rows: Vec<Vec<Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    more: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<String>,
}

fn joined(notes: Vec<String>) -> Option<String> {
    (!notes.is_empty()).then(|| notes.join(" "))
}

/// A call that brought no answer.
fn failed(ctx: &ToolCtx, sent: &Sent<'_>, e: &McpError) -> ToolOutcome {
    match tool_text(e) {
        Some(text) => tool_failed(sent.by, sent.spec, sent.name, e, text),
        None => failure(ctx, sent.by, sent.spec, e, Some(sent.name), sent.approved),
    }
}

/// The answer as the model reads it. A server that sends the data its tool
/// declares is asked to send it as text too; where that text is prose, the
/// data goes beside it, or its figures would be read by nobody.
pub(crate) fn readable(result: &ToolResult) -> String {
    let text = result.text.trim();
    let is_json = || text.starts_with(['{', '[']) && serde_json::from_str::<Value>(text).is_ok();
    match &result.structured {
        Some(data) if text.is_empty() => data.to_string(),
        Some(data) if !is_json() => json!({"summary": result.text, "data": data}).to_string(),
        _ => result.text.clone(),
    }
}

/// What an answer puts in the chat beside the model's own words, and what the
/// model is told of it.
async fn shown(
    t: &McpTool,
    ctx: &ToolCtx,
    sent: &Sent<'_>,
    tool: &Tool,
    result: &ToolResult,
) -> impl Iterator<Item = String> {
    let page = page::of_answer(ctx, sent, tool, result).await;
    let media = media::of_answer(t, ctx, sent, result).await;
    page.into_iter().chain(media)
}

/// What the model is told of one finished request to `tool`, or why there is
/// no answer. Its media and its page go to the chat.
pub(super) async fn finished(
    t: &McpTool,
    ctx: &ToolCtx,
    sent: &Sent<'_>,
    tool: &Tool,
    wants: &Wants,
    answered: Result<ToolResult, McpError>,
) -> ToolOutcome {
    let result = match answered {
        Ok(result) => result,
        Err(e) => return failed(ctx, sent, &e),
    };
    let text = Arc::new(readable(&result));
    ctx.app.agent.mcp().keep_answer(sent.key(), text.clone());
    match wants {
        Wants::Page(number) => {
            let mut page = match one_page(sent, &text, *number, result.elapsed_ms) {
                Ok(page) => page,
                Err(refused) => return refused,
            };
            let shown = shown(t, ctx, sent, tool, &result).await;
            page.note = joined(page.note.into_iter().chain(shown).collect());
            sent.told(&page)
        }
        Wants::Rows(sql) => {
            let mut rows = match picked(ctx, sent, &text, sql).await {
                Ok(rows) => rows,
                Err(refused) => return refused,
            };
            let shown = shown(t, ctx, sent, tool, &result).await;
            rows.note = joined(rows.note.into_iter().chain(shown).collect());
            sent.told(&rows)
        }
    }
}

/// The kept answer a later page or a query is read from: the first page
/// always asks the server.
pub(super) fn kept(ctx: &ToolCtx, sent: &Sent<'_>, wants: &Wants) -> Option<Arc<String>> {
    if matches!(wants, Wants::Page(1)) {
        return None;
    }
    ctx.app.agent.mcp().answer(&sent.key())
}

/// A later page of an answer that is still kept, or a query over it: nothing
/// is sent.
pub(super) async fn of_kept(ctx: &ToolCtx, sent: &Sent<'_>, wants: &Wants) -> Option<ToolOutcome> {
    let text = kept(ctx, sent, wants)?;
    let told = match wants {
        Wants::Page(number) => one_page(sent, &text, *number, 0).map(|page| sent.told(&page)),
        Wants::Rows(sql) => picked(ctx, sent, &text, sql)
            .await
            .map(|rows| sent.told(&rows)),
    };
    Some(told.unwrap_or_else(|refused| refused))
}

/// One page of an answer's text.
fn one_page<'a>(
    sent: &Sent<'a>,
    text: &str,
    number: usize,
    elapsed_ms: u64,
) -> Result<Page<'a>, ToolOutcome> {
    let (pages, truncated) = paging::pages(text);
    let many = pages.len();
    let Some(current) = pages.into_iter().nth(number - 1) else {
        return Err(ToolOutcome::invalid_argument(
            "page",
            &format!("this answer has {} page(s).", many),
            Some(&format!("Pass a page from 1 to {}.", many)),
        ));
    };
    tracing::info!(
        "{} {}.{} page {}/{} chars={} elapsed_ms={}",
        sent.by,
        sent.spec.key,
        sent.name,
        number,
        many,
        text.chars().count(),
        elapsed_ms
    );
    let mut notes = Vec::new();
    if let Some(table) = &current.table {
        notes.push(format!(
            "{} is given as columns and rows: each row lists its values in the order of columns.",
            table.place()
        ));
    }
    if many > 1 {
        notes.push(format!("Long answer: this is page {} of {}. Call call_mcp_tool again with the same arguments and page set to read more, only if the question needs it.", number, many));
        notes.extend(current.table.as_deref().map(paging::query_hint));
    }
    Ok(Page {
        ok: true,
        server: &sent.spec.key,
        tool: sent.name,
        page: number,
        pages: many,
        rows: current.rows,
        content: current.content,
        note: joined(notes),
        truncated: truncated.then_some(true),
    })
}

/// The query run with no other beside it, off the async threads.
async fn run(ctx: &ToolCtx, records: &Arc<Records>, sql: &str) -> Result<Found, Refused> {
    let turn = ctx.app.agent.mcp().querying().await;
    let (records, sql, stop) = (records.clone(), sql.to_string(), ctx.cancel.clone());
    let running = ctx.app.off_runtime(move |_| {
        // Held until the query ends, though nobody waits for it any more.
        let _turn = turn;
        query::run(&records, &sql, JSON_PAGE_CHARS, Limits::default(), stop)
    });
    running.await.unwrap_or_else(|e| {
        tracing::error!("A query over a connector's answer failed: {}", e);
        Err(Refused {
            reason: "it failed.".into(),
            fix: "Read the answer by page instead.".into(),
        })
    })
}

/// The rows one SELECT picks from the answer's list of records.
async fn picked<'a>(
    ctx: &ToolCtx,
    sent: &Sent<'a>,
    text: &str,
    sql: &str,
) -> Result<Rows<'a>, ToolOutcome> {
    let Some(records) = paging::records(text).map(Arc::new) else {
        return Err(ToolOutcome::invalid_argument(
            "sql",
            "this answer is not a list of records, so it cannot be queried.",
            Some("Leave sql empty and read the answer by page."),
        ));
    };
    let found = run(ctx, &records, sql)
        .await
        .map_err(|e| ToolOutcome::invalid_argument("sql", &e.reason, Some(&e.fix)))?;
    tracing::info!(
        "{} {}.{} query rows={} of {} sql_chars={}",
        sent.by,
        sent.spec.key,
        sent.name,
        found.rows.len(),
        records.rows.len(),
        sql.chars().count()
    );
    Ok(Rows {
        ok: true,
        server: &sent.spec.key,
        tool: sent.name,
        query: format!("over {} rows of {}", records.rows.len(), records.place()),
        columns: found.columns,
        rows: found.rows,
        more: found.more.then_some(true),
        note: found.more.then(|| "More rows matched than fit here. Narrow the query with WHERE, or add ORDER BY and LIMIT for the ones that matter.".to_string()),
    })
}
