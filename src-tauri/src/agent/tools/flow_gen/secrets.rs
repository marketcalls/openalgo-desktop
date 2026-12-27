//! Passwords, keys and tokens written out in a workflow (web
//! `flow_gen.py:literal_secret`, openalgo#2743).
//!
//! A saved workflow is stored and shown in Flow as plain text, so it carries
//! a credential only as a `{{placeholder}}` the trader fills in there. What
//! counts as one written out:
//!
//! - a value under a credential's name (`password`, `X-Api-Key`,
//!   `Authorization`), or the value a node gives a variable of such a name;
//! - a value shaped like a key, wherever it is;
//! - either of those inside text: JSON written as a string, as an
//!   httpRequest's `headers` and `body` are, `api_key=...` in an address,
//!   or a password before the `@` of one.
//!
//! A node's own id and its connections are left alone: the editor makes
//! long ones, and they are names, not values.

use crate::agent::redact::{holds_key_shape, is_credential, is_secret_key, REDACTED};
use regex::Regex;
use serde_json::{Map, Value};
use std::sync::LazyLock;

/// A node's and a connection's own names in the graph.
const WIRING: [&str; 6] = [
    "id",
    "type",
    "source",
    "target",
    "sourceHandle",
    "targetHandle",
];

/// What names a `value` it stands beside, a variable node's first.
const NAMED_BY: [&str; 3] = ["variableName", "name", "key"];

/// How many layers of JSON written as text are read inside one another.
const MAX_TEXT_LAYERS: usize = 4;

/// `name=value`, `name: value` and `"name": "value"` in text, the name
/// holding a word a credential's does and the value long enough to be one.
static NAMED_VALUE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
        r#"(?ix)
        ( [a-z0-9_.\-]{0,64}
          (?: api[_-]?key | secret | token | passw | pwd | credential
            | authorization | cookie | passphrase | totp | jkey | mpin )
          [a-z0-9_.\-]{0,64} )
        ["']? \s* [=:] \s*
        (?: (?: basic | bearer | digest | token ) \s+ )?
        (?: "([^"\n]{6,})" | '([^'\n]{6,})' | ([^\s"'&,;]{6,}) )"#,
    )
    .ok()
});

/// A password in an address: `scheme://user:password@host`.
static ADDRESS_PASSWORD: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"://[^/\s:@]+:([^/\s@]+)@").ok());

/// Replace every credential written out in a workflow with `[redacted]`.
/// Answers where each one was, such as `nodes[1].data.headers.Authorization`.
pub fn take_out(workflow: &mut Map<String, Value>) -> Vec<String> {
    let mut search = Search::default();
    for part in ["description", "nodes", "edges"] {
        match workflow.get_mut(part) {
            Some(Value::Array(items)) => {
                for (i, item) in items.iter_mut().enumerate() {
                    search.item(item, &format!("{}[{}]", part, i));
                }
            }
            Some(other) => search.walk(other, part, part),
            None => {}
        }
    }
    search.found
}

/// Whether text that could not be read as a workflow holds one.
pub fn in_text(text: &str) -> bool {
    let named = NAMED_VALUE.as_ref().is_some_and(|p| {
        p.captures_iter(text).any(|c| {
            let value = c
                .get(2)
                .or(c.get(3))
                .or(c.get(4))
                .map_or("", |m| m.as_str());
            // `Bearer {{ api_token }}`: the scheme's own word is no value.
            let scheme = ["bearer", "digest"]
                .iter()
                .any(|w| value.eq_ignore_ascii_case(w));
            !scheme && written_out(&c[1], value)
        })
    });
    let address = ADDRESS_PASSWORD
        .as_ref()
        .is_some_and(|p| p.captures_iter(text).any(|c| !c[1].contains("{{")));
    named || address || holds_key_shape(text)
}

/// Whether `value` under `name` is a credential in full rather than a
/// placeholder for one.
fn written_out(name: &str, value: &str) -> bool {
    !value.trim().is_empty() && !value.contains("{{") && is_credential(name, value)
}

#[derive(Default)]
struct Search {
    found: Vec<String>,
    /// Layers of JSON text the walk is inside.
    layers: usize,
}

impl Search {
    /// One node or connection.
    fn item(&mut self, item: &mut Value, path: &str) {
        let Value::Object(fields) = item else {
            return self.walk(item, path, "");
        };
        for (field, value) in fields {
            if !WIRING.contains(&field.as_str()) {
                self.walk(value, &format!("{}.{}", path, field), field);
            }
        }
    }

    /// Look through `value`, which stands under `name`.
    fn walk(&mut self, value: &mut Value, path: &str, name: &str) {
        let written = match value {
            Value::Object(fields) => {
                let named = NAMED_BY
                    .iter()
                    .find_map(|n| fields.get(*n).and_then(Value::as_str))
                    .map(str::to_string);
                for (field, item) in fields {
                    let name = named.as_deref().filter(|_| field == "value");
                    self.walk(item, &format!("{}.{}", path, field), name.unwrap_or(field));
                }
                return;
            }
            Value::Array(items) => {
                for (i, item) in items.iter_mut().enumerate() {
                    self.walk(item, &format!("{}[{}]", path, i), name);
                }
                return;
            }
            // A number under a token's name is a count (`maxTokens`).
            Value::Number(_) => is_secret_key(name) && !name.to_lowercase().contains("token"),
            Value::String(text) => {
                if !written_out(name, text) && self.json_text(text, path, name) {
                    // Already named, by its place inside the text.
                    *value = Value::String(REDACTED.into());
                    return;
                }
                written_out(name, text) || in_text(text)
            }
            Value::Null | Value::Bool(_) => false,
        };
        if written {
            self.found.push(path.to_string());
            *value = Value::String(REDACTED.into());
        }
    }

    /// Look through JSON written as text. True when it holds a credential.
    fn json_text(&mut self, text: &str, path: &str, name: &str) -> bool {
        if self.layers >= MAX_TEXT_LAYERS || !text.trim_start().starts_with(['{', '[']) {
            return false;
        }
        let Ok(mut inner) = serde_json::from_str::<Value>(text) else {
            return false;
        };
        let before = self.found.len();
        self.layers += 1;
        self.walk(&mut inner, path, name);
        self.layers -= 1;
        self.found.len() > before
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Where credentials were found in one node carrying `data`, and the
    /// node as it is left.
    fn search(data: Value) -> (Vec<String>, Value) {
        let mut wf = json!({"nodes": [{"id": "n", "type": "httpRequest", "data": data}]});
        let found = take_out(wf.as_object_mut().unwrap());
        (found, wf["nodes"][0]["data"].clone())
    }

    // Assembled here so the secret scan does not read the source as a key.
    fn secret() -> String {
        ["hunter", "2pass"].concat()
    }

    #[test]
    fn a_credential_is_found_wherever_it_is_written() {
        let s = secret();
        let random = ["aB3dE5gH7jK9mN1p", "Q3rS5tU7vW9xY1zA", "2bC4dE6fG8h"].concat();
        for (data, place) in [
            (json!({"password": s}), "password"),
            (
                json!({"headers": {"X-Api-Key": "abc123"}}),
                "headers.X-Api-Key",
            ),
            (json!({"body": {"pin": 1, "mpin": 1234}}), "body.mpin"),
            (json!({"variableName": "api_token", "value": s}), "value"),
            (
                json!({"list": [{"name": "secret", "value": s}]}),
                "list[0].value",
            ),
            (json!({"token": s}), "token"),
            (json!({"message": random}), "message"),
            (json!({"message": format!("password: {}", s)}), "message"),
            (
                json!({"message": format!("Authorization: Basic {}", s)}),
                "message",
            ),
            (
                json!({"url": format!("https://me:{}@example.com/x", s)}),
                "url",
            ),
            (
                json!({"url": format!("https://example.com/x?a=1&access_token={}", s)}),
                "url",
            ),
            (
                json!({"body": json!({"a": [{"client_secret": s}]}).to_string()}),
                "body.a[0].client_secret",
            ),
        ] {
            let (found, left) = search(data.clone());
            assert_eq!(found, [format!("nodes[0].data.{}", place)], "{}", data);
            let left = left.to_string();
            assert!(!left.contains(&s) && !left.contains(&random), "{}", left);
            assert!(left.contains(REDACTED), "{}", left);
        }
        let (found, _) = search(json!({"password": s, "body": format!("token={}", s)}));
        assert_eq!(found.len(), 2, "every one is taken out: {:?}", found);
    }

    #[test]
    fn placeholders_and_ordinary_values_are_left_alone() {
        for data in [
            json!({"headers": "{\"Authorization\": \"Bearer {{ api_token }}\"}"}),
            json!({"body": "{\"password\": \"{{pwd}}\", \"qty\": {{q}}}"}),
            json!({"url": "https://{{user}}:{{password}}@example.com/x?api_key={{k}}&token={{t}}"}),
            json!({"message": "Authorization: Bearer {{ api_token }}"}),
            json!({"variableName": "api_token", "value": "{{webhook.token}}"}),
            json!({"password": "", "secret": null}),
            json!({"token": "2885", "symboltoken": "408065", "maxTokens": 4096}),
            json!({"message": "Stop hit: NIFTY24DEC2624500CE at 145.50, key level 24500"}),
            json!({"url": "https://example.com/api/v2/orders/NIFTY/CE/Intraday/5minute/notify"}),
            json!({"message": "No password or token is needed for this"}),
        ] {
            let (found, left) = search(data.clone());
            assert!(found.is_empty(), "{}: {:?}", data, found);
            assert_eq!(left, data);
        }
    }

    /// The editor's own ids run long and mix letters and digits.
    #[test]
    fn a_nodes_id_and_connections_are_names_not_values() {
        let id = "placeOrder_1730000000001-condition_1730000000002-true";
        let mut wf = json!({
            "nodes": [{"id": id, "type": "log", "data": {}}],
            "edges": [{"id": id, "source": id, "target": id, "sourceHandle": id}],
        });
        assert!(take_out(wf.as_object_mut().unwrap()).is_empty());
    }
}
