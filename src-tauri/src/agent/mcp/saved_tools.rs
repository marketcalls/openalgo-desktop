//! A connector's tools as a passing test saves them and the connector's page
//! shows them: what the Agent is told of each (`catalogue::told`), its marks,
//! and the fingerprint an Allow is held to (`permissions`).
//!
//! **The trader allows only what the page can show.** What is saved is
//! bounded, for one tool and for the connector; a tool that does not fit is
//! saved without its text, marked [`UNSHOWN`], and always asks first, also
//! when it was allowed before (`Permissions::of_shown`).
//!
//! **A changed tool is shown with what it said before.** The test that finds
//! it changed keeps the words the trader allowed beside the new ones
//! ([`with_accepted`]), within the same bound.
//!
//! **A tool the connector keeps for its own page says so** ([`APP_ONLY`], the
//! web's name): the Agent is not told of it, so its words are shown as its
//! service's. One that comes with a page says that too ([`VIEW`]).

use super::apps;
use super::catalogue::{self, Told};
use super::listing::{tool_name, Listed, Tool};
use super::permissions::{self, fingerprint, saved_fingerprint, Permissions, Review};
use super::permissions::{SAVED_ARGUMENTS, SAVED_FINGERPRINT, UNSHOWN};
use super::registry::{hint, Connector, Source};
use super::server_info;
use crate::agent::reordering::visible;
use serde_json::{json, Map, Value};

/// The most one tool's description and arguments take, as JSON: what fits
/// in one answer to the Agent (`MAX_RESULT_CHARS`) with room for the rest of
/// that answer, so a tool the page shows whole is whole for the Agent too.
pub const MAX_TOOL_CHARS: usize = 10_000;

/// The most the descriptions and arguments of one connector's tools take, in
/// bytes. About a hundred tools with 2.5 KB each.
pub const MAX_CONNECTOR_BYTES: usize = 256 * 1024;

/// What a tool said when the trader allowed it.
const WAS: &str = "was";

/// True on a saved tool that only the connector's own page may call.
const APP_ONLY: &str = "app_only";

/// True on a saved tool whose answers come with a page of the connector's.
const VIEW: &str = "view";

/// The fields [`catalogue::told`] is saved in.
const TOLD: [&str; 3] = ["description", SAVED_ARGUMENTS, "cut"];

/// What every saved tool has, its text aside.
fn head(tool: &Tool) -> Tool {
    let marks = json!({
        "readOnlyHint": hint(tool, "readOnlyHint"),
        "destructiveHint": hint(tool, "destructiveHint"),
    });
    let mut head = Map::from_iter([
        ("name".to_string(), json!(tool_name(tool))),
        (
            "title".to_string(),
            json!(visible(&server_info::tool_title(tool))),
        ),
        ("annotations".to_string(), marks),
    ]);
    if !apps::visibility(tool).model {
        head.insert(APP_ONLY.into(), json!(true));
    }
    if apps::resource_uri(tool).is_some() {
        head.insert(VIEW.into(), json!(true));
    }
    head
}

/// Takes `text` out of `room`, or answers false when it does not fit.
fn fits(text: &Tool, room: &mut usize) -> bool {
    let written = json!(text).to_string();
    let fits = written.len() <= *room && written.chars().count() <= MAX_TOOL_CHARS;
    if fits {
        *room -= written.len();
    }
    fits
}

/// One tool with what the Agent is told of it, when that fits in `room`.
fn row(tool: &Tool, room: &mut usize) -> Value {
    let mut row = head(tool);
    let Told {
        description,
        input_schema,
        cut,
    } = catalogue::told(tool);
    let told = [json!(description), json!(input_schema), json!(cut)];
    let text: Tool = TOLD.map(str::to_string).into_iter().zip(told).collect();
    if fits(&text, room) {
        row.extend(text);
        row.insert(SAVED_FINGERPRINT.into(), json!(fingerprint(tool)));
    } else {
        row.insert(UNSHOWN.into(), json!(true));
    }
    Value::Object(row)
}

/// Whether only the connector's own page may call a saved tool.
pub fn app_only(tool: &Tool) -> bool {
    tool.get(APP_ONLY) == Some(&Value::Bool(true))
}

/// Whether a saved tool comes with a page of the connector's.
pub fn has_view(tool: &Tool) -> bool {
    tool.get(VIEW) == Some(&Value::Bool(true))
}

/// The tools a passing test listed, as they are saved. One that is never
/// offered is only named on the page.
pub fn rows(listed: &Listed) -> Vec<Value> {
    let mut room = MAX_CONNECTOR_BYTES;
    let told = listed.told().chain(&listed.blocked).chain(&listed.kept);
    let told = told.map(|tool| row(tool, &mut room));
    let named = listed.withheld.iter().map(|tool| Value::Object(head(tool)));
    told.chain(named).collect()
}

/// What `tool` said when the trader allowed it, as it was saved before: the
/// tool itself when it was still as allowed, else what it kept.
fn as_allowed(before: &Tool, accepted: &str) -> Option<Tool> {
    let kept = if saved_fingerprint(before) == Some(accepted) {
        before
    } else {
        before.get(WAS)?.as_object()?
    };
    if saved_fingerprint(kept) != Some(accepted) {
        return None;
    }
    let fields = TOLD
        .into_iter()
        .chain(["title", APP_ONLY, SAVED_FINGERPRINT]);
    Some(
        fields
            .filter_map(|field| Some((field.to_string(), kept.get(field)?.clone())))
            .collect(),
    )
}

/// `tools` of a new test, each that is no longer as the trader allowed it
/// with what it said then. `before` are the tools saved by the last test.
pub fn with_accepted(
    before: &[Value],
    permissions: &Permissions,
    mut tools: Vec<Value>,
) -> Vec<Value> {
    let mut room = MAX_CONNECTOR_BYTES;
    for tool in tools.iter_mut().filter_map(Value::as_object_mut) {
        let Some(accepted) = permissions.accepted.get(tool_name(tool)) else {
            continue;
        };
        if saved_fingerprint(tool) == Some(accepted.as_str()) {
            continue;
        }
        let mut saved = before.iter().filter_map(Value::as_object);
        let was = saved
            .find(|saved| tool_name(saved) == tool_name(tool))
            .and_then(|saved| as_allowed(saved, accepted))
            .filter(|was| fits(was, &mut room));
        if let Some(was) = was {
            tool.insert(WAS.into(), Value::Object(was));
        }
    }
    tools
}

/// One saved tool for the page. `group` sorts it by what a review, or the
/// server, says of it; `permission` is what calling it does now. The
/// desktop's own are `input_schema` and `cut` (what the Agent is told),
/// `review` (why an Allow does not hold for it) and `was` (what it said when
/// it was allowed). `app_only` and `view` are always there; the web sends
/// each only where it is true.
pub fn shown(connector: &Connector, tool: &Tool) -> Value {
    let spec = &connector.spec;
    let reviewed = connector.source == Source::Builtin;
    let reads = reviewed || hint(tool, "readOnlyHint") == Some(true);
    let text = |name: &str| tool.get(name).and_then(Value::as_str).unwrap_or_default();
    let standing = permissions::standing(spec, tool, saved_fingerprint(tool));
    let changed = standing.review == Some(Review::Changed);
    json!({
        "name": text("name"),
        "title": text("title"),
        "access": reviewed.then_some("read"),
        "description": text("description"),
        "input_schema": tool.get(SAVED_ARGUMENTS),
        "cut": tool.get("cut") == Some(&Value::Bool(true)),
        "app_only": app_only(tool),
        "view": has_view(tool),
        "read_only_hint": hint(tool, "readOnlyHint"),
        "destructive_hint": hint(tool, "destructiveHint"),
        "group": if reads { "read" } else { "write" },
        "permission": standing.permission,
        "own_permission": spec.permissions.own.get(text("name")),
        "locked": standing.locked,
        "review": standing.review.map(Review::as_str),
        "was": tool.get(WAS).filter(|_| changed),
    })
}
