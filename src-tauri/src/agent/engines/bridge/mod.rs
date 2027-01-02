//! The bridge: the one way an engine reaches OpenAlgo's tools.
//!
//! An engine takes tools from a server that speaks MCP. For each answer
//! OpenAlgo opens one of its own, for that answer alone: a listener on this
//! computer, on a port of its own, with a random key that ends with the
//! answer. The engine is not told the key on a command line. It starts our
//! own program again (`child`, `openalgo-desktop engine-bridge`), whose
//! environment has the address and the key, and which passes each line on.
//!
//! - `http`: the listener. It answers nobody who does not name its own
//!   address, comes from a web page or lacks the key, and holds few
//!   connections, each for a short time until it has shown the key.
//! - `rpc`: what a message asks for, and the answer's form. No input, no
//!   output.
//! - `child`: the subcommand.
//!
//! The bridge runs no tool and decides nothing. What is called comes out of
//! the channel [`Bridge::open`] gives ([`Asked`]), one call at a time, and the
//! turn that reads it treats it as a call of any model: the same limit, the
//! same approval, the same marks on text from outside. A turn that is over
//! drops its bridge, and the address is gone with it.
//!
//! [`Mount`] says which of the names an engine calls are ours.

pub mod child;
mod http;
mod rpc;

use crate::agent::contract::tool::ToolSpec;
use crate::agent::run::sent_key::Cover;
use crate::security::Secret;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::ffi::OsStr;
use std::path::Path;
use std::sync::Arc;
use tokio::net::TcpListener;
use tokio::sync::{mpsc, oneshot};
use tokio_util::task::AbortOnDropHandle;

/// Calls that may wait for the turn to take them.
const WAITING_CALLS: usize = 2;
const KEY_BYTES: usize = 32;
/// The longest message of an engine: the arguments of one call.
const LONGEST_MESSAGE: usize = 1024 * 1024;

/// What one tool call answers, as the engine reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub text: String,
    /// The call did not do what it was for.
    pub failed: bool,
}

/// A tool the engine has called, to be answered once.
#[derive(Debug)]
pub struct Asked {
    pub name: String,
    pub args: Map<String, Value>,
    answer: oneshot::Sender<Answer>,
}

impl Asked {
    /// Nobody hears it any more when the engine has withdrawn its call.
    pub fn answer(self, answer: Answer) {
        drop(self.answer.send(answer));
    }

    /// Whether nobody waits for it any more.
    pub fn is_withdrawn(&self) -> bool {
        self.answer.is_closed()
    }

    /// Wait until the engine withdraws the call, or is gone.
    #[cfg(test)]
    pub async fn withdrawn(&mut self) {
        self.answer.closed().await;
    }
}

/// OpenAlgo's tools for one answer. They are gone when it is dropped.
pub struct Bridge {
    mount: Mount,
    url: String,
    key: Arc<Secret>,
    _serving: AbortOnDropHandle<()>,
}

/// How an engine starts our side of the bridge.
pub struct Launch<'a> {
    pub program: &'a Path,
    pub args: [&'static str; 1],
    /// For this process alone: one of them is the key.
    pub env: Vec<(&'static str, String)>,
}

impl Bridge {
    /// Open the bridge for an answer in `chat` with these tools, and what the
    /// engine calls of them.
    pub async fn open<'a>(
        chat: &str,
        tools: impl IntoIterator<Item = &'a ToolSpec>,
    ) -> std::io::Result<(Self, mpsc::Receiver<Asked>)> {
        let tools: Vec<&ToolSpec> = tools.into_iter().collect();
        let listener = TcpListener::bind((http::HERE, 0)).await?;
        let address = listener.local_addr()?.to_string();
        let key = Secret::new(hex::encode(rand::random::<[u8; KEY_BYTES]>()));
        let key = Arc::new(key);
        let (calls, asked) = mpsc::channel(WAITING_CALLS);
        let host = http::Host {
            address: address.clone(),
            key: key.clone(),
            tools: listing(&tools),
            calls,
        };
        let serving = tokio::spawn(http::serve(listener, Arc::new(host)));
        let bridge = Self {
            mount: Mount::new(chat, tools.iter().map(|t| t.name)),
            url: format!("http://{address}{}", http::PATH),
            key,
            _serving: AbortOnDropHandle::new(serving),
        };
        Ok((bridge, asked))
    }

    pub fn mount(&self) -> &Mount {
        &self.mount
    }

    /// Takes the key out of a text the engine writes: it was given it.
    pub fn cover(&self) -> Cover {
        Cover::of((*self.key).clone())
    }

    /// Our program (`own`), for the engine to start. `system_root` is the
    /// variable no program of Windows opens a connection without.
    pub fn launch<'a>(&self, own: &'a Path, system_root: Option<&OsStr>) -> Launch<'a> {
        let mut env = vec![
            (child::ADDRESS_ENV, self.url.clone()),
            (child::KEY_ENV, self.key.expose().to_string()),
        ];
        let root = system_root.and_then(OsStr::to_str);
        env.extend(root.map(|root| ("SystemRoot", root.to_string())));
        Launch {
            program: own,
            args: [child::COMMAND],
            env,
        }
    }
}

/// The answer to `tools/list`.
fn listing(tools: &[&ToolSpec]) -> Value {
    let listed: Vec<Value> = tools
        .iter()
        .map(|tool| {
            json!({
                "name": tool.name,
                "description": tool.description,
                "inputSchema": tool.parameters,
            })
        })
        .collect();
    json!({ "tools": listed })
}

/// Whose a tool is that an engine says it called.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Called {
    /// One the bridge offers, by its own name.
    Ours(String),
    /// Named under the bridge, which has no such tool in this answer: an
    /// engine that goes on with a chat remembers those of an earlier one. Only
    /// the bridge answers that name, and it refuses the call.
    NotOffered,
    /// One of the engine's own.
    Own,
}

/// The name the bridge has in the engine, and the tools under it.
///
/// SECURITY: this is the one test of whether a call came to us. It is right
/// only while the bridge is the engine's single MCP server, which the turn
/// checks before it sends the question.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mount {
    name: String,
    tools: Vec<String>,
}

impl Mount {
    /// The name is the same for the same chat, so that an engine that goes on
    /// with it finds the tools under the names it has used.
    fn new<'a>(chat: &str, tools: impl Iterator<Item = &'a str>) -> Self {
        let of = hex::encode(&Sha256::digest(chat.as_bytes())[..4]);
        Self {
            name: format!("oa_{of}"),
            tools: tools.map(String::from).collect(),
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn prefix(&self) -> String {
        format!("mcp__{}__", self.name)
    }

    /// The tools, as an engine names them.
    pub fn names(&self) -> Vec<String> {
        let prefix = self.prefix();
        let named = |tool: &String| format!("{prefix}{tool}");
        self.tools.iter().map(named).collect()
    }

    pub fn called(&self, name: &str) -> Called {
        let Some(tool) = name.strip_prefix(&self.prefix()) else {
            return Called::Own;
        };
        if self.tools.iter().any(|ours| ours == tool) {
            return Called::Ours(tool.to_string());
        }
        let plain = |b: u8| b.is_ascii_alphanumeric() || b"_.-".contains(&b);
        match (1..=128).contains(&tool.len()) && tool.bytes().all(plain) {
            true => Called::NotOffered,
            false => Called::Own,
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
