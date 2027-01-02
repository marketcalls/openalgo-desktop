//! What a message of an MCP client asks for, and the form of the answer: the
//! part of JSON-RPC and MCP an engine uses. Pure.

use super::Answer;
use crate::trading::chart_sync::tree::repair_lone_surrogates;
use serde_json::{json, Map, Value};

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;
const INTERNAL_ERROR: i64 = -32603;
const DEFAULT_VERSION: &str = "2025-06-18";

/// A message, read.
#[derive(Debug, PartialEq)]
pub enum Said {
    /// It is answered with this.
    Answered(Value),
    /// It asks for nothing.
    Noted,
    /// It no longer wants the answer to the request of this number.
    Withdrawn(Value),
    /// It wants the tools listed; its number.
    List(Value),
    /// It calls a tool.
    Call {
        id: Value,
        name: String,
        args: Map<String, Value>,
        /// What it wants named when it is told that the call still waits.
        progress: Option<Value>,
    },
}

pub fn result(id: &Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn error(id: &Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

pub fn internal(id: &Value, message: &str) -> Value {
    error(id, INTERNAL_ERROR, message)
}

/// The answer to a message that is no JSON, which has no number to answer to.
pub fn unreadable() -> Value {
    error(&Value::Null, PARSE_ERROR, "Parse error")
}

/// A call's answer as MCP has it.
pub fn answered(id: &Value, answer: &Answer) -> Value {
    let content = json!([{"type": "text", "text": answer.text}]);
    result(id, json!({"content": content, "isError": answer.failed}))
}

pub fn read(message: &[u8]) -> Said {
    // An emoji the engine cut in half is mended, or one label would lose the
    // whole call.
    let message = serde_json::from_slice(&repair_lone_surrogates(message));
    let Ok(message): Result<Value, _> = message else {
        return Said::Answered(unreadable());
    };
    let Some(message) = message.as_object() else {
        return Said::Answered(error(&Value::Null, INVALID_REQUEST, "Invalid request"));
    };
    let params = message.get("params").and_then(Value::as_object);
    let param = |name: &str| params.and_then(|p| p.get(name));
    let text = |name: &str| param(name).and_then(Value::as_str);
    let method = message.get("method").and_then(Value::as_str);
    let Some(id) = message.get("id").cloned() else {
        let withdrawn = param("requestId").filter(|_| method == Some("notifications/cancelled"));
        return withdrawn.cloned().map_or(Said::Noted, Said::Withdrawn);
    };
    match method {
        Some("initialize") => {
            let version = text("protocolVersion").filter(|v| !v.is_empty());
            let about = json!({
                "protocolVersion": version.unwrap_or(DEFAULT_VERSION),
                "capabilities": {"tools": {"listChanged": false}},
                "serverInfo": {"name": "openalgo", "version": env!("CARGO_PKG_VERSION")},
            });
            Said::Answered(result(&id, about))
        }
        Some("ping") => Said::Answered(result(&id, json!({}))),
        Some("tools/list") => Said::List(id),
        Some("tools/call") => {
            let args = match param("arguments") {
                None | Some(Value::Null) => Some(Map::new()),
                Some(args) => args.as_object().cloned(),
            };
            let progress = param("_meta").and_then(|meta| meta.get("progressToken"));
            let progress = progress.filter(|t| t.is_string() || t.is_i64() || t.is_u64());
            match (text("name"), args) {
                (Some(name), Some(args)) => Said::Call {
                    name: name.to_string(),
                    args,
                    progress: progress.cloned(),
                    id,
                },
                _ => Said::Answered(error(&id, INVALID_PARAMS, "Invalid params")),
            }
        }
        Some(_) => Said::Answered(error(&id, METHOD_NOT_FOUND, "Method not found")),
        // An answer to something: nothing was asked.
        None if message.contains_key("result") || message.contains_key("error") => Said::Noted,
        None => Said::Answered(error(&id, INVALID_REQUEST, "Invalid request")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(message: Value) -> Said {
        read(message.to_string().as_bytes())
    }

    #[test]
    fn a_call_is_read_whole_or_refused() {
        let call = |params: Value| {
            of(json!({"jsonrpc": "2.0", "id": "a", "method": "tools/call", "params": params}))
        };
        let args = json!({"symbol": "SBIN"});
        let expected = |args: Value| Said::Call {
            id: json!("a"),
            name: "get_quote".into(),
            args: args.as_object().unwrap().clone(),
            progress: None,
        };
        assert_eq!(
            call(json!({"name": "get_quote", "arguments": args})),
            expected(args)
        );
        for none in [
            json!({"name": "get_quote"}),
            json!({"name": "get_quote", "arguments": null}),
        ] {
            assert_eq!(call(none), expected(json!({})));
        }
        for bad in [
            json!({}),
            json!({"name": 7}),
            json!({"name": "get_quote", "arguments": [1]}),
            json!([]),
        ] {
            let Said::Answered(answer) = call(bad) else {
                panic!("it was read");
            };
            assert_eq!(answer["error"]["code"], INVALID_PARAMS);
            assert_eq!(answer["id"], "a");
        }
        for (token, kept) in [
            (json!("t"), Some(json!("t"))),
            (json!(7), Some(json!(7))),
            (json!(true), None),
            (json!({}), None),
        ] {
            let params = json!({"name": "get_quote", "_meta": {"progressToken": token}});
            let Said::Call { progress, .. } = call(params) else {
                panic!("it was refused");
            };
            assert_eq!(progress, kept);
        }
        // An emoji cut in half does not lose the call.
        let cut =
            br#"{"id":1,"method":"tools/call","params":{"name":"x","arguments":{"a":"\ud83d"}}}"#;
        assert!(matches!(read(cut), Said::Call { .. }));
    }

    #[test]
    fn what_asks_for_nothing_gets_no_answer() {
        for message in [
            json!({"method": "notifications/initialized"}),
            json!({"id": 1, "result": {}}),
            json!({"id": 1, "error": {}}),
        ] {
            assert_eq!(of(message), Said::Noted);
        }
        let withdrawn =
            |params: Value| of(json!({"method": "notifications/cancelled", "params": params}));
        assert_eq!(
            withdrawn(json!({"requestId": 4})),
            Said::Withdrawn(json!(4))
        );
        assert_eq!(withdrawn(json!({})), Said::Noted);
        for (message, code) in [
            (json!([1]), INVALID_REQUEST),
            (json!({"id": 1}), INVALID_REQUEST),
            (
                json!({"id": 1, "method": "resources/list"}),
                METHOD_NOT_FOUND,
            ),
        ] {
            let Said::Answered(answer) = of(message) else {
                panic!("no answer");
            };
            assert_eq!(answer["error"]["code"], code);
        }
        assert_eq!(read(b"{"), Said::Answered(unreadable()));
    }

    #[test]
    fn a_client_is_told_the_version_it_asked_for() {
        let about = |params: Value| {
            let Said::Answered(answer) =
                of(json!({"id": 1, "method": "initialize", "params": params}))
            else {
                panic!("no answer");
            };
            answer["result"]["protocolVersion"].clone()
        };
        assert_eq!(
            about(json!({"protocolVersion": "2025-11-25"})),
            "2025-11-25"
        );
        assert_eq!(about(json!({})), DEFAULT_VERSION);
    }
}
