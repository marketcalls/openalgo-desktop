//! What a connector's answer puts in the chat, and `show_media`, the
//! Agent's own choice (the web's `tools/mcp_media.py`, openalgo#2709 and
//! openalgo#2733).
//!
//! Two ways in, and no third:
//!
//! - What the server marks as media (`found::in_answer`) is shown by itself.
//! - An address in the answer's text is shown only when the Agent chooses it
//!   with `show_media`, because the trader asked for what it holds. A sample
//!   in a schema or a thumbnail of a search stays out of the chat.
//!
//! Either way the item is kept by [`crate::agent::media::Media::keep`] and
//! reaches the chat as a [`Frame::Media`], never through the model, which is
//! told what is on screen. Nothing else builds that frame, so an address the
//! model writes is never fetched and never shown.

use super::{as_text, McpTool, SHOW};
use crate::agent::contract::frames::Frame;
use crate::agent::contract::tool::{ToolCtx, ToolOutcome};
use crate::agent::mcp::client::ToolResult;
use crate::agent::media::found::{alt_text, one_line, Found, Kind};
use crate::agent::media::links::Offered;
use crate::agent::media::store::{MAX_BYTES, MAX_PER_CHAT};
use crate::agent::media::{Item, Shown, Why};
use serde_json::{Map, Value};
use std::time::Instant;

const MB: u64 = 1024 * 1024;

const NO_CHAT: &str =
    "Not shown: this conversation has no chat to show media in. Give the operator the link.";
const NOT_OFFERED: &str = "Not shown: show_media shows only an image, video or audio address a connector answered with earlier in this conversation, copied exactly as the answer gave it. This address is not one, so nothing was fetched and nothing is on screen.";

/// The chat a run shows media in; none for a run without one, or with no
/// page to draw on.
pub(super) fn chat_of(ctx: &ToolCtx) -> Option<i64> {
    ctx.conversation_id.filter(|_| ctx.viz.is_present())
}

/// Keep `found` and send what was kept to the chat.
async fn keep(
    ctx: &ToolCtx,
    chat: i64,
    tool: &str,
    found: &[Found],
    describe: impl Fn(Kind) -> String,
) -> Shown {
    let media = ctx.app.agent.media();
    let shown = media.keep(&ctx.app, chat, found, describe).await;
    if !shown.items.is_empty() {
        let items = shown.items.iter().map(Item::to_json).collect();
        let tool_id = String::new();
        ctx.viz.emit_frame(tool, Frame::Media { tool_id, items });
    }
    shown
}

/// Show what one answer marks as media, and remember the addresses its text
/// names. What the model is told of both comes back.
pub(super) async fn of_answer(
    t: &McpTool,
    ctx: &ToolCtx,
    sent: &super::answer::Sent<'_>,
    result: &ToolResult,
) -> Option<String> {
    let chat = chat_of(ctx)?;
    let describe = |kind: Kind| alt_text(sent.arguments, kind, &sent.spec.title);
    let offered = result.links.iter().map(|found| Offered {
        found: found.clone(),
        alt: describe(found.media.kind),
    });
    let links = ctx.app.agent.media().links();
    links.record(t.links_since, chat, offered.collect(), Instant::now());
    let shown = match result.media.is_empty() {
        true => Shown::default(),
        false => keep(ctx, chat, sent.by, &result.media, describe).await,
    };
    let unmarked = |found: &&Found| !result.media.contains(found);
    let named = result.links.iter().filter(unmarked);
    note(&shown, named.map(|found| found.media.kind).collect())
}

/// Items counted by kind, such as `2 images and 1 video`.
fn counted(kinds: impl Iterator<Item = Kind>) -> String {
    let mut counts: Vec<(Kind, usize)> = Vec::new();
    for kind in kinds {
        match counts.iter_mut().find(|(k, _)| *k == kind) {
            Some((_, n)) => *n += 1,
            None => counts.push((kind, 1)),
        }
    }
    let each = counts.iter().map(|(kind, n)| {
        let several = if *n == 1 { "" } else { "s" };
        format!("{} {}{}", n, kind.as_str(), several)
    });
    each.collect::<Vec<_>>().join(" and ")
}

/// What the model is told of one answer's media: what became of what it
/// marked, and the kinds of the addresses its text names, none of them shown.
fn note(shown: &Shown, named: Vec<Kind>) -> Option<String> {
    let of = |ready: bool| {
        let such = shown.items.iter().filter(move |i| i.size.is_ok() == ready);
        such.map(|i| i.kind).collect::<Vec<_>>()
    };
    let (ready, large) = (of(true), of(false));
    let mut notes = Vec::new();
    if !ready.is_empty() {
        notes.push(format!("The operator sees {} from this answer in the chat, under your reply. Refer to them in words: do not repeat their links and do not call show_media for them.", counted(ready.into_iter())));
    }
    if !large.is_empty() {
        let were = if large.len() == 1 { "was" } else { "were" };
        notes.push(format!(
            "{} {} too large to show in the chat; give the operator the link from content.",
            counted(large.into_iter()),
            were
        ));
    }
    if !shown.refused.is_empty() {
        notes.push(format!("{} item(s) could not be shown in the chat; give the operator the link from content if they need it.", shown.refused.len()));
    }
    if !named.is_empty() {
        let nothing = match shown.items.is_empty() {
            true => "Nothing from this answer is in the chat. ",
            false => "",
        };
        notes.push(format!("{}Its text names {} by address, not shown. If one is the output the operator asked for, call show_media with that address. Never show an example, a sample or a thumbnail, and say something is on screen only after show_media says so.", nothing, counted(named.into_iter())));
    }
    (!notes.is_empty()).then(|| notes.join(" "))
}

fn size(bytes: u64) -> String {
    match bytes {
        MB.. => format!("{:.1} MB", bytes as f64 / MB as f64),
        _ => format!("{} KB", (bytes as f64 / 1024.0).round().max(1.0)),
    }
}

fn refused(why: Why, noun: &str) -> String {
    match why {
        Why::ChatFull => format!("Not shown: this chat already holds {} media items, the most one chat keeps. Give the operator the link, or suggest a new chat.", MAX_PER_CHAT),
        Why::StoreFull => format!("Not shown: the chats on this computer already hold {} MB of media, the most OpenAlgo keeps. Give the operator the link, or suggest deleting a chat whose media is no longer needed.", MAX_BYTES as u64 / MB),
        Why::NotMedia => "Not shown: what that address holds is not an image, video or audio clip OpenAlgo shows (PNG, JPEG, WebP or GIF images, MP4, WebM or QuickTime video, MP3, WAV or Ogg audio). Give the operator the link.".into(),
        Why::Unreachable => format!("Not shown: the {} could not be fetched from its host, and nothing is on screen. Give the operator the link.", noun),
    }
}

/// What `show_media` answers about the one item it was asked for.
fn said(shown: &Shown, noun: &str) -> String {
    match shown.items.first().map(|item| item.size) {
        Some(Ok(bytes)) => format!("Shown in the chat: the {}, {}. The operator sees it under your reply: refer to it in words, do not repeat its link and do not call show_media for it again.", noun, size(bytes)),
        Some(Err(limit)) => format!("Not shown: the {} is larger than the {} MB this OpenAlgo shows, and the chat says so in its place. Give the operator the link.", noun, limit / MB),
        None => refused(shown.refused.first().copied().unwrap_or(Why::Unreachable), noun),
    }
}

/// `show_media`: show one address a connector answered with in this chat.
pub(super) async fn show(ctx: &ToolCtx, args: &Map<String, Value>) -> ToolOutcome {
    let Some(chat) = chat_of(ctx) else {
        return ToolOutcome::Ok(NO_CHAT.into());
    };
    let (written, caption) = (as_text(args.get("url")), as_text(args.get("caption")));
    let links = ctx.app.agent.media().links();
    let Some(offered) = links.find(chat, written.trim(), Instant::now()) else {
        return ToolOutcome::Ok(NOT_OFFERED.into());
    };
    let caption = one_line(&caption);
    let alt = match caption.is_empty() {
        true => offered.alt,
        false => caption,
    };
    let noun = offered.found.media.kind.noun();
    let shown = keep(ctx, chat, SHOW, &[offered.found], |_| alt.clone()).await;
    ToolOutcome::Ok(said(&shown, noun))
}
