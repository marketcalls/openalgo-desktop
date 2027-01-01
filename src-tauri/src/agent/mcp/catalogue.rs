//! What the Agent is told of a server's tools (the web's `_summary`,
//! `_argument_types` and `_compact_schema`): a one-line summary and the
//! argument names and types for the catalogue, and a compact schema for
//! one tool in full, so a 21-tool server fits one result.
//!
//! [`told`] is the one place that says what is passed on of a tool. The
//! Agent is answered with it, and a passing test saves it for the
//! connector's page (`saved_tools`), so the trader allows the words the
//! Agent is given and no others.
//!
//! Desktop: a character that cannot be seen, or that changes the order text
//! reads in, is written out (`reordering::visible`) for both. Otherwise a
//! server could tell the Agent something the trader cannot see.

use super::listing::Tool;
use crate::agent::reordering::visible;
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;

const MAX_SUMMARY_CHARS: usize = 200;
pub const MAX_TOOL_DESCRIPTION_CHARS: usize = 2500;
pub const MAX_PROPERTY_DESCRIPTION_CHARS: usize = 300;

/// `text` within `limit` characters, and whether it was longer.
fn capped(text: &str, limit: usize) -> (String, bool) {
    match text.char_indices().nth(limit) {
        Some((end, _)) => (text[..end].to_string(), true),
        None => (text.to_string(), false),
    }
}

/// A description as it is passed on, before its limit.
fn legible(description: Option<&Value>) -> String {
    let text = description.and_then(Value::as_str).unwrap_or_default();
    visible(&text.trim().replace("\r\n", "\n"))
}

/// A value of a schema, every text in it legible.
fn legible_value(value: &Value) -> Value {
    match value {
        Value::String(text) => Value::String(visible(text)),
        Value::Array(items) => items.iter().map(legible_value).collect(),
        Value::Object(map) => map
            .iter()
            .map(|(key, value)| (visible(key), legible_value(value)))
            .collect::<serde_json::Map<_, _>>()
            .into(),
        other => other.clone(),
    }
}

/// The first sentence or line of a description, capped.
pub fn summary(description: Option<&Value>) -> String {
    let text = legible(description);
    let mut first = text.split('\n').next().unwrap_or("").trim();
    if let Some(end) = first.find(". ").filter(|e| *e > 0) {
        first = &first[..=end];
    }
    capped(first, MAX_SUMMARY_CHARS).0
}

/// Everything the Agent is told of one tool, its name aside.
#[derive(Debug, Clone)]
pub struct Told {
    pub description: String,
    pub input_schema: CompactSchema,
    /// A description, the tool's or an argument's, was longer than is
    /// passed on.
    pub cut: bool,
}

/// What the Agent is told of one tool.
pub fn told(tool: &Tool) -> Told {
    let (description, long) = capped(
        &legible(tool.get("description")),
        MAX_TOOL_DESCRIPTION_CHARS,
    );
    let input_schema = compact_schema(tool.get("inputSchema"));
    let mut arguments = input_schema.properties.iter().flatten();
    let cut = long || arguments.any(|(_, argument)| argument.cut);
    Told {
        description,
        input_schema,
        cut,
    }
}

/// One argument as the model needs it, in the web's key order.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Property {
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub kind: Option<Value>,
    #[serde(rename = "enum", skip_serializing_if = "Option::is_none")]
    pub choices: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minimum: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub maximum: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub format: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip)]
    cut: bool,
}

/// A tool's `inputSchema` shrunk to what calling it needs: each property's
/// type, enum, default, bounds, format and a capped description, and which of
/// them are required. `$schema`, titles and `additionalProperties` go, and so
/// does a required name that is no property: the web passes it on, whatever
/// it says.
#[derive(Debug, Clone, Default, Serialize)]
pub struct CompactSchema {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub properties: Option<BTreeMap<String, Property>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub required: Option<Vec<String>>,
}

fn property(prop: &serde_json::Map<String, Value>) -> Property {
    let get = |k: &str| prop.get(k).map(legible_value);
    let (description, cut) = capped(
        &legible(prop.get("description")),
        MAX_PROPERTY_DESCRIPTION_CHARS,
    );
    let mut p = Property {
        kind: get("type"),
        choices: get("enum"),
        default: get("default"),
        minimum: get("minimum"),
        maximum: get("maximum"),
        format: get("format"),
        description: Some(description).filter(|d| !d.is_empty()),
        cut,
    };
    if p.kind.is_none() {
        if let Some(Value::Array(any)) = prop.get("anyOf") {
            let types: Vec<Value> = any
                .iter()
                .filter_map(|i| i.get("type").map(legible_value))
                .filter(|t| !t.is_null() && t != "")
                .collect();
            p.kind = Some(Value::Array(types));
        }
    }
    p
}

pub fn compact_schema(schema: Option<&Value>) -> CompactSchema {
    let Some(schema) = schema.and_then(Value::as_object) else {
        return CompactSchema::default();
    };
    let properties: BTreeMap<String, Property> = schema
        .get("properties")
        .and_then(Value::as_object)
        .map(|props| {
            props
                .iter()
                .filter_map(|(name, p)| Some((visible(name), property(p.as_object()?))))
                .collect()
        })
        .unwrap_or_default();
    let required: Vec<String> = schema
        .get("required")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|name| name.as_str().map(visible))
        .filter(|name| properties.contains_key(name))
        .collect();
    CompactSchema {
        properties: (!properties.is_empty()).then_some(properties),
        required: (!required.is_empty()).then_some(required),
    }
}

/// Each argument's name and type, for the catalogue (`any` when unstated).
pub fn argument_types(schema: Option<&Value>) -> BTreeMap<String, Value> {
    compact_schema(schema)
        .properties
        .unwrap_or_default()
        .into_iter()
        .map(|(name, p)| (name, p.kind.unwrap_or_else(|| Value::from("any"))))
        .collect()
}
