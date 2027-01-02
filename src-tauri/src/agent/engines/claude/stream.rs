//! Claude Code's answer, line by line (`--output-format stream-json`).
//!
//! SECURITY: the first line must be `system/init`, and it must list exactly
//! the bridge's tools and the bridge as the one server of tools, connected.
//! After it there may be text, thinking, and calls of the bridge's tools with
//! their results. Anything else that only a tool, a hook, a task, another
//! agent, a command, a plugin, a file or a memory writes is a [`Breach`]. A
//! kind of line OpenAlgo does not know is passed over once the tools are
//! confirmed (new versions add some) and is a failure before.

use super::words;
use crate::agent::engines::bridge::{Called, Mount};
use crate::agent::engines::protocol::{
    one_line, Attached, Breach, Failure, Question, Reader, Said, Used,
};
use crate::agent::run::usage::Totals;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};

/// `system` lines only something of its own writes, and what that is.
const OWN_LINES: &[(&str, &str)] = &[
    ("stop_hook_summary", "hook"),
    ("scheduled_task_fire", "task"),
    ("agents_killed", "subagent"),
    ("local_command", "local_command"),
    ("elicitation_complete", "mcp"),
    ("tool_host_result", "tool"),
    ("permission_denied", "tool"),
    ("permission_retry", "tool"),
    ("file_snapshot", "files"),
    ("code_change_published", "files"),
    ("plugin_install", "plugin"),
    ("memory_recall", "memory"),
    ("memory_saved", "memory"),
];
/// The same for whatever begins with this, now or in a later version.
const OWN_FAMILIES: &[(&str, &str)] = &[("hook_", "hook"), ("task_", "task")];

/// Names a client of its maker's own tools may run them under. Every other
/// name of its own is written in capitals.
const TOOLS_OF_ITS_MAKER: &[&str] = &[
    "bash",
    "computer",
    "memory",
    "str_replace_based_edit_tool",
    "str_replace_editor",
];
const LONGEST_NAME: usize = 128;

pub struct ClaudeStream {
    question: Question,
    mount: Mount,
    confirmed: bool,
    model: Option<String>,
    /// What its plan's refusal said, which comes before the failed answer.
    limit: Option<Option<i64>>,
    /// The tools it has called, by the id of the call.
    calls: HashMap<String, Call>,
    /// The blocks of the message on its way that are calls.
    call_blocks: HashSet<u64>,
    /// Text of the message on its way was handed on piece by piece.
    streamed: bool,
    last_request: Map<String, Value>,
}

struct Call {
    name: String,
    kind: Kind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// The bridge answers it, if only to refuse it.
    Bridge,
    /// A name it has no tool for: it refuses that itself, and nothing runs.
    NoSuchTool,
}

type Broke = Result<Vec<Said>, Breach>;

impl ClaudeStream {
    pub fn new(question: Question, mount: Mount) -> Self {
        Self {
            question,
            mount,
            confirmed: false,
            model: None,
            limit: None,
            calls: HashMap::new(),
            call_blocks: HashSet::new(),
            streamed: false,
            last_request: Map::new(),
        }
    }

    fn line(&mut self, line: &Value) -> Broke {
        if !line["parent_tool_use_id"].is_null() {
            return match self.is_heartbeat(line) {
                true => Ok(Vec::new()),
                false => Err(Breach::of("subagent", names([line]))),
            };
        }
        match line["type"].as_str().unwrap_or_default() {
            "system" => self.system(line),
            "stream_event" => self.event(&line["event"]),
            "assistant" => self.assistant(line),
            "user" => self.user(line),
            "result" => self.result(line),
            "rate_limit_event" => {
                self.limit = words::refused(line).or(self.limit);
                Ok(Vec::new())
            }
            kind @ ("tool_progress" | "tool_use_summary" | "control_request") => {
                match self.is_about_ours(kind, line) {
                    true => Ok(Vec::new()),
                    false => Err(Breach::of("tool", names([line]))),
                }
            }
            _ if self.confirmed => Ok(Vec::new()),
            kind => Ok(vec![unclear(kind)]),
        }
    }

    /// While a tool of ours runs, a line every 30 seconds says so, with the
    /// call as its parent.
    fn is_heartbeat(&self, line: &Value) -> bool {
        let parent = line["parent_tool_use_id"].as_str().unwrap_or_default();
        let own = line["tool_use_id"].as_str().unwrap_or_default();
        let call = self.calls.get(parent);
        line["type"] == "tool_progress"
            && line["heartbeat"] == true
            && own.starts_with(&format!("{parent}-heartbeat-"))
            && call.is_some_and(|c| c.kind == Kind::Bridge && line["tool_name"] == *c.name)
    }

    fn is_about_ours(&self, kind: &str, line: &Value) -> bool {
        let ours = |id: &Value| id.as_str().is_some_and(|id| self.calls.contains_key(id));
        match kind {
            "tool_progress" => ours(&line["tool_use_id"]),
            "tool_use_summary" => {
                let about = line["preceding_tool_use_ids"].as_array();
                about.is_some_and(|ids| !ids.is_empty() && ids.iter().all(ours))
            }
            _ => false,
        }
    }

    fn system(&mut self, line: &Value) -> Broke {
        let kind = line["subtype"].as_str().unwrap_or_default();
        let own = OWN_LINES.iter().find(|(name, _)| *name == kind);
        let own = own.or(OWN_FAMILIES.iter().find(|(name, _)| kind.starts_with(name)));
        if let Some((_, what)) = own {
            let hook = line["hook_name"].as_str().unwrap_or_default();
            return Err(Breach::of(what, [kind, hook]));
        }
        let tasks = line["tasks"].as_array();
        if kind == "background_tasks_changed" && tasks.is_some_and(|t| !t.is_empty()) {
            return Err(Breach::of("task", [kind]));
        }
        match kind {
            "init" => self.init(line),
            _ if self.confirmed => Ok(Vec::new()),
            _ => Ok(vec![unclear(kind)]),
        }
    }

    /// The tools it has. Said again at the start of each of its turns.
    fn init(&mut self, line: &Value) -> Broke {
        let (Some(tools), Some(servers)) =
            (line["tools"].as_array(), line["mcp_servers"].as_array())
        else {
            return Err(Breach::of("init", ["its tools are not listed"]));
        };
        let tools = names(tools);
        let ours = self.mount.names();
        let own: Vec<&str> = tools
            .iter()
            .copied()
            .filter(|t| !ours.iter().any(|o| o == t))
            .collect();
        if !own.is_empty() {
            return Err(Breach::of("init_tools", or_unnamed(own)));
        }
        let listed = names(servers);
        let others: Vec<&str> = listed
            .iter()
            .copied()
            .filter(|s| *s != self.mount.name())
            .collect();
        if !others.is_empty() {
            return Err(Breach::of("init_servers", or_unnamed(others)));
        }
        // A plugin brings hooks, commands and servers of its own.
        if line["plugins"].as_array().is_some_and(|p| !p.is_empty()) {
            let plugins = names(line["plugins"].as_array().into_iter().flatten());
            return Err(Breach::of("init_plugins", or_unnamed(plugins)));
        }
        let connected = matches!(&servers[..], [one] if one["status"] == "connected");
        let all = tools.len() == ours.len() && ours.iter().all(|o| tools.contains(&o.as_str()));
        if !connected || !all {
            tracing::warn!(
                "Claude Code has {} of OpenAlgo's {} tools, its server connected: {}",
                tools.len(),
                ours.len(),
                connected
            );
            return Ok(vec![Said::Failed(Failure::NoTools)]);
        }
        self.confirmed = true;
        self.model = line["model"]
            .as_str()
            .map(|model| one_line(model, LONGEST_NAME));
        let session = line["session_id"].as_str().filter(|id| is_session(id));
        let session = session.map(|id| Said::Session(id.to_string()));
        Ok([Said::Confirmed].into_iter().chain(session).collect())
    }

    /// A message as it is being written.
    fn event(&mut self, event: &Value) -> Broke {
        let index = event["index"].as_u64();
        match event["type"].as_str().unwrap_or_default() {
            "message_start" => {
                self.call_blocks.clear();
                self.last_request.clear();
                self.count(&event["message"]["usage"]);
            }
            "message_delta" => self.count(&event["usage"]),
            "content_block_start" => {
                if self.is_call(&event["content_block"])? {
                    self.call_blocks.extend(index);
                }
            }
            "content_block_delta" => return self.piece(index, &event["delta"]),
            _ => {}
        }
        Ok(Vec::new())
    }

    fn piece(&mut self, index: Option<u64>, piece: &Value) -> Broke {
        let text = |name: &str| piece[name].as_str().unwrap_or_default().to_string();
        let said = match piece["type"].as_str().unwrap_or_default() {
            "input_json_delta" => {
                return match index.is_some_and(|index| self.call_blocks.contains(&index)) {
                    true => Ok(Vec::new()),
                    false => Err(Breach::of("tool_use", ["a call it did not name"])),
                };
            }
            "text_delta" => Said::Prose(text("text")),
            "thinking_delta" => Said::Thinking(text("thinking")),
            _ => return Ok(Vec::new()),
        };
        self.streamed |= matches!(said, Said::Prose(_));
        Ok(vec![said])
    }

    /// Whether a block is a call that may be there. A text and a thought are
    /// none; anything else breaks the rules.
    fn is_call(&self, block: &Value) -> Result<bool, Breach> {
        match block["type"].as_str().unwrap_or_default() {
            "text" | "thinking" | "redacted_thinking" => Ok(false),
            "tool_use" => {
                let name = block["name"].as_str().unwrap_or_default();
                match self.kind(name) {
                    Some(_) => Ok(true),
                    None => Err(Breach::of("tool_use", or_unnamed(vec![name]))),
                }
            }
            other => Err(Breach::of("content", [other, &*name_of(block)])),
        }
    }

    /// What a call by this name is; none is a tool of its own.
    fn kind(&self, name: &str) -> Option<Kind> {
        if self.mount.called(name) != Called::Own {
            return Some(Kind::Bridge);
        }
        // Such as one of ours without the server's name before it. Its list
        // has no such tool, which `user` holds it to.
        let small = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_';
        let no_such = name.len() <= LONGEST_NAME
            && name.starts_with(|c: char| c.is_ascii_lowercase())
            && name.bytes().all(small)
            && !name.starts_with("mcp__")
            && !TOOLS_OF_ITS_MAKER.contains(&name);
        (self.confirmed && no_such).then_some(Kind::NoSuchTool)
    }

    /// A whole message, after its pieces.
    fn assistant(&mut self, line: &Value) -> Broke {
        let blocks = line["message"]["content"].as_array();
        let blocks: &[Value] = blocks.map_or(&[], |b| b);
        for block in blocks {
            if self.is_call(block)? {
                self.called(block)?;
            }
        }
        let text: String = blocks.iter().filter_map(|b| b["text"].as_str()).collect();
        if line["is_api_error_message"] == true || line["error"].is_string() {
            return Ok(match text.trim().is_empty() {
                true => Vec::new(),
                false => vec![Said::Failed(words::failure(line, &text, self.limit))],
            });
        }
        let handed_on = std::mem::take(&mut self.streamed);
        Ok(match text.is_empty() || handed_on {
            true => Vec::new(),
            false => vec![Said::Prose(text)],
        })
    }

    /// Remember a call. One id is one call of one tool.
    fn called(&mut self, block: &Value) -> Result<(), Breach> {
        let (id, name) = (block["id"].as_str(), name_of(block));
        let (Some(id), Some(kind)) = (id.filter(|id| !id.is_empty()), self.kind(&name)) else {
            return Err(Breach::of("tool_use", or_unnamed(vec![&name])));
        };
        let known = self.calls.entry(id.to_string()).or_insert_with(|| Call {
            name: name.clone(),
            kind,
        });
        match known.name == name {
            true => Ok(()),
            false => Err(Breach::of("tool_use", [&*name])),
        }
    }

    /// What its tools answered, and what it was sent, said back.
    fn user(&mut self, line: &Value) -> Broke {
        if !line["local_command_run"].is_null() {
            return Err(Breach::of("local_command", [""]));
        }
        if line["isReplay"] == true {
            return Ok(Vec::new());
        }
        let blocks = line["message"]["content"].as_array();
        for block in blocks.into_iter().flatten() {
            match block["type"].as_str() {
                Some("tool_result") => self.answered(block)?,
                Some(_) => {}
                None => return Err(Breach::of("content", ["a block of no kind"])),
            }
        }
        Ok(Vec::new())
    }

    /// Only a call it has made has a result, and one of a tool it does not
    /// have has its own refusal and no other.
    fn answered(&self, result: &Value) -> Result<(), Breach> {
        let id = result["tool_use_id"].as_str().unwrap_or_default();
        let Some(call) = self.calls.get(id) else {
            return Err(Breach::of("tool_result", [""]));
        };
        if call.kind == Kind::Bridge {
            return Ok(());
        }
        let name = &call.name;
        let refusal = format!("<tool_use_error>Error: No such tool available: {name}");
        let content = &result["content"];
        let text = match content.as_array().map(Vec::as_slice) {
            Some([one]) => &one["text"],
            _ => content,
        };
        let refused = text.as_str().is_some_and(|text| {
            let more = text.strip_prefix(&refusal);
            let listed = format!(". {name} is still listed for this conversation</tool_use_error>");
            more.is_some_and(|more| more == "</tool_use_error>" || more == listed)
        });
        match result["is_error"] == true && refused {
            true => Ok(()),
            false => Err(Breach::of("tool_use", [&**name])),
        }
    }

    fn result(&mut self, line: &Value) -> Broke {
        if line["origin"]["kind"] == "task-notification" {
            return Err(Breach::of("task", ["task-notification"]));
        }
        if line["is_error"] == true {
            return Ok(vec![Said::Failed(match self.is_gone() {
                true => Failure::SessionGone,
                false => words::failure(line, &words::of_result(line), self.limit),
            })]);
        }
        if !self.confirmed {
            return Ok(vec![unclear("result")]);
        }
        let used = Said::Used(self.used(line));
        Ok(vec![used, Said::Finished])
    }

    /// It was to go on with a session and did not begin.
    fn is_gone(&self) -> bool {
        self.question.session.is_some() && !self.confirmed
    }

    fn count(&mut self, usage: &Value) {
        for (name, value) in usage.as_object().into_iter().flatten() {
            self.last_request.insert(name.clone(), value.clone());
        }
    }

    fn used(&self, line: &Value) -> Used {
        let usage = &line["usage"];
        let (input, output) = (read_tokens(usage), tokens(usage, "output_tokens"));
        let last = Value::Object(self.last_request.clone());
        let context = read_tokens(&last) + tokens(&last, "output_tokens");
        let models = line["modelUsage"].as_object();
        let model = models.and_then(|models| match &self.model {
            Some(model) if models.contains_key(model) => models.get(model),
            _ => models.values().next().filter(|_| models.len() == 1),
        });
        let window = model.and_then(|model| model["contextWindow"].as_u64());
        Used {
            tokens: Totals {
                input,
                output,
                total: input + output,
                cached: tokens(usage, "cache_read_input_tokens"),
                reasoning: 0,
            },
            context: Some(context).filter(|n| *n > 0),
            window: window
                .and_then(|n| u32::try_from(n).ok())
                .filter(|n| *n > 0),
        }
    }
}

impl Reader for ClaudeStream {
    fn begin(&mut self) -> Vec<String> {
        let Question {
            text,
            images,
            documents,
            ..
        } = &mut self.question;
        let (images, documents) = (std::mem::take(images), std::mem::take(documents));
        vec![message(text, &images, &documents)]
    }

    fn read(&mut self, line: &[u8]) -> Vec<Said> {
        match serde_json::from_slice::<Value>(line) {
            Ok(line) if line.is_object() => {
                let said = self.line(&line);
                said.unwrap_or_else(|breach| vec![Said::Broke(breach)])
            }
            _ if line.trim_ascii().is_empty() => Vec::new(),
            _ => vec![unclear("no JSON")],
        }
    }

    fn go_on(&mut self, text: &str) -> Vec<String> {
        vec![message(text, &[], &[])]
    }

    fn left(&self) -> Failure {
        match self.is_gone() {
            true => Failure::SessionGone,
            false => Failure::Left,
        }
    }
}

/// A question as a line of its input.
fn message(text: &str, images: &[Attached], documents: &[Attached]) -> String {
    let source =
        |file: &Attached| json!({"type": "base64", "media_type": file.mime, "data": file.base64});
    let images = images
        .iter()
        .map(|file| json!({"type": "image", "source": source(file)}));
    let documents = documents
        .iter()
        .map(|file| json!({"type": "document", "source": source(file), "title": file.name}));
    let mut content = vec![json!({"type": "text", "text": text})];
    content.extend(images.chain(documents));
    json!({"type": "user", "message": {"role": "user", "content": content}}).to_string()
}

/// A line out of its place, or of no language: what it was goes to the log.
fn unclear(kind: &str) -> Said {
    tracing::warn!(
        "Claude Code wrote a line OpenAlgo cannot place ({:?})",
        one_line(kind, LONGEST_NAME)
    );
    Said::Failed(Failure::Unclear)
}

fn name_of(block: &Value) -> String {
    block["name"].as_str().unwrap_or_default().to_string()
}

/// The names in a list of names or of things that have one; anything else
/// has an empty one, which is never ours.
fn names<'a>(list: impl IntoIterator<Item = &'a Value>) -> Vec<&'a str> {
    list.into_iter()
        .map(|one| {
            one.as_str()
                .or(one["name"].as_str())
                .or(one["tool_name"].as_str())
        })
        .map(Option::unwrap_or_default)
        .collect()
}

fn or_unnamed(names: Vec<&str>) -> Vec<&str> {
    let blank = |name: &str| name.trim().is_empty();
    names
        .into_iter()
        .map(|name| {
            if blank(name) {
                "one without a name"
            } else {
                name
            }
        })
        .collect()
}

/// What a session may be called that is given back on a command line.
fn is_session(id: &str) -> bool {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'-';
    id.len() <= LONGEST_NAME
        && id.starts_with(|c: char| c.is_ascii_alphanumeric())
        && id.bytes().all(plain)
}

fn tokens(usage: &Value, name: &str) -> u64 {
    usage[name].as_u64().unwrap_or_default()
}

/// What a request read: new, from the cache, and written to it.
fn read_tokens(usage: &Value) -> u64 {
    [
        "input_tokens",
        "cache_read_input_tokens",
        "cache_creation_input_tokens",
    ]
    .iter()
    .map(|name| tokens(usage, name))
    .sum()
}

#[cfg(test)]
mod tests;
