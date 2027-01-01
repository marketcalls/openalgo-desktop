//! A plan turn's request, exactly as a web plan turn sends it.
//!
//! On the web, agno calls LiteLLM with the run's messages and tools,
//! LiteLLM's Responses bridge turns them into a Responses request, and
//! `chatgpt_plan.py` holds that to OpenAI's rules for plan usage: `store`
//! false, `stream` true, the system prompt as `instructions`, function
//! tools only and none of the fields a plan does not support.
//! `scripts/agent/capture_plan_request.py` records that request against a
//! local server (`tests/fixtures/agent/plan_request.json`) and the tests
//! here hold the desktop's to it.
//!
//! The desktop sends it through genai's Responses adapter: the options keep
//! nothing genai would add to the body, which goes in
//! `extra_body`, which genai merges last, key by key. The bearer token comes
//! per request from the plan's credential ([`super::PlanCredentials`]).
//!
//! The Agent has no audio to send, which the web refuses here: a message's
//! parts are text, images and PDFs, and anything else is left out.

use crate::agent::contract::model::ResolvedModel;
use genai::chat::{
    ChatMessage, ChatOptions, ChatRequest, ChatRole, ContentPart, ReasoningEffort, ToolName,
};
use serde_json::{json, Map, Value};

/// A plan model (D-026: the resolved row's `chatgpt/` id decides).
fn is_plan(model: &ResolvedModel) -> bool {
    crate::agent::providers::is_subscription(&model.catalog_id)
}

/// The request and options for one model call: unchanged for any model but
/// a plan's; for a plan's, the web's body and nothing genai would add to it.
pub fn shape(
    model: &ResolvedModel,
    request: ChatRequest,
    mut options: ChatOptions,
) -> (ChatRequest, ChatOptions) {
    if !is_plan(model) {
        return (request, options);
    }
    let effort = options
        .reasoning_effort
        .as_ref()
        .and_then(ReasoningEffort::as_keyword);
    options.extra_body = Some(body(&model.model_name, &request, effort));
    options.temperature = None;
    options.max_tokens = None;
    options.top_p = None;
    options.stop_sequences.clear();
    options.seed = None;
    options.service_tier = None;
    options.verbosity = None;
    options.response_format = None;
    options.prompt_cache_key = None;
    options.cache_control = None;
    options.tool_choice = None;
    // No `summary` and no genai-added `include`.
    options.capture_reasoning_content = Some(false);
    if effort.is_none() {
        // An effort with no keyword: genai then adds no `reasoning` and does
        // not read one off the model's name (`gpt-5.1-codex-max` would
        // otherwise be sent as `gpt-5.1-codex` with effort `max`).
        options.reasoning_effort = Some(ReasoningEffort::Budget(0));
    }
    (request, options)
}

/// The body of a plan request (the bridge's `transform_request`, then the
/// web's `enforce`).
fn body(model_name: &str, request: &ChatRequest, effort: Option<&str>) -> Value {
    let (input, system) = input_items(request);
    let mut b = Map::new();
    b.insert("model".into(), json!(model_name));
    b.insert("input".into(), Value::Array(input));
    if let Some(s) = system {
        b.insert("instructions".into(), json!(s));
    }
    if let Some(e) = effort {
        b.insert("reasoning".into(), json!({"effort": e}));
    }
    b.insert("stream".into(), json!(true));
    let tools = tools_of(request);
    if !tools.is_empty() {
        b.insert("tool_choice".into(), json!("auto"));
        b.insert("tools".into(), Value::Array(tools));
    }
    b.insert("store".into(), json!(false));
    Value::Object(b)
}

fn input_text(text: &str) -> Value {
    json!({"type": "input_text", "text": text})
}

/// A message's parts as the bridge writes them: text as `input_text`
/// (`output_text` for the model's own), an image as `input_image`, a PDF as
/// `input_file` with its name.
fn content_parts(msg: &ChatMessage, output: bool) -> Vec<Value> {
    msg.content
        .parts()
        .iter()
        .filter_map(|p| match p {
            ContentPart::Text(t) if output => Some(json!({"type": "output_text", "text": t})),
            ContentPart::Text(t) => Some(input_text(t)),
            ContentPart::Binary(b) if b.is_image() => Some(json!({
                "type": "input_image",
                "image_url": b.clone().into_url(),
                "detail": "auto",
            })),
            ContentPart::Binary(b) if b.is_pdf() => Some(json!({
                "type": "input_file",
                "file_data": b.clone().into_url(),
                "filename": b.name,
            })),
            _ => None,
        })
        .collect()
}

/// The conversation as Responses input items, and the system prompt (the
/// run's, then any leading system messages, joined with a space as the
/// bridge joins them). A later system message becomes a developer one: a
/// plan takes no system-role item.
fn input_items(request: &ChatRequest) -> (Vec<Value>, Option<String>) {
    let mut system = request.system.clone().filter(|s| !s.is_empty());
    let mut items = Vec::new();
    let mut leading = true;
    for msg in &request.messages {
        if msg.role != ChatRole::System {
            leading = false;
        }
        match msg.role {
            ChatRole::System => match msg.content.joined_texts() {
                Some(t) if leading => {
                    system = Some(match system {
                        Some(s) => format!("{} {}", s, t),
                        None => t,
                    });
                }
                _ => items.push(json!({"type": "message", "role": "developer",
                                       "content": content_parts(msg, false)})),
            },
            ChatRole::User => items.push(json!({"type": "message", "role": "user",
                                                "content": content_parts(msg, false)})),
            ChatRole::Assistant => assistant_items(msg, &mut items),
            ChatRole::Tool => {
                for r in msg.content.tool_responses() {
                    items.push(json!({"type": "function_call_output", "call_id": r.call_id,
                                      "output": [input_text(&r.content)]}));
                }
            }
        }
    }
    (items, system)
}

/// The model's turn: its text (when it called tools, only if there was
/// some), then one item per call.
fn assistant_items(msg: &ChatMessage, items: &mut Vec<Value>) {
    let calls = msg.content.tool_calls();
    let text = msg.content.joined_texts().unwrap_or_default();
    if calls.is_empty() || !text.is_empty() {
        let mut content = content_parts(msg, true);
        if content.is_empty() {
            content.push(json!({"type": "output_text", "text": ""}));
        }
        items.push(json!({"type": "message", "role": "assistant", "content": content}));
    }
    for c in calls {
        let arguments = match &c.fn_arguments {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        };
        items.push(json!({"type": "function_call", "call_id": c.call_id,
                          "name": c.fn_name, "arguments": arguments}));
    }
}

/// The tools as the bridge converts them (`FunctionToolParam`).
fn tools_of(request: &ChatRequest) -> Vec<Value> {
    request
        .tools
        .iter()
        .flatten()
        .map(|t| {
            let name = match &t.name {
                ToolName::WebSearch => "web_search".to_string(),
                ToolName::Custom(n) => n.clone(),
            };
            json!({
                "name": name,
                "parameters": t.schema.clone(),
                "strict": t.strict,
                "type": "function",
                "description": t.description.clone(),
            })
        })
        .collect()
}
