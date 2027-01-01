//! Validate Flow workflow JSON the Agent wrote, and import a valid one as an
//! inactive workflow (the web's `services/agent/tools/flow_gen.py`, toolkit
//! `flow_gen`).
//!
//! **The schema lives in one place.** `docs/prompt/flow-import-format.md`
//! is the contract for the workflow shape: every node type, every edge
//! variant, the interpolation grammar and the handle vocabulary. Both tool
//! descriptions and every message here send the model to it by that path,
//! and the flow-builder skill serves that file as its
//! `reference/flow-import-format.md` page, so the model can read what it is
//! pointed at (the web points it at a file nothing serves; parity A-35, lead
//! decision 17). Nothing here holds a copy of the schema.
//!
//! **The validator is the ground truth.** [`validate_workflow`] is called
//! directly, always strict, after the same legacy migration the `/flow`
//! import route applies, so a workflow this accepts is one the import would
//! accept. Its `errors[]` go back to the model verbatim, inside a Retry, so
//! it corrects its own JSON instead of shipping a graph that fails later at
//! activation or mid-run. **An invalid workflow is never saved**: the check
//! runs before the row is created.
//!
//! **One write path, inactive.** The row is made by [`create_workflow`], the
//! function the import route uses (new webhook token and secret, inactive).
//! Nothing here activates, runs, schedules or monitors a workflow, or touches
//! its webhook: the trader reviews and activates it in /flow. Saving pauses
//! for the trader's approval (its spec's `needs_approval`), and the approval
//! card shows the whole workflow as it will be stored ([`save_card`]). A
//! workflow with a password, key or token written in it ([`secrets`]), or
//! with characters that cannot be seen, is not saved.
//!
//! Desktop departures, each recorded in the lane report: JSON that does not
//! parse is described in our own words with the line and the column in
//! characters (Python's decoder messages have no serde_json counterpart;
//! lead decision 17), and `NaN` or `Infinity`, which Python's decoder takes,
//! is refused as not JSON (lead decision 15).

use super::save_card::SaveCard;
use super::specs::web_or_log;
use super::values::type_name;
use crate::agent::contract::json::{dumps_capped_ordered, strip_code_fence};
use crate::agent::contract::tool::{
    AgentTool, Card, Surfaces, ToolCtx, ToolGroup, ToolOutcome, ToolSpec, MAX_RESULT_CHARS,
};
use crate::agent::prompts::untrusted::wrap_tool_result;
use crate::agent::redact::{redact_map, REDACTED};
use crate::agent::reordering;
use crate::agent::safety::audit::{self, Entry, Phase};
use crate::flow::contract::pyfmt;
use crate::flow::service::create_workflow;
use crate::flow::validator::{
    self, migrate_legacy_node_data, validate_workflow, ValidateOptions, ValidationError,
    TRIGGER_CONFIG_FIELDS,
};
use async_trait::async_trait;
use serde::ser::{SerializeMap, Serializer};
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::sync::Arc;

mod secrets;
#[cfg(test)]
mod tests;

/// Where the model is sent for the schema. Never paraphrased here.
pub const SCHEMA_DOC: &str = "docs/prompt/flow-import-format.md";

/// Upper bound on one workflow document, in characters. The validator caps
/// nodes and edges itself; this stops a runaway string before it is parsed.
pub const MAX_JSON_CHARS: usize = 400_000;

/// The longest name: `flow_workflows.name` is 255 wide on the web and the
/// import suffix costs 11 more.
pub const MAX_NAME_CHARS: usize = 200;

/// The suffix the `/flow` import appends, so an Agent-imported workflow
/// reads the same as a hand-imported one in the list.
pub const IMPORT_SUFFIX: &str = " (imported)";

/// Most validator errors handed back in one message: a graph with hundreds
/// of errors has one root cause, and the first few carry it.
pub const MAX_REPORTED_ERRORS: usize = 50;

/// The toolkit (web `ToolkitSpec` `flow_gen`): chat only, never the chart
/// panel or voice; offered with trading off, since it places nothing.
pub const GROUP: ToolGroup = ToolGroup {
    key: "flow_gen",
    surfaces: Surfaces::CHAT_ONLY,
    requires: &[],
    order: 70,
    description: "Validate Flow workflow JSON, and import a valid one as an inactive workflow.",
    build,
};

fn build(_ctx: &ToolCtx) -> Vec<Arc<dyn AgentTool>> {
    [("validate_flow", Kind::Validate), ("save_flow", Kind::Save)]
        .into_iter()
        .filter_map(|(name, kind)| {
            let spec = web_or_log(GROUP.key, name)?;
            Some(Arc::new(FlowTool { spec, kind }) as Arc<dyn AgentTool>)
        })
        .collect()
}

const VALIDATED_NEXT_STEP: &str =
    "Nothing was saved. Show the workflow to the user, then call save_flow with a name to import it.";

const SAVED_NEXT_STEP: &str = "The workflow was imported and is INACTIVE, so it is not running. The user opens /flow to review and activate it. This tool cannot activate or execute a workflow.";

const WRITE_FAILED: &str = "The workflow passed validation but could not be written to the database. This is a platform failure, not a problem with the JSON. Report it to the user rather than calling the tool again.";

#[derive(Clone, Copy)]
enum Kind {
    Validate,
    Save,
}

struct FlowTool {
    spec: ToolSpec,
    kind: Kind,
}

/// A map written in the order its entries are listed: the web's dicts keep
/// insertion order and the model reads them so (a `Value` map is sorted).
struct InOrder<V>(Vec<(String, V)>);

impl<V: Serialize> Serialize for InOrder<V> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut map = s.serialize_map(Some(self.0.len()))?;
        for (k, v) in &self.0 {
            map.serialize_entry(k, v)?;
        }
        map.end()
    }
}

#[derive(Serialize)]
struct Validated<'a> {
    ok: bool,
    valid: bool,
    saved: bool,
    name: Option<&'a Value>,
    node_count: usize,
    edge_count: usize,
    trigger: InOrder<InOrder<Value>>,
    migrations: &'a [String],
    next_step: &'static str,
}

#[derive(Serialize)]
struct Rejected<'a> {
    valid: bool,
    saved: bool,
    error_count: usize,
    errors: &'a [ValidationError],
}

#[derive(Serialize)]
struct SavedAnswer<'a> {
    ok: bool,
    saved: bool,
    workflow_id: i64,
    name: &'a str,
    is_active: bool,
    node_count: usize,
    edge_count: usize,
    migrations: &'a [String],
    next_step: &'static str,
}

#[derive(Serialize)]
struct Failed {
    ok: bool,
    saved: bool,
    error: &'static str,
}

/// A payload as the model reads it: ordered JSON within the shared cap,
/// labelled as data (the web's `_result`).
fn result<T: Serialize>(tool: &str, payload: &T) -> ToolOutcome {
    ToolOutcome::Ok(wrap_tool_result(
        tool,
        &dumps_capped_ordered(payload, MAX_RESULT_CHARS),
        &[],
    ))
}

/// The parsed workflow (an object) and the migration notes (the web's
/// `_prepare`).
struct Prepared {
    payload: Map<String, Value>,
    migrations: Vec<String>,
}

/// Parse the argument and upgrade legacy node payloads, as the import
/// route does before it validates.
fn prepare(raw: Option<&Value>) -> Result<Prepared, ToolOutcome> {
    let mut payload = parse(raw)?;
    let mut migrations = Vec::new();
    if let Some(Value::Array(nodes)) = payload.get_mut("nodes") {
        let (migrated, notes) = migrate_legacy_node_data(std::mem::take(nodes));
        *nodes = migrated;
        migrations = notes;
    }
    Ok(Prepared {
        payload,
        migrations,
    })
}

fn invalid_workflow_json(reason: &str, fix: &str) -> ToolOutcome {
    ToolOutcome::invalid_argument("workflow_json", reason, Some(fix))
}

/// The size of the `workflow_json` argument in characters, an object
/// counted as its JSON text (the web's `sent_chars`).
fn sent_chars(raw: &Value) -> usize {
    match raw {
        Value::String(s) => s.chars().count(),
        other => other.to_string().chars().count(),
    }
}

/// The `workflow_json` argument as an object: a shallow copy of an object
/// the runtime already parsed, or JSON text with a code fence around the
/// whole of it removed, either within the size limit (the web's `_parse`).
fn parse(raw: Option<&Value>) -> Result<Map<String, Value>, ToolOutcome> {
    let sent = match raw {
        Some(sent @ (Value::Object(_) | Value::String(_))) => sent,
        other => {
            return Err(invalid_workflow_json(
                &format!(
                    "it is a {}, not a JSON string.",
                    type_name(other.unwrap_or(&Value::Null))
                ),
                &format!(
                    "Send the workflow object as JSON text, as described in {}.",
                    SCHEMA_DOC
                ),
            ))
        }
    };
    let chars = sent_chars(sent);
    if chars > MAX_JSON_CHARS {
        return Err(invalid_workflow_json(
            &format!(
                "it is {} characters, over the {} limit.",
                chars, MAX_JSON_CHARS
            ),
            "Build a smaller workflow.",
        ));
    }
    let text = match sent {
        Value::Object(workflow) => return Ok(workflow.clone()),
        text => strip_code_fence(text.as_str().unwrap_or_default()),
    };
    if text.is_empty() {
        return Err(invalid_workflow_json(
            "it is empty.",
            &format!(
                "Send the whole workflow object as JSON text, as described in {}.",
                SCHEMA_DOC
            ),
        ));
    }
    match serde_json::from_str::<Value>(&text) {
        Ok(Value::Object(m)) => Ok(m),
        Ok(other) => Err(invalid_workflow_json(
            &format!("it parses to a JSON {}, not an object.", type_name(&other)),
            &format!(
                "The workflow must be {{\"name\": ..., \"nodes\": [...], \"edges\": [...]}}. See {}.",
                SCHEMA_DOC
            ),
        )),
        Err(e) => Err(ToolOutcome::Retry(not_json(&text, &e))),
    }
}

/// The refusal for text that is not JSON, naming what is wrong and where
/// in our own words (lead decision 17).
fn not_json(text: &str, e: &serde_json::Error) -> String {
    let (column, rest) = char_column(text, e.line(), e.column());
    format!(
        "The 'workflow_json' argument is not valid JSON: {} at line {}, column {}. Nothing was validated and nothing was saved. Emit the JSON object alone, with no code fence, no comments and no trailing commas, as {} requires, and call the tool again.",
        parse_problem(e, rest),
        e.line(),
        column,
        SCHEMA_DOC
    )
}

/// The 1-based column in characters of serde_json's 1-based byte column on
/// `line`, and the text of that line from the column on.
fn char_column(text: &str, line: usize, byte_column: usize) -> (usize, &str) {
    let row = text.split('\n').nth(line.saturating_sub(1)).unwrap_or("");
    let mut at = byte_column.saturating_sub(1).min(row.len());
    while !row.is_char_boundary(at) {
        at -= 1;
    }
    (row[..at].chars().count() + 1, &row[at..])
}

/// What is wrong, in words a model can act on, from serde_json's reason.
fn parse_problem(e: &serde_json::Error, rest: &str) -> String {
    if ["NaN", "Infinity", "-Infinity"]
        .iter()
        .any(|w| rest.starts_with(w))
    {
        return "NaN and Infinity are not JSON values; write a number or null".into();
    }
    let full = e.to_string();
    let suffix = format!(" at line {} column {}", e.line(), e.column());
    let reason = full.strip_suffix(&suffix).unwrap_or(&full);
    let words = match reason {
        r if r.starts_with("EOF while parsing") => "the text ends before the JSON is complete",
        "expected value" | "expected ident" => "a value was expected",
        "expected `:`" => "a colon was expected after the key",
        "expected `,` or `]`" => "a comma or a closing ] was expected",
        "expected `,` or `}`" => "a comma or a closing } was expected",
        "key must be a string" => "an object key must be a double-quoted string",
        "trailing comma" => "a comma comes right before a closing bracket",
        "trailing characters" => "more text follows the JSON object",
        "recursion limit exceeded" => "the JSON is nested too deeply",
        "invalid number" | "number out of range" => "a number is not valid",
        r if r.starts_with("control character") => {
            "a string holds a raw control character such as a line break; escape it"
        }
        r if r.contains("escape") || r.contains("unicode") || r.contains("surrogate") => {
            "a string holds an invalid escape"
        }
        other => return other.to_string(),
    };
    words.to_string()
}

/// Run the real validator, always strict, and refuse the workflow if it
/// reports anything, carrying the first errors verbatim (the web's
/// `_reject_if_invalid`).
fn reject_if_invalid(
    tool: &str,
    payload: &Map<String, Value>,
    require_name: bool,
) -> Result<(), ToolOutcome> {
    let checks = ValidateOptions {
        require_name,
        strict: true,
    };
    let errors = validate_workflow(&Value::Object(payload.clone()), checks);
    if errors.is_empty() {
        return Ok(());
    }
    let reported = &errors[..errors.len().min(MAX_REPORTED_ERRORS)];
    let block = wrap_tool_result(
        tool,
        &dumps_capped_ordered(
            &Rejected {
                valid: false,
                saved: false,
                error_count: errors.len(),
                errors: reported,
            },
            MAX_RESULT_CHARS,
        ),
        &[],
    );
    let omitted = if errors.len() > reported.len() {
        format!(
            " {} further error(s) are not listed.",
            errors.len() - reported.len()
        )
    } else {
        String::new()
    };
    Err(ToolOutcome::Retry(format!(
        "The workflow failed Flow's own validator with {} error(s), so nothing was saved. Each entry names the JSON path, a code and a reason.{}\n{}\nFix exactly those paths and call the tool again. Node types and node data fields are defined in {}; copy them verbatim and never invent a node type. If a requirement has no matching node type, tell the user in prose instead.",
        errors.len(),
        omitted,
        block,
        SCHEMA_DOC
    )))
}

/// `payload.get(key) or []`.
fn list_or_empty(payload: &Map<String, Value>, key: &str) -> Value {
    match payload.get(key) {
        Some(v) if pyfmt::truthy(v) => v.clone(),
        _ => json!([]),
    }
}

/// The description a save stores: text, or none.
fn stored_description(payload: &Map<String, Value>) -> Option<&str> {
    payload.get("description").and_then(Value::as_str)
}

/// What a save stores of a workflow besides its name, as indented JSON (the
/// web's `written_text`): the text its approval card shows.
fn written_text(payload: &Map<String, Value>) -> String {
    let stored = json!({
        "description": stored_description(payload),
        "nodes": list_or_empty(payload, "nodes"),
        "edges": list_or_empty(payload, "edges"),
    });
    format!("{:#}", stored)
}

/// Refuse a workflow whose stored text holds a character that cannot be
/// seen, or a password, key or token written in it.
fn refuse_unsafe_text(payload: &Map<String, Value>) -> Result<(), ToolOutcome> {
    reordering::refuse("workflow_json", &written_text(payload))?;
    match secrets::take_out(&mut payload.clone()).first() {
        None => Ok(()),
        Some(place) if place.ends_with(".url") => Err(invalid_workflow_json(
            &format!("the web address at {} has a password, key or token written in it, or a long part that reads as one.", place),
            "Put a placeholder such as {{api_token}} in place of that part, keep the rest of the address, and tell the trader to enter the whole address in /flow. Nothing was saved.",
        )),
        Some(place) => Err(invalid_workflow_json(
            &format!("it writes out a password, key or token at {}.", place),
            "Put a placeholder such as {{api_token}} there instead, and tell the trader to enter the real value in /flow. Nothing was saved.",
        )),
    }
}

fn count(v: &Value) -> usize {
    v.as_array().map_or(0, Vec::len)
}

/// `trigger_config(nodes)` with the web's key order: trigger types in the
/// order the nodes first name them, fields in `TRIGGER_CONFIG_FIELDS`
/// order.
fn trigger_in_order(nodes: &[Value]) -> InOrder<InOrder<Value>> {
    let config = serde_json::to_value(validator::trigger_config(nodes)).unwrap_or_default();
    let mut out: Vec<(String, InOrder<Value>)> = Vec::new();
    for node in nodes {
        let Some(t) = node.get("type").and_then(Value::as_str) else {
            continue;
        };
        let Some(fields) = config.get(t).and_then(Value::as_object) else {
            continue;
        };
        if out.iter().any(|(k, _)| k == t) {
            continue;
        }
        let ordered = TRIGGER_CONFIG_FIELDS
            .iter()
            .filter_map(|f| fields.get(*f).map(|v| ((*f).to_string(), v.clone())))
            .collect();
        out.push((t.to_string(), InOrder(ordered)));
    }
    InOrder(out)
}

fn validate(args: &Map<String, Value>) -> ToolOutcome {
    let tool = "validate_flow";
    let prepared = match prepare(args.get("workflow_json")) {
        Ok(p) => p,
        Err(refusal) => return refusal,
    };
    if let Err(refusal) = reject_if_invalid(tool, &prepared.payload, false) {
        return refusal;
    }
    let nodes = list_or_empty(&prepared.payload, "nodes");
    let edges = list_or_empty(&prepared.payload, "edges");
    result(
        tool,
        &Validated {
            ok: true,
            valid: true,
            saved: false,
            name: prepared.payload.get("name"),
            node_count: count(&nodes),
            edge_count: count(&edges),
            trigger: trigger_in_order(nodes.as_array().map_or(&[][..], Vec::as_slice)),
            migrations: &prepared.migrations,
            next_step: VALIDATED_NEXT_STEP,
        },
    )
}

/// The trimmed name, within the column's width (the web's
/// `_require_name`; trimmed as Python's `str.strip`, counted in code
/// points).
fn require_name(raw: Option<&Value>) -> Result<String, ToolOutcome> {
    let cleaned = raw
        .and_then(Value::as_str)
        .map(validator::py::strip)
        .unwrap_or_default();
    if cleaned.is_empty() {
        return Err(ToolOutcome::invalid_argument(
            "name",
            "it is empty.",
            Some("Pass a short descriptive name such as 'NIFTY opening range breakout'."),
        ));
    }
    let chars = cleaned.chars().count();
    if chars > MAX_NAME_CHARS {
        return Err(ToolOutcome::invalid_argument(
            "name",
            &format!(
                "it is {} characters, over the {} limit.",
                chars, MAX_NAME_CHARS
            ),
            Some("Shorten it to a title rather than a description."),
        ));
    }
    Ok(cleaned.to_string())
}

fn audit_entry(ctx: &ToolCtx, phase: Phase) -> Entry {
    Entry::of_run(phase, "save_flow", ctx)
}

/// The attempt row, before the store is touched (the web's `audited`):
/// the stored name and the graph's size, never the graph.
async fn audit_attempt(ctx: &ToolCtx, name: &str, nodes: usize, edges: usize) -> Option<i64> {
    let mut e = audit_entry(ctx, Phase::Attempt);
    e.args = Some(json!({"name": name, "node_count": nodes, "edge_count": edges}));
    audit::append(&ctx.app, e).await
}

/// The result row, naming its attempt (`audit.record`).
async fn audit_result(ctx: &ToolCtx, attempt_id: Option<i64>, ok: bool, response: Value) {
    let mut e = audit_entry(ctx, Phase::Result);
    e.attempt_id = attempt_id;
    e.ok = Some(ok);
    e.response = Some(response);
    audit::append(&ctx.app, e).await;
}

/// The name and the workflow a save writes, once every check has passed.
fn savable(tool: &str, args: &Map<String, Value>) -> Result<(String, Prepared), ToolOutcome> {
    let name = require_name(args.get("name"))?;
    let mut prepared = prepare(args.get("workflow_json"))?;
    prepared
        .payload
        .insert("name".into(), Value::String(name.clone()));
    reordering::refuse("name", &name)?;
    refuse_unsafe_text(&prepared.payload)?;
    reject_if_invalid(tool, &prepared.payload, true)?;
    Ok((name, prepared))
}

async fn save(ctx: &ToolCtx, args: &Map<String, Value>) -> ToolOutcome {
    let tool = "save_flow";
    let (name, prepared) = match savable(tool, args) {
        Ok(checked) => checked,
        Err(refusal) => return refusal,
    };
    let nodes = list_or_empty(&prepared.payload, "nodes");
    let edges = list_or_empty(&prepared.payload, "edges");
    let (node_count, edge_count) = (count(&nodes), count(&edges));
    let description = stored_description(&prepared.payload).map(str::to_string);
    let stored_name = format!("{}{}", name, IMPORT_SUFFIX);
    let attempt_id = audit_attempt(ctx, &stored_name, node_count, edge_count).await;
    match create_workflow(&ctx.app, stored_name.clone(), description, nodes, edges).await {
        Ok(w) => {
            audit_result(
                ctx,
                attempt_id,
                true,
                json!({"workflow_id": w.id, "name": stored_name}),
            )
            .await;
            tracing::info!(
                "Agent imported Flow workflow {} as id {}",
                stored_name,
                w.id
            );
            result(
                tool,
                &SavedAnswer {
                    ok: true,
                    saved: true,
                    workflow_id: w.id,
                    name: &stored_name,
                    is_active: false,
                    node_count,
                    edge_count,
                    migrations: &prepared.migrations,
                    next_step: SAVED_NEXT_STEP,
                },
            )
        }
        Err(e) => {
            tracing::error!(
                "Could not create the agent-generated Flow workflow {:?}: {}",
                stored_name,
                e
            );
            audit_result(
                ctx,
                attempt_id,
                false,
                json!({"status": "error", "message": "create failed"}),
            )
            .await;
            result(
                tool,
                &Failed {
                    ok: false,
                    saved: false,
                    error: WRITE_FAILED,
                },
            )
        }
    }
}

/// The approval card of a save: the name as it is stored and the workflow
/// whole, as indented JSON once parsed and upgraded the way the save does
/// (web `approval_views.py:flow_card`).
fn save_card(args: &Map<String, Value>) -> Card {
    let mut card = SaveCard::default();
    let name = name_shown(&mut card, args.get("name"));
    card.show("name", name);
    let sent = args.get("workflow_json").unwrap_or(&Value::Null);
    let workflow = match prepare(Some(sent)) {
        Ok(prepared) => readable_card(&mut card, prepared.payload),
        Err(_) => unreadable_card(&mut card, sent),
    };
    card.show("workflow", workflow);
    card.done()
}

/// The name as it is stored, unless it holds a credential.
fn name_shown(card: &mut SaveCard, given: Option<&Value>) -> String {
    let given = given.and_then(Value::as_str).unwrap_or_default();
    if secrets::in_text(given) {
        card.hide(
            "name",
            "The name seems to hold a password, key or token, so it is not shown here and cannot be saved. Reject this and ask for another name.".into(),
        );
        return REDACTED.into();
    }
    let mut name = card.legible("name", validator::py::strip(given));
    if !name.is_empty() {
        name.push_str(IMPORT_SUFFIX);
    }
    name
}

/// The text a save stores. A credential written out in it is taken out of
/// the card, which says where it was: the save refuses it, and a card is
/// kept with the conversation and in the audit trail.
fn readable_card(card: &mut SaveCard, mut payload: Map<String, Value>) -> String {
    let written = secrets::take_out(&mut payload);
    if let Some(first) = written.first() {
        let more = match written.len() {
            1 => String::new(),
            n => format!(" (and in {} more)", n - 1),
        };
        card.hide(
            "workflow",
            format!(
                "The workflow has a password, key or token written in it at {}{}. It is taken out here, shown as {}, and the workflow cannot be saved: Flow would keep it as plain text. Reject this and ask for a placeholder such as {{{{api_token}}}} in its place, then enter the real value in Flow.",
                first, more, REDACTED
            ),
        );
    }
    card.legible("workflow", &written_text(&payload))
}

/// What the card shows of an argument the save cannot read: the text as it
/// was sent, unless it is too long or holds a credential.
fn unreadable_card(card: &mut SaveCard, sent: &Value) -> String {
    let chars = sent_chars(sent);
    if chars > MAX_JSON_CHARS {
        card.too_long("workflow", chars, MAX_JSON_CHARS, "characters");
        return String::new();
    }
    let Some(text) = sent.as_str() else {
        card.hide(
            "workflow",
            "The workflow did not arrive as text or as an object, so there is nothing to show or save. Reject this and ask again.".into(),
        );
        return String::new();
    };
    if secrets::in_text(text) {
        card.hide(
            "workflow",
            "The workflow cannot be read, and it seems to hold a password, key or token, so it is not shown here and cannot be saved. Reject this and ask again.".into(),
        );
        return String::new();
    }
    card.hide(
        "workflow",
        "The workflow cannot be read, so it is shown as it was sent and cannot be saved. Reject this and ask again.".into(),
    );
    card.legible("workflow", text)
}

/// The arguments as the chat lists them: a credential written in the
/// workflow is taken out wherever it stands, not only where its own shape
/// gives it away, because the chat is kept.
fn listed(args: &Map<String, Value>) -> Map<String, Value> {
    let mut args = args.clone();
    for (name, value) in &mut args {
        if name == "workflow_json" {
            take_out_of(value);
        } else if value.as_str().is_some_and(secrets::in_text) {
            *value = REDACTED.into();
        }
    }
    redact_map(&args)
}

/// Take every credential out of a workflow as it was sent. Text becomes what
/// was read from it, because only that was searched: of a repeated key's
/// values the text alone has the first. Text that cannot be read goes whole
/// when it holds one.
fn take_out_of(sent: &mut Value) {
    match parse(Some(sent)) {
        Ok(mut workflow) => {
            secrets::take_out(&mut workflow);
            let searched = Value::Object(workflow);
            *sent = if sent.is_string() {
                searched.to_string().into()
            } else {
                searched
            };
        }
        Err(_) if sent.as_str().is_some_and(secrets::in_text) => *sent = REDACTED.into(),
        Err(_) => {}
    }
}

#[async_trait]
impl AgentTool for FlowTool {
    fn spec(&self) -> &ToolSpec {
        &self.spec
    }

    /// A save adds a workflow, inactive and with its webhook off, and writes
    /// to none there is ([`create_workflow`]).
    fn only_saves(&self, _: &Map<String, Value>) -> bool {
        matches!(self.kind, Kind::Save)
    }

    fn card(&self, args: &Map<String, Value>) -> Card {
        match self.kind {
            Kind::Save => save_card(args),
            Kind::Validate => Card::redacted(args),
        }
    }

    fn listed_args(&self, args: &Map<String, Value>) -> Map<String, Value> {
        listed(args)
    }

    async fn call(&self, ctx: &ToolCtx, args: Map<String, Value>) -> ToolOutcome {
        match self.kind {
            Kind::Validate => validate(&args),
            Kind::Save => save(ctx, &args).await,
        }
    }
}
