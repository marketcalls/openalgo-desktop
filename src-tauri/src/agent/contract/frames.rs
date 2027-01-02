//! The Agent's stream frames, wire-exact with the web's
//! `services/agent/frames.py`.
//!
//! Every byte a chat stream writes is produced here. One frame is one SSE
//! data event, `data: {json}\n\n`, with no `event:` line: the client reads
//! the stream with `fetch` and a `ReadableStream` (the request carries a
//! body) and switches on the `type` field. Fields go out in the web's
//! declaration order, compact, with non-ASCII text left as it is.
//!
//! A run that pauses for approval ends its stream with a [`Frame::Confirm`]
//! and no [`Frame::Done`] after it; the client must not read the missing
//! done frame as a failure.
//!
//! The contract test below replays `tests/fixtures/agent/frames.json`,
//! recorded from the web by `scripts/agent/capture_web_frames.py`.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Response headers of the streaming routes. `X-Accel-Buffering` stops a
/// reverse proxy holding frames back. `Connection` is deliberately absent:
/// the server owns it, and a `keep-alive` on a stream the server closes
/// produced `Connection: keep-alive, close` on the web.
pub const SSE_HEADERS: [(&str, &str); 3] = [
    ("Content-Type", "text/event-stream"),
    ("Cache-Control", "no-cache"),
    ("X-Accel-Buffering", "no"),
];

/// An SSE comment that keeps an idle connection open (not a frame).
pub const HEARTBEAT: &str = ": heartbeat\n\n";

/// A conversation or message id as the web writes it: a number, or an empty
/// string on a surface that stores nothing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum WireId {
    Number(i64),
    Text(String),
}

impl Default for WireId {
    fn default() -> Self {
        WireId::Text(String::new())
    }
}

impl From<i64> for WireId {
    fn from(v: i64) -> Self {
        WireId::Number(v)
    }
}

/// Why a run ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DoneReason {
    #[default]
    Stop,
    Cancelled,
    Incomplete,
}

/// Severity of a message about the run rather than from the model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NoticeLevel {
    Info,
    Warning,
    Error,
}

/// Which layer failed, so the client can suggest the right fix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    /// No usable model is configured, or the named one is disabled.
    Config,
    /// The request itself was malformed or refused before the run.
    Input,
    /// The model provider refused or failed the call.
    Provider,
    /// A tool failed in a way the run could not recover from.
    Tool,
    /// An AI engine's plan has reached its limit.
    Limit,
    /// An AI engine is not signed in on this computer.
    SignedOut,
    /// Anything else, including a bug in this module.
    #[default]
    Internal,
}

/// How the turn was billed: per token, out of a ChatGPT plan, or by an AI
/// engine on its own sign-in (the last two without a price).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Billing {
    #[default]
    Metered,
    Subscription,
    Engine,
}

impl Billing {
    /// As it is written on the wire and in the usage ledger.
    pub fn as_str(self) -> &'static str {
        match self {
            Billing::Metered => "metered",
            Billing::Subscription => "subscription",
            Billing::Engine => "engine",
        }
    }
}

/// One tool call a paused run waits on (the web's `_requirement_payloads`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Requirement {
    /// The requirement's own id; the resume may name it or the call id.
    pub id: String,
    pub tool_call_id: String,
    pub tool_name: String,
    /// What the trader is asked to approve ([`super::tool::Card`]): the
    /// arguments redacted, or a save's text whole.
    pub args: Map<String, Value>,
    /// Required arguments the call does not carry, and what the card could
    /// not show; the card refuses to approve while this is not empty.
    pub missing: Vec<String>,
    /// `confirmation` (the only kind the desktop's tools pause for).
    pub kind: String,
    /// Why the trader is asked about a call that would run without a card
    /// elsewhere ([`crate::agent::bots::lasting`]). The web has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// Running token and cost totals for the turn (each usage frame carries the
/// turn's total so far, not a delta).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub total_tokens: u64,
    pub cached_tokens: u64,
    pub reasoning_tokens: u64,
    /// Computed locally from the price table; `None` when the model has no
    /// price there, and always `None` for a plan turn.
    pub cost_usd: Option<f64>,
    pub billing: Billing,
    pub model: Option<String>,
    /// From the start of the run to the first visible output.
    pub ttft_ms: Option<f64>,
    /// What the turn's last model call read and wrote: how much of the
    /// model's context the chat fills. `None` when no call reported any.
    pub context_tokens: Option<u64>,
    /// The model's input window, or `None` when the catalog does not know it.
    pub context_window: Option<u32>,
}

/// Why a chat's earlier turns are behind a divider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompactedBy {
    /// Condensed into a summary because the chat grew long.
    Auto,
    /// Condensed because the trader asked for it.
    Manual,
    /// Left behind by a fresh start: there is no summary.
    Fresh,
}

/// One of the likely answers to a question.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnswerOption {
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// One question of a card the trader answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CardQuestion {
    pub question: String,
    /// A word or two naming it, for its tab.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub header: Option<String>,
    /// Several options may be picked; written only when it is so.
    #[serde(
        rename = "multiSelect",
        default,
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub multi_select: bool,
    #[serde(default)]
    pub options: Vec<AnswerOption>,
}

/// What a running answer is doing, in a word that names no symbol, query or
/// file, so the list of chats may show it (the web's `STATUS_STEPS`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Step {
    Thinking,
    Writing,
    Waiting,
    Asking,
    Prices,
    Options,
    Account,
    Orders,
    Charts,
    Analysis,
    Symbols,
    Web,
    Connector,
    Memory,
    Building,
    Planning,
    Reading,
    Working,
}

/// The longest [`Frame::Status`] phrase, in characters.
pub const STATUS_PHRASE_MAX: usize = 60;

/// Every frame on the wire, discriminated on `type`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Frame {
    /// First frame of every run, before any model output.
    Start {
        run_id: String,
        session_id: String,
        conversation_id: WireId,
        /// The stored question that opened the run, for a later edit.
        #[serde(default)]
        user_message_id: WireId,
    },
    /// New characters of the answer; the client appends.
    Token { delta: String },
    /// A tool call was dispatched.
    ToolStart {
        id: String,
        name: String,
        #[serde(default)]
        args: Map<String, Value>,
        /// It changes something the trader owns, so the chat says when it
        /// fails, its steps hidden too.
        #[serde(default)]
        writes: bool,
    },
    /// The matching end of a [`Frame::ToolStart`].
    ToolEnd {
        id: String,
        name: String,
        ok: bool,
        #[serde(default)]
        result: Value,
        #[serde(default)]
        duration: Option<f64>,
        /// Its schema had not reached the model: nothing ran, and the result
        /// is that schema. Neither done nor failed. Left out when it is not
        /// so.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        loaded: bool,
        /// It did not do what it was asked: it raised, or its result says so,
        /// as every refusal and broker rejection of an order does.
        #[serde(default)]
        failed: bool,
        /// Why, in the words of its result.
        #[serde(default)]
        reason: Option<String>,
        /// It was sent and no clear answer came back, so it may have been
        /// done. Left out when it is not so: the web's frame has no such
        /// field and calls this failed.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        unclear: bool,
    },
    /// New characters of the model's reasoning trace.
    Reasoning { delta: String },
    /// One view `render_ui` drew: a whole OpenUI Lang program.
    Ui {
        delta: String,
        /// The view's own id in its answer. The page keeps what the trader
        /// picks in the view under it.
        #[serde(default)]
        view: String,
        /// The web pages its `WebSources` cite, as written, each checked
        /// against this turn's web steps. The page lists and opens only
        /// these, whatever else the program builds as it runs.
        #[serde(default)]
        pages: Vec<String>,
    },
    /// A chart a tool built from a service call (`kind` picks the renderer).
    Viz {
        #[serde(default)]
        kind: String,
        #[serde(default)]
        spec: Map<String, Value>,
        #[serde(default)]
        title: String,
        #[serde(default)]
        source: String,
    },
    /// Images, videos or sound of a connector's answer, kept on this computer
    /// (`agent::media`), for the call that showed them. Each item's `url` is
    /// a path of OpenAlgo's, so the page asks no other host for anything. They
    /// come from a connector's answer only, never from the model's own words.
    Media {
        /// Sent right after this call's end ([`Frame::of_call`]).
        #[serde(default)]
        tool_id: String,
        /// `id`, `kind`, `mime`, `alt`, `state` (`ready` or `too_large`),
        /// `url` and `bytes`, and `limit_bytes` of one that is too large.
        #[serde(default)]
        items: Vec<Value>,
    },
    /// A connector's own page, shown in the chat in place of the step of the
    /// call it came with (`agent::apps`). The page is not in the frame: the
    /// chat reads it, and what the call gave it, by their names.
    McpApp {
        /// Sent right after this call's end ([`Frame::of_call`]).
        #[serde(default)]
        tool_id: String,
        #[serde(flatten)]
        shown: ShownPage,
    },
    /// Commands for the `/charts` chart, each with an `op`.
    ChartCommand {
        #[serde(default)]
        commands: Vec<Value>,
    },
    /// The run paused for approval. Ends the stream; no done follows.
    Confirm {
        run_id: String,
        session_id: String,
        #[serde(default)]
        requirements: Vec<Requirement>,
        /// The chat's approval level in words (`bots::levels`), as it was
        /// when the card was made. Left out of one from before there were
        /// levels, as the web leaves it out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        level: Option<String>,
        /// Its orders go to the sandbox for its bot's sake, whatever
        /// analyzer mode says. Left out when they do not: the web's frame
        /// has no such field (it says this on an engine's request).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        paper: bool,
    },
    /// A message about the run, shown beside the conversation.
    Notice { level: NoticeLevel, message: String },
    /// What the answer is doing now, for the line under it. Never stored,
    /// and one that is missed is made up for by the next.
    Status {
        /// At most [`STATUS_PHRASE_MAX`] characters, or empty for the page's
        /// own words for `step`.
        phrase: String,
        step: Step,
    },
    /// The turn's running usage.
    Usage(Usage),
    /// The chat's earlier turns were condensed into `summary`, stored as
    /// `message_id`; sent before the first answer that reads it.
    Compaction {
        by: CompactedBy,
        #[serde(default)]
        message_id: WireId,
        #[serde(default)]
        summary: String,
    },
    /// A message the trader sent while the answer was written, taken in: it
    /// is stored as `message_id`, the answer before it as `answer_id` (`""`
    /// when nothing was written yet), and what follows is a new answer.
    Steered {
        content: String,
        #[serde(default)]
        message_id: WireId,
        #[serde(default)]
        answer_id: WireId,
    },
    /// What the model asked the trader with `ask_trader`; its answer ends
    /// with it. The trader's next message answers it, so nothing waits for
    /// an answer to this frame.
    Question {
        /// Names this card, for the page.
        id: String,
        questions: Vec<CardQuestion>,
    },
    /// The provider's quick model answers this message, not the one chosen;
    /// `model` is its name as the picker shows it.
    QuickModel { model: String },
    /// The run failed; only a done frame follows.
    Error {
        message: String,
        #[serde(default)]
        kind: ErrorKind,
    },
    /// Last frame of a run that reached an end.
    Done {
        #[serde(default)]
        reason: DoneReason,
    },
}

/// A connector's page and the call it shows, as the chat names them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ShownPage {
    /// The connector's key and its name.
    #[serde(default)]
    pub server: String,
    #[serde(default)]
    pub server_title: String,
    #[serde(default)]
    pub tool: String,
    #[serde(default)]
    pub tool_title: String,
    /// Where the page is kept, and what the call gave it
    /// (`agent::apps::store::Names`).
    #[serde(default)]
    pub page: String,
    #[serde(default)]
    pub call: String,
}

impl Frame {
    /// The frame, naming the call it is from when it is one that does.
    pub fn of_call(self, call_id: &str) -> Frame {
        match self {
            Frame::Media { tool_id, items } if tool_id.is_empty() => Frame::Media {
                tool_id: call_id.into(),
                items,
            },
            Frame::McpApp { tool_id, shown } if tool_id.is_empty() => Frame::McpApp {
                tool_id: call_id.into(),
                shown,
            },
            other => other,
        }
    }

    /// The frame's `type` value.
    pub fn wire_type(&self) -> &'static str {
        match self {
            Frame::Start { .. } => "start",
            Frame::Token { .. } => "token",
            Frame::ToolStart { .. } => "tool_start",
            Frame::ToolEnd { .. } => "tool_end",
            Frame::Reasoning { .. } => "reasoning",
            Frame::Ui { .. } => "ui",
            Frame::Viz { .. } => "viz",
            Frame::Media { .. } => "media",
            Frame::McpApp { .. } => "mcp_app",
            Frame::ChartCommand { .. } => "chart_command",
            Frame::Confirm { .. } => "confirm",
            Frame::Notice { .. } => "notice",
            Frame::Status { .. } => "status",
            Frame::Usage(_) => "usage",
            Frame::Compaction { .. } => "compaction",
            Frame::Steered { .. } => "steered",
            Frame::Question { .. } => "question",
            Frame::QuickModel { .. } => "quick_model",
            Frame::Error { .. } => "error",
            Frame::Done { .. } => "done",
        }
    }

    /// The frame as the JSON object the client receives.
    pub fn to_value(&self) -> Value {
        // Serialising an enum of plain data into a `Value` cannot fail.
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

/// One frame as an SSE data event: `data: {json}\n\n`.
pub fn sse(frame: &Frame) -> String {
    let body = serde_json::to_string(frame).unwrap_or_else(|_| "{}".into());
    format!("data: {}\n\n", body)
}

#[cfg(test)]
mod tests {
    use super::*;

    use indexmap::IndexMap;

    fn fixture_text() -> String {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/agent/frames.json"
        );
        std::fs::read_to_string(path).unwrap()
    }

    fn fixture() -> Value {
        serde_json::from_str(&fixture_text()).unwrap()
    }

    /// A frame's keys in the order written, read without sorting them.
    fn keys_in_order(json: &str) -> Vec<String> {
        let top: IndexMap<String, Value> = serde_json::from_str(json).unwrap();
        top.into_keys().collect()
    }

    /// JSON read with every object's keys kept in the order written.
    #[derive(serde::Deserialize, Serialize)]
    #[serde(untagged)]
    enum Ordered {
        Null(()),
        Bool(bool),
        Number(serde_json::Number),
        String(String),
        Array(Vec<Ordered>),
        Object(IndexMap<String, Ordered>),
    }

    impl Ordered {
        fn sort_maps(&mut self) {
            match self {
                Ordered::Array(items) => items.iter_mut().for_each(Ordered::sort_maps),
                Ordered::Object(map) => {
                    map.sort_keys();
                    map.values_mut().for_each(Ordered::sort_maps);
                }
                _ => {}
            }
        }

        fn field(&mut self, name: &str) -> Option<&mut Ordered> {
            match self {
                Ordered::Object(map) => map.get_mut(name),
                _ => None,
            }
        }
    }

    /// The web's frame as the desktop writes it: the web's bytes, except
    /// that the JSON maps a frame carries (a call's arguments, a result, a
    /// chart spec or command) have sorted keys, as every serde_json map in
    /// the app is written. The frame's own fields, and a requirement's,
    /// keep the web's order.
    fn with_payload_maps_sorted(json: &str) -> String {
        let mut frame: Ordered = serde_json::from_str(json).unwrap();
        for name in ["args", "result", "spec", "commands", "items"] {
            if let Some(payload) = frame.field(name) {
                payload.sort_maps();
            }
        }
        if let Some(Ordered::Array(requirements)) = frame.field("requirements") {
            for r in requirements {
                if let Some(args) = r.field("args") {
                    args.sort_maps();
                }
            }
        }
        serde_json::to_string(&frame).unwrap()
    }

    /// Every sample the web wrote reads back into a desktop frame and is
    /// written again byte for byte: same keys, same order, same escaping,
    /// apart from the key order inside the maps a frame carries.
    #[test]
    fn every_web_sample_is_written_byte_for_byte() {
        let f = fixture();
        let samples = f["samples"].as_array().unwrap();
        assert!(samples.len() >= 20);
        let mut payload_order_differs = Vec::new();
        for s in samples {
            let frame: Frame = serde_json::from_value(s["dict"].clone())
                .unwrap_or_else(|e| panic!("{}: {}", s["dict"], e));
            let web = s["sse"].as_str().unwrap();
            let body = web
                .strip_prefix("data: ")
                .and_then(|b| b.strip_suffix("\n\n"))
                .unwrap();
            let want = format!("data: {}\n\n", with_payload_maps_sorted(body));
            if want != web {
                payload_order_differs.push(frame.wire_type());
            }
            assert_eq!(sse(&frame), want, "{}", s["dict"]);
        }
        // Only these samples carry a map the web wrote unsorted; every
        // other one is compared with the web's bytes as they are.
        assert_eq!(
            payload_order_differs,
            ["tool_start", "tool_end", "viz", "media", "confirm"]
        );
    }

    /// The vocabulary and each frame's fields, in the web's order.
    #[test]
    fn frame_types_and_fields_match_the_web() {
        let f = fixture();
        let types: Vec<&str> = f["frame_types"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        let ours = [
            Frame::Start {
                run_id: String::new(),
                session_id: String::new(),
                conversation_id: WireId::Number(1),
                user_message_id: WireId::default(),
            },
            Frame::Token { delta: "a".into() },
            Frame::ToolStart {
                id: "i".into(),
                name: "n".into(),
                args: Map::new(),
                writes: false,
            },
            Frame::ToolEnd {
                id: "i".into(),
                name: "n".into(),
                ok: true,
                result: Value::Null,
                duration: None,
                loaded: false,
                failed: false,
                reason: None,
                unclear: false,
            },
            Frame::Reasoning { delta: "a".into() },
            Frame::Ui {
                delta: "a".into(),
                view: String::new(),
                pages: Vec::new(),
            },
            Frame::Viz {
                kind: String::new(),
                spec: Map::new(),
                title: String::new(),
                source: String::new(),
            },
            Frame::Media {
                tool_id: String::new(),
                items: vec![],
            },
            Frame::McpApp {
                tool_id: String::new(),
                shown: ShownPage::default(),
            },
            Frame::ChartCommand { commands: vec![] },
            Frame::Confirm {
                run_id: String::new(),
                session_id: String::new(),
                requirements: vec![],
                level: None,
                paper: false,
            },
            Frame::Notice {
                level: NoticeLevel::Info,
                message: String::new(),
            },
            Frame::Status {
                phrase: String::new(),
                step: Step::Thinking,
            },
            Frame::Usage(Usage::default()),
            Frame::Compaction {
                by: CompactedBy::Auto,
                message_id: WireId::default(),
                summary: String::new(),
            },
            Frame::Steered {
                content: String::new(),
                message_id: WireId::default(),
                answer_id: WireId::default(),
            },
            Frame::Question {
                id: String::new(),
                questions: vec![],
            },
            Frame::QuickModel {
                model: String::new(),
            },
            Frame::Error {
                message: String::new(),
                kind: ErrorKind::Internal,
            },
            Frame::Done {
                reason: DoneReason::Stop,
            },
        ];
        assert_eq!(ours.iter().map(Frame::wire_type).collect::<Vec<_>>(), types);
        for frame in &ours {
            let written = keys_in_order(&serde_json::to_string(frame).unwrap());
            let keys: Vec<&str> = written.iter().map(String::as_str).collect();
            let want: Vec<&str> = std::iter::once("type")
                .chain(
                    f["fields"][frame.wire_type()]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|x| x["name"].as_str().unwrap()),
                )
                .collect();
            assert_eq!(keys, want, "{}", frame.wire_type());
        }
    }

    /// A frame written with only its required fields carries the web's
    /// defaults for the rest.
    #[test]
    fn defaults_match_the_web() {
        let f = fixture();
        for (ty, fields) in f["fields"].as_object().unwrap() {
            let mut obj = Map::new();
            obj.insert("type".into(), Value::String(ty.clone()));
            let mut defaults = Map::new();
            for field in fields.as_array().unwrap() {
                let name = field["name"].as_str().unwrap();
                if field["default"] == serde_json::json!({"required": true}) {
                    let filler = match (ty.as_str(), name) {
                        ("tool_end", "ok") => Value::Bool(true),
                        ("notice", "level") => Value::String("info".into()),
                        ("status", "step") => Value::String("thinking".into()),
                        ("compaction", "by") => Value::String("auto".into()),
                        ("start", "conversation_id") => Value::from(3),
                        ("question", "questions") => Value::Array(vec![]),
                        _ => Value::String("x".into()),
                    };
                    obj.insert(name.into(), filler);
                } else {
                    defaults.insert(name.into(), field["default"].clone());
                }
            }
            let frame: Frame = serde_json::from_value(Value::Object(obj)).unwrap();
            let written = frame.to_value();
            for (name, want) in defaults {
                assert_eq!(written[&name], want, "{}.{}", ty, name);
            }
        }
    }

    #[test]
    fn enums_headers_and_heartbeat_match_the_web() {
        let f = fixture();
        let names = |key: &str| -> Vec<String> {
            f[key]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_str().unwrap().to_string())
                .collect()
        };
        let as_wire = |v: Value| v.as_str().unwrap().to_string();
        assert_eq!(
            names("done_reasons"),
            [
                DoneReason::Stop,
                DoneReason::Cancelled,
                DoneReason::Incomplete
            ]
            .map(|r| as_wire(serde_json::to_value(r).unwrap()))
        );
        assert_eq!(
            names("notice_levels"),
            [NoticeLevel::Info, NoticeLevel::Warning, NoticeLevel::Error]
                .map(|r| as_wire(serde_json::to_value(r).unwrap()))
        );
        assert_eq!(
            names("error_kinds"),
            [
                ErrorKind::Config,
                ErrorKind::Input,
                ErrorKind::Provider,
                ErrorKind::Tool,
                ErrorKind::Internal
            ]
            .map(|r| as_wire(serde_json::to_value(r).unwrap()))
        );
        let steps: Vec<Step> = serde_json::from_value(f["status_steps"].clone()).unwrap();
        assert_eq!(steps.len(), 18);
        assert_eq!(
            steps
                .into_iter()
                .map(|s| as_wire(serde_json::to_value(s).unwrap()))
                .collect::<Vec<_>>(),
            names("status_steps")
        );
        #[derive(serde::Deserialize)]
        struct Recorded {
            sse_headers: IndexMap<String, String>,
        }
        let recorded: Recorded = serde_json::from_str(&fixture_text()).unwrap();
        let headers: Vec<(String, String)> = recorded.sse_headers.into_iter().collect();
        assert_eq!(
            headers,
            SSE_HEADERS
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect::<Vec<_>>()
        );
        assert_eq!(f["heartbeat"], HEARTBEAT);
    }
}
